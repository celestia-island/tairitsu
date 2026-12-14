#!/usr/bin/env python3
"""Browser-glue e2e through shirabe's HTTP debug API.

2026-10-17 browser-backbone consolidation: every browser facility lives in
shirabe (CDP engine + HTTP debug API + Chromium resolution). This repo's
browser test *orchestration* is this Python script — it starts a shirabe
debug server, loads a page, and asserts DOM/text conditions through the
API. Add scenarios here rather than growing a second CDP implementation.

Requires `shirabe` on PATH (or --shirabe-bin / SHIRABE_BIN), e.g.
`cargo install --git https://github.com/celestia-island/shirabe shirabe`
or `npm i -g @celestia-island/shirabe`, plus a Chromium binary shirabe can
resolve. That is why this lane is not part of `just ci`; the browser-free
half of the same contract lives in `just packager-js-test`
(`packages/packager/test/`).

W3 (fail-closed boot): the DEFAULT scenario now loads a real component
page — the packaged `index.html` (built from `index.html.template`), the
real wrapper loader and the real boot runtime — and asserts the whole
lifecycle: the component instantiates, its entry runs, and only then does
`data-tairitsu-ready` appear. Three negative controls load components that
must fail closed (corrupted bytes, no boot entry, a missing import): each
must show the error surface and must NOT report ready.

Scenarios:
  component            good synthetic component -> ready + entry ran
  real-component       REAL wasm32-wasip2 guest built by the packager ->
                       first render + one update round-trip, no stub
  bad-bytes            instantiate throws       -> error, not ready
  missing-entry        no boot export           -> error, not ready
  missing-import       instantiate throws on a missing import -> error, not ready
  fixture              legacy selector smoke (fast, no component)

`real-component` is the one lane that boots no JavaScript stub at all: it
builds `examples/e2e-real-component` (a real `tairitsu-web` guest, so the WIT
world and the `lifecycle.start` entry come from the framework) through the
packager CLI and loads the packager's OWN dist. Its assertions are the parts a
stub can only imitate: the first render landed in the DOM, one update
round-trip patched it in place (click -> signal -> patch -> DOM), the page's
console stayed clean, and the boot entry's ready attribute survived the patch
batch. It needs the full build toolchain (cargo + the wasm32-wasip2 target, the
emitted glue modules, the pinned WASI preview2-shim, jco), so it is its own
`just browser-e2e-real` recipe instead of one more line in `just browser-e2e`.

Examples:
  python3 scripts/browser_e2e.py
  python3 scripts/browser_e2e.py --scenario bad-bytes
  python3 scripts/browser_e2e.py --scenario real-component
  python3 scripts/browser_e2e.py --dist target/tairitsu-dist --scenario component
  python3 scripts/browser_e2e.py --scenario fixture --expect "#app"
"""

import argparse
import base64
import functools
import http.server
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TEMPLATE_DIR = os.path.join(REPO_ROOT, "packages", "packager", "src", "wasm")

SCENARIOS = (
    "component",
    # The REAL component lane: a wasm32-wasip2 guest built through the
    # packager, not a hand-written wrapper (see build_real_dist).
    "real-component",
    "csp",
    "capability-exact",
    "capability-undeclared",
    "capability-overreach",
    "worker-refused",
    "mount-conflict-shell",
    "mount-conflict-page",
    "mount-missing",
    "worker-kill",
    "capability-wasi",
    "worker-boot",
    "worker-terminate",
    "glue-imports",
    "match-media",
    "two-instances",
    "bad-bytes",
    "missing-entry",
    "missing-import",
    "fixture",
    "custom-root",
    "mount-inner-app",
)

# W8: a component that patches inside whatever root the host mounted it into.
CUSTOM_ROOT_WRAPPER = """
const entry = () => {
  globalThis.__w3_entry_ran = true;
  const root = (globalThis.__TAIRITSU_MOUNT_ROOT__ || {}).element;
  if (!root) return;
  // The real guest clears its mount element on entry (wit_platform.rs); model it,
  // or a boot that adopted host content would look harmless here.
  root.textContent = '';
  const guest = document.createElement('div');
  guest.id = 'guest-content';
  guest.textContent = 'component booted';
  root.appendChild(guest);
};

const lifecycle = { start: entry };
export { lifecycle, lifecycle as "tairitsu-browser:full/lifecycle@0.2.0" };
"""

# W7: a compute-only component — no DOM, so the worker lane can host it.
WORKER_WRAPPER = """
const entry = () => {
  globalThis.__w3_entry_ran = true;
  globalThis.__w7_compute = 6 * 7;
};

const lifecycle = { start: entry };
export { lifecycle, lifecycle as "tairitsu-browser:full/lifecycle@0.2.0" };
"""

# The negative control: an entry that never yields. On the main thread this
# hangs the page; in the worker lane `terminate()` kills it.
DEAD_LOOP_WRAPPER = """
const entry = () => {
  globalThis.__w3_entry_ran = true;
  while (true) {
    // A synchronous wasm loop looks exactly like this to the host: it never
    // returns, so no cooperative stop can reach it.
  }
};

const lifecycle = { start: entry };
export { lifecycle, lifecycle as "tairitsu-browser:full/lifecycle@0.2.0" };
"""

# The entry the good synthetic component exports: it records that it ran and
# mutates the page, so "the entry was invoked" is observable from the DOM.
# A wrapper shaped like the packager's post-rewrite output: it imports the glue
# interfaces from the real emitted modules (`../glue/<name>.js`). This is what
# makes the glue scenario able to catch a wrong/missing interface file — the
# other scenarios use a glue-less wrapper and cannot.
GLUE_IMPORT_WRAPPER = """
// The BARE specifiers a fresh jco wrapper carries. The packager rewrites them to
// `../glue/<name>.js`; this harness applies the same rule (see
// `rewrite_glue_specifiers`) so the scenario proves the rewrite rather than
// presupposing its output. The Rust test `glue_specifiers_become_relative_files`
// pins the packager's own implementation of the same rule.
import { createElement } from "@tairitsu-glue/document";
import { getStyle } from "@tairitsu-glue/element-css-inline-style";

const entry = () => {
  globalThis.__w3_entry_ran = true;
  const el = createElement("div");
  globalThis.__w3_glue_probe = { element: typeof el, style: typeof getStyle };
  const app = document.getElementById("app");
  if (app) app.textContent = "component booted";
};

const lifecycle = { start: entry };
export { lifecycle, lifecycle as "tairitsu-browser:full/lifecycle@0.2.0" };
"""

# The match-media control: imports the two interfaces the guest uses to honour
# `prefers-reduced-motion` and reads the simulated preference through them.
# `@tairitsu-glue/window` has to export `matchMedia` and
# `@tairitsu-glue/media-query-list` has to export `getMatches` — when either is
# missing the page's `buildImports` hands jco an object without the key and the
# read traps, which is exactly the defect this scenario pins.
MATCH_MEDIA_WRAPPER = """
import { matchMedia } from "@tairitsu-glue/window";
import { getMatches, getMedia } from "@tairitsu-glue/media-query-list";

const QUERY = "(prefers-reduced-motion: reduce)";

const entry = () => {
  globalThis.__w3_entry_ran = true;
  globalThis.__match_media = {
    // The REAL glue implementations, reached through the emitted modules.
    read() {
      const handle = matchMedia(QUERY);
      return { matches: getMatches(handle), media: getMedia(handle) };
    },
  };
  const app = document.getElementById("app");
  if (app) app.textContent = "component booted";
};

const lifecycle = { start: entry };
export { lifecycle, lifecycle as "tairitsu-browser:full/lifecycle@0.2.0" };
"""

GOOD_WRAPPER = """
// The shape `jco transpile` actually emits for a tairitsu component: a module
// namespace that exposes the WIT interfaces (no `instantiate` export), so the
// loader's `return mod` branch and the WIT entry resolution are both exercised.
const entry = () => {
  globalThis.__w3_entry_ran = true;
  const app = document.getElementById('app');
  if (app) app.textContent = 'component booted';
};

const lifecycle = { start: entry };
// The string-named re-export is exactly what jco emits for a WIT interface.
export { lifecycle, lifecycle as "tairitsu-browser:full/lifecycle@0.2.0" };
"""

# A component that cannot be instantiated: the loader must surface this, not
# swallow it and present a ready page.
BAD_BYTES_WRAPPER = """
export async function instantiate(imports) {
  throw new Error('core module is not a valid WebAssembly binary');
}
"""

# A component that instantiates but exposes no boot entry at all.
MISSING_ENTRY_WRAPPER = """
export async function instantiate(imports) {
  return { notAnEntry() {} };
}
"""

# A component that reaches for an import the page does not provide.
MISSING_IMPORT_WRAPPER = """
export async function instantiate(imports) {
  const name = 'wasi:cli/does-not-exist@0.2.0';
  const need = imports[name];
  if (!need) throw new Error('missing import: ' + name);
  return need.run();
}
"""

WRAPPERS = {
    "component": GOOD_WRAPPER,
    # Same component, same page — served with `script-src 'self'` so a page that
    # needed a blob URL or an inline module could not boot at all (D5).
    "csp": GOOD_WRAPPER,
    # Serves the REAL emitted glue modules and a wrapper that imports them.
    "glue-imports": GLUE_IMPORT_WRAPPER,
    "match-media": MATCH_MEDIA_WRAPPER,
    "capability-exact": GLUE_IMPORT_WRAPPER,
    "capability-undeclared": GLUE_IMPORT_WRAPPER,
    "capability-overreach": GLUE_IMPORT_WRAPPER,
    "capability-wasi": GLUE_IMPORT_WRAPPER,
    "custom-root": CUSTOM_ROOT_WRAPPER,
    "mount-conflict-shell": CUSTOM_ROOT_WRAPPER,
    "mount-conflict-page": CUSTOM_ROOT_WRAPPER,
    "mount-missing": CUSTOM_ROOT_WRAPPER,
    "mount-inner-app": CUSTOM_ROOT_WRAPPER,
    "worker-boot": WORKER_WRAPPER,
    "worker-refused": WORKER_WRAPPER,
    "worker-terminate": WORKER_WRAPPER,
    "worker-kill": DEAD_LOOP_WRAPPER,
    # The isolation scenario boots the same component, then drives the instance
    # API from the test side.
    "two-instances": GOOD_WRAPPER,
    "bad-bytes": BAD_BYTES_WRAPPER,
    "missing-entry": MISSING_ENTRY_WRAPPER,
    "missing-import": MISSING_IMPORT_WRAPPER,
}

FAILING = (
    "mount-conflict-shell",
    "mount-conflict-page",
    "mount-missing",
    "bad-bytes",
    "missing-entry",
    "missing-import",
    "capability-undeclared",
    "capability-overreach",
    "worker-refused",
    "capability-wasi",
)

# What the visible card must say for each control: the same "an error card
# exists" assertion would pass on a 404'd wrapper or a broken loader, so each
# control names the failure it is supposed to exercise.
EXPECTED_CARD = {
    "bad-bytes": "not a valid WebAssembly binary",
    "missing-entry": "none of the boot entries",
    "missing-import": "missing import: wasi:cli/does-not-exist@0.2.0",
    "capability-overreach": "does not provide",
    "capability-undeclared": "is not declared",
    "capability-wasi": "WASI modules the host does not provide",
    "worker-refused": "this lane cannot provide",
    "mount-conflict-shell": "mount-root-conflict",
    "mount-conflict-page": "mount-root-conflict",
    "mount-missing": "mount-root-missing",
}


def call(base, path, body=None):
    """POST/GET the shirabe debug API; unwrap the {ok, data, error} envelope."""
    req = urllib.request.Request(
        base + path,
        method="POST" if body is not None else "GET",
        data=None if body is None else json.dumps(body).encode(),
        headers={"content-type": "application/json"},
    )
    try:
        # Loopback must never go through an HTTP proxy: with `HTTP_PROXY` set
        # (common in this workspace) the debug API answers 502.
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        with opener.open(req, timeout=30) as resp:
            envelope = json.load(resp)
    except urllib.error.HTTPError as exc:
        # Non-2xx carries the same {ok, error} envelope; surface its message.
        detail = exc.read().decode(errors="replace")[:500]
        try:
            envelope = json.loads(detail)
        except json.JSONDecodeError:
            raise RuntimeError(f"{path} -> HTTP {exc.code}: {detail}") from exc
        raise RuntimeError(
            envelope.get("error") or f"{path} -> HTTP {exc.code}: {detail}"
        ) from exc
    if isinstance(envelope, dict) and envelope.get("ok") is False:
        raise RuntimeError(envelope.get("error") or f"{path} failed")
    if isinstance(envelope, dict) and "data" in envelope:
        return envelope["data"]
    return envelope


def evaluate(base, expression):
    """Evaluate in the page and return the JSON result."""
    data = call(base, "/evaluate", {"expression": expression})
    return data.get("result") if isinstance(data, dict) else data


def _free_port():
    """An unused loopback port (the process that binds it is a child anyway)."""
    import socket

    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def wait_healthy(base, timeout):
    deadline = time.time() + timeout
    last = None
    while time.time() < deadline:
        try:
            call(base, "/health")
            return
        except Exception as exc:  # noqa: BLE001 - probe loop
            last = exc
            time.sleep(0.2)
    raise RuntimeError(f"shirabe debug server at {base} never became healthy: {last}")


DEFAULT_FIXTURE = (
    '<div id="app" data-glue="ok">tairitsu browser-glue fixture</div>'
)

# The page's own placeholders (a subset of the packager's Tera context: only
# the ones that matter for a browser-loadable page).
PAGE_CONTEXT = {
    "charset": "utf-8",
    "lang": "en",
    "viewport": "width=device-width, initial-scale=1",
    "title": "tairitsu boot e2e",
    "body_class": "",
    "head": "",
    "favicon": "",
    "glue_bundle": "/glue-runtime.js",
    "wasm_file": "component.wasm",
    "v": "e2e",
}

# Minimal glue bundle for the component-only scenarios: the page probes these
# globals for its import map. The synthetic components do not need real glue; a
# stub keeps the page's `buildImports` green so the failures under test come
# from the component.
GLUE_STUB = """
globalThis.__TAIRITSU_GLUE__ = { INTERFACES: {} };
"""

GLUE_ENTRY = "packages/browser-glue/src/runtime/index.ts"


def _source_hash():
    """Content hash of the glue sources the bundle is built from."""
    import hashlib

    digest = hashlib.sha256()
    roots = [
        os.path.join(REPO_ROOT, "packages", "browser-glue", "src", "runtime"),
        os.path.join(REPO_ROOT, "packages", "browser-glue", "src", "glue"),
    ]
    files = []
    for root in roots:
        for dirpath, _dirnames, filenames in os.walk(root):
            for name in filenames:
                if name.endswith((".ts", ".mjs", ".js")):
                    files.append(os.path.join(dirpath, name))
    for path in sorted(files):
        digest.update(os.path.relpath(path, REPO_ROOT).encode())
        try:
            with open(path, "rb") as handle:
                digest.update(handle.read())
        except OSError:
            digest.update(b"<unreadable>")
    return digest.hexdigest()


def ensure_glue_bundle(dest):
    """The REAL glue bundle, or None.

    The isolation scenario must drive the shipped instance API, not a copy of
    it: a stand-in would let the control pass while the real container is
    broken (that exact divergence produced the W3 S1). A prebuilt
    `packages/browser-glue/dist/runtime.js` is used ONLY when its stamp names the
    CURRENT source hash — mtimes cannot tell "rebuilt after the edit" from
    "built from other code". Otherwise the bundle is built from `src` here.
    """
    dist_dir = os.path.join(REPO_ROOT, "packages", "browser-glue", "dist")
    committed = os.path.join(dist_dir, "runtime.js")
    stamp = os.path.join(dist_dir, ".glue-src-hash")
    if os.path.isfile(committed) and os.path.isfile(stamp):
        try:
            with open(stamp, encoding="utf-8") as handle:
                if handle.read().strip() == _source_hash():
                    shutil.copyfile(committed, dest)
                    return True
        except OSError:
            pass
    entry = os.path.join(REPO_ROOT, GLUE_ENTRY)
    if not os.path.isfile(entry):
        return False
    try:
        proc = subprocess.run(
            [
                "npx",
                "--yes",
                "esbuild@0.28.0",
                entry,
                "--bundle",
                f"--outfile={dest}",
                "--format=iife",
                "--platform=browser",
            ],
            capture_output=True,
            text=True,
            timeout=300,
        )
    except (OSError, subprocess.TimeoutExpired):
        return False
    return proc.returncode == 0 and os.path.isfile(dest)


DEFAULT_CAPABILITIES = os.path.join(
    REPO_ROOT, "packages", "browser-glue", "dist", "glue-esm", "default-capabilities.json"
)


def capability_declaration(scenario):
    """The `tairitsu-capabilities.json` this scenario is served with (W6)."""
    if not os.path.isfile(DEFAULT_CAPABILITIES):
        raise RuntimeError(
            "the default capability set is missing; run "
            "`node --experimental-strip-types packages/browser-glue/scripts/emit-glue-esm.ts`"
        )
    with open(DEFAULT_CAPABILITIES, encoding="utf-8") as handle:
        default = json.load(handle)

    if scenario == "capability-undeclared":
        # Declares only `document`; the wrapper imports `element-css-inline-style`,
        # so the host must refuse to satisfy it.
        return {"interfaces": ["document"], "wasiModules": []}
    if scenario == "capability-wasi":
        return {
            "interfaces": ["document", "element-css-inline-style"],
            "wasiModules": ["not-a-wasi-module"],
        }
    if scenario == "capability-overreach":
        # Declares an interface the host does not provide: the boot must fail
        # BEFORE instantiate, not hand back an opaque link error.
        return {
            "interfaces": default["interfaces"] + ["does-not-exist"],
            "wasiModules": default["wasiModules"],
        }
    # Scenarios that deliberately run the glue STUB provide no interfaces, so
    # their declaration is empty — otherwise the host would be asked for the
    # default set it does not have (which is exactly what W6 refuses to fake).
    STUB_SCENARIOS = {
        "component",
        "csp",
        "bad-bytes",
        "missing-entry",
        "missing-import",
        "fixture",
    }
    if scenario == "worker-refused":
        # The one control that makes the worker host's refusal observable: it
        # declares an interface the lane cannot provide (it has no DOM).
        return {"interfaces": ["document"], "wasiModules": []}
    if scenario in ("mount-conflict-shell", "mount-conflict-page", "mount-missing", "mount-inner-app"):
        # These exercise the mount check; a declaration failure would mask it.
        return {"interfaces": [], "wasiModules": []}
    if scenario in STUB_SCENARIOS or scenario in WORKER_SCENARIOS:
        return {"interfaces": [], "wasiModules": []}
    if scenario == "match-media":
        # Exactly the interfaces the wrapper imports. `window` and
        # `media-query-list` must both be provided or the boot refuses BEFORE
        # instantiate — which would hide the op-level defect this scenario is
        # for, so the declaration is minimal on purpose.
        return {
            "interfaces": ["window", "media-query-list"],
            "wasiModules": [],
        }
    if scenario == "capability-exact":
        # Exactly what the wrapper imports — the positive control.
        return {
            "interfaces": ["document", "element-css-inline-style"],
            "wasiModules": [],
        }
    return default


def render_worker_script():
    """Render `worker.template.js` the way the packager emits `glue-worker.js`."""
    with open(os.path.join(TEMPLATE_DIR, "worker.template.js"), encoding="utf-8") as fh:
        # The packager substitutes the build stamp; the harness must too, or the
        # worker dies on a ReferenceError that looks like a component failure.
        return fh.read().replace("__TAIRITSU_BUILD__", "e2e")


def render_boot_script():
    """Render `boot.template.js` the way the packager emits `boot.js` (W5)."""
    with open(os.path.join(TEMPLATE_DIR, "boot.template.js"), encoding="utf-8") as fh:
        boot = fh.read()
    boot = boot.replace("{{ v }}", PAGE_CONTEXT["v"]).replace(
        "{{ wasm_file }}", PAGE_CONTEXT["wasm_file"]
    )
    if "{{" in boot:
        raise RuntimeError("boot.template.js still carries a placeholder")
    return boot


WRAPPER_STEM = "tairitsu_fixture"
WORKER_SCENARIOS = {"worker-boot", "worker-terminate", "worker-refused", "worker-kill"}


def render_page(scenario=None):
    """Render `index.html.template` with the e2e context."""
    with open(os.path.join(TEMPLATE_DIR, "index.html.template"), encoding="utf-8") as fh:
        page = fh.read()
    if scenario == "custom-root":
        # W8: the host owns a panel and declares it as the mount root. The `#app`
        # the template ships must lose to it, and the host node inside must
        # survive the boot.
        # A host that mounts into its own panel has no page-level `#app`; leaving
        # one there is the conflict the boot refuses.
        page = page.replace(
            '<div id="app" class="tairitsu-boot-screen"><div>Loading…</div></div>',
            '<div id="host-panel"><p id="host-child">host owns this</p></div>'
            '<p id="outside">untouched</p>',
            1,
        )
        page = page.replace("<html ", '<html data-tairitsu-root="host-panel" ', 1)
    if scenario == "mount-inner-app":
        # The container already holds a server-rendered #app; the boot must give
        # the component its own shell and leave that content alone.
        page = page.replace(
            '<div id="app" class="tairitsu-boot-screen"><div>Loading…</div></div>',
            '<div id="panel"><div id="app"><p id="host-ssr">host ssr</p></div></div>',
            1,
        )
        page = page.replace("<html ", '<html data-tairitsu-root="panel" ', 1)
    if scenario in ("mount-conflict-shell", "mount-conflict-page", "mount-missing"):
        page = page.replace(
            '<div id="app" class="tairitsu-boot-screen"><div>Loading…</div></div>',
            '<div id="panel"><p id="host-child">keep</p></div>'
            '<div id="app" class="tairitsu-boot-screen"><div>Loading…</div></div>',
            1,
        )
        root = {
            "mount-conflict-shell": "app",
            "mount-conflict-page": "panel",
            "mount-missing": "no-such-panel",
        }[scenario]
        page = page.replace("<html ", '<html data-tairitsu-root="' + root + '" ', 1)
    if scenario in WORKER_SCENARIOS:
        # W7: the worker lane is opt-in through this attribute; without it the
        # page boots on the main thread and a "worker" scenario would pass for
        # the wrong reason.
        page = page.replace("<html ", "<html data-tairitsu-worker ", 1)
    for key, value in PAGE_CONTEXT.items():
        page = page.replace("{{ " + key + " }}", value)
        page = page.replace("{{" + key + "}}", value)
    for leftover in ("{{ head | safe }}", "{{ favicon | safe }}"):
        page = page.replace(leftover, "")
    if "{{" in page:
        raise RuntimeError("index.html.template still carries a placeholder: " + page[page.index("{{") : page.index("{{") + 40])
    return page


def rewrite_glue_specifiers(source):
    """`from '@tairitsu-glue/x'` → `from '../glue/x.js'`, versions dropped.

    The packager does this in Rust (`glue_specifier_extension`); the browser lane
    needs the same transformation to load the real modules, and applying it here
    (instead of writing the rewritten shape into the fixture) is what makes the
    `glue-imports` scenario exercise the rewrite.
    """
    import re

    rewritten = source.replace("from '@tairitsu-glue/", "from '../glue/").replace(
        'from "@tairitsu-glue/', 'from "../glue/'
    )
    pattern = re.compile(r"""((?:from|import)\s*\(?\s*['\"])(\.\./glue/[A-Za-z0-9._@-]+)(['\"])""")

    def add_extension(match):
        spec = match.group(2)
        if spec.endswith(".js"):
            return match.group(0)
        without_version = spec.split("@", 1)[0]
        return f"{match.group(1)}{without_version}.js{match.group(3)}"

    return pattern.sub(add_extension, rewritten)


def build_dist(scenario, dest):
    """A dist-shaped tree: the real page, the real loader, a stub component."""
    os.makedirs(os.path.join(dest, "component-wrapper"), exist_ok=True)
    with open(os.path.join(dest, "index.html"), "w", encoding="utf-8") as fh:
        fh.write(render_page(scenario))
    with open(os.path.join(dest, "boot.js"), "w", encoding="utf-8") as fh:
        fh.write(render_boot_script())
    with open(os.path.join(dest, "glue-worker.js"), "w", encoding="utf-8") as fh:
        fh.write(render_worker_script())
    with open(
        os.path.join(dest, "tairitsu-capabilities.json"), "w", encoding="utf-8"
    ) as fh:
        json.dump(capability_declaration(scenario), fh)
    if scenario in ("glue-imports", "match-media", "capability-exact", "capability-undeclared", "capability-overreach", "capability-wasi"):
        # The real build-time modules, copied exactly as the packager does.
        source = os.path.join(REPO_ROOT, "packages", "browser-glue", "dist", "glue-esm")
        if not os.path.isdir(source):
            raise RuntimeError(
                "the glue-imports control needs the emitted glue modules; run "
                "`node --experimental-strip-types packages/browser-glue/scripts/emit-glue-esm.ts`"
            )
        shutil.copytree(source, os.path.join(dest, "glue"))
        # The wrapper sits in component-wrapper/, so `../glue/` resolves to the
        # copy above — the same path the packager rewrites to.
    glue_path = os.path.join(dest, "glue-runtime.js")
    # `two-instances` needs the shipped bundle (the instance API lives there);
    # the component scenarios only need the page's import map to stay green.
    if scenario in ("two-instances", "glue-imports", "match-media", "capability-exact", "capability-undeclared", "capability-overreach", "capability-wasi", "worker-terminate", "custom-root"):
        if not ensure_glue_bundle(glue_path):
            raise RuntimeError(
                "the two-instances control needs the real glue bundle "
                f"({GLUE_ENTRY}); build it with `npx esbuild … --bundle`"
            )
    else:
        with open(glue_path, "w", encoding="utf-8") as fh:
            fh.write(GLUE_STUB)

    loader_src = os.path.join(TEMPLATE_DIR, "component-wrapper-loader.template.js")
    with open(loader_src, encoding="utf-8") as fh:
        loader = fh.read()
    # The dist's wasm stem is `component` (see PAGE_CONTEXT["wasm_file"]).
    # A REAL build names the wrapper after the wasm stem. Using a stem that is
    # not `component` is what makes a hardcoded wrapper path impossible to miss.
    loader = loader.replace("__WASM_STEM__", WRAPPER_STEM)
    with open(os.path.join(dest, "component-wrapper-loader.js"), "w", encoding="utf-8") as fh:
        fh.write(loader)
    shutil.copyfile(
        os.path.join(TEMPLATE_DIR, "component-boot.template.js"),
        os.path.join(dest, "component-boot.js"),
    )
    if scenario == "worker-kill":
        # The re-boot half needs a HEALTHY page in the same dist: the killed
        # component never returns, and the loader resolves the wrapper from the
        # stem, so a second directory is the honest way to serve both.
        healthy = os.path.join(dest, "healthy")
        os.makedirs(os.path.join(healthy, "component-wrapper"), exist_ok=True)
        with open(os.path.join(healthy, "component-wrapper", WRAPPER_STEM + ".js"), "w", encoding="utf-8") as fh:
            fh.write(WRAPPERS["worker-boot"])
        for name in ("boot.js", "component-boot.js", "component-wrapper-loader.js", "glue-worker.js", "glue-runtime.js"):
            source = os.path.join(dest, name)
            if os.path.isfile(source):
                shutil.copy2(source, os.path.join(healthy, name))
        with open(os.path.join(healthy, "index.html"), "w", encoding="utf-8") as fh:
            # The template points at the absolute /boot.js (W5, for route pages);
            # this sibling lives one level down and must load its OWN copy.
            fh.write(render_page("worker-boot").replace('src="/boot.js', 'src="boot.js'))
        with open(os.path.join(healthy, "tairitsu-capabilities.json"), "w", encoding="utf-8") as fh:
            json.dump({"interfaces": [], "wasiModules": []}, fh)
    wrapper_source = WRAPPERS[scenario]
    if scenario in ("glue-imports", "match-media", "capability-exact", "capability-undeclared", "capability-overreach", "capability-wasi"):
        rewritten = rewrite_glue_specifiers(wrapper_source)
        if "@tairitsu-glue/" in rewritten:
            raise RuntimeError("the glue specifier rewrite left a bare specifier")
        wrapper_source = rewritten
    with open(
        os.path.join(dest, "component-wrapper", WRAPPER_STEM + ".js"), "w", encoding="utf-8"
    ) as fh:
        fh.write(wrapper_source)
    # A placeholder core module: the synthetic wrappers never fetch it, but the
    # page's direct-load fallback checks magic bytes.
    with open(os.path.join(dest, "component.wasm"), "wb") as fh:
        fh.write(b"\x00asm\x0d\x00\x01\x00" + b"\x00" * 16)


# ── real-component: the one lane that boots no stub ────────────────────────
#
# Every other scenario synthesizes its component: `build_dist` writes a
# wrapper in the shape `jco transpile` emits and the page boots it. That tests
# the HOST well, but it is exactly why the A1 probe (T5
# in `_reports/ui-stack-restructure-20261211/A1-PROBE.md`) found blocking
# host defects the e2e never saw: nothing here ever loaded a component built by
# `tairitsu-web` through the packager.
#
# This scenario closes that gap. The component is `examples/e2e-real-component`,
# a real Rust crate whose WIT world, `lifecycle.start` export and WIT platform
# all come from `tairitsu-web`; the packager CLI builds it into its own dist.
# The assertions are therefore about the shipped path end to end (guest -> jco
# wrapper -> wrapper loader -> boot runtime -> browser-glue -> DOM).
#
# What makes the lane real is the BUILD, not the assertions: measured, a
# ~30-line hand-written stub that renders the same DOM (and patches the
# counter on click) satisfies every DOM assertion here. So the lane also
# asserts PROVENANCE, from two sides that a stub cannot reconcile:
#
#   * shirabe's `/network` log (CDP-side, page script cannot edit it) must hold
#     a 200 response for the same-origin `<stem>.core.wasm` — a 404 there is
#     404, and a page that fetched nothing has no entry at all;
#   * the page's own resource timeline must hold a same-origin core-module
#     entry whose `decodedBodySize` equals the core module's real byte count,
#     read off the dist — numbers a forged entry would also have to invent.
#
# Both name the same file, parsed (origin + last path segment), never a
# substring: the dist ships a root-level `<stem>.wasm`, and a stem can hide in a
# query string or a longer file name. What they prove is the LOAD, not
# instantiation — instantiation is only demonstrable from behaviour, and the
# update round-trip (a real instance re-renders and patches) is that evidence.
REAL_FIXTURE_DIR = os.path.join(REPO_ROOT, "examples", "e2e-real-component")
REAL_PACKAGE = "tairitsu-e2e-real-component"
# The dist names the wasm — and therefore the jco wrapper directory entry —
# after the crate with `-` folded to `_` (packager `build_component` /
# `write_component_wrapper_loader`).
REAL_WASM_STEM = REAL_PACKAGE.replace("-", "_")
REAL_DIST_DIR = os.path.join(REAL_FIXTURE_DIR, "dist")
# Sources the fixture must have. `--self-check` verifies them offline, so a
# deleted fixture fails the browser-free lane too, not only a browser run.
REAL_FIXTURE_FILES = ("Cargo.toml", os.path.join("src", "lib.rs"))
# The DOM ids the assertions read, all written by the fixture's `src/lib.rs`.
# The self-check pins that they are still there: renaming one in Rust would
# otherwise turn these assertions into silent no-ops.
REAL_DOM_IDS = ("real-component", "real-title", "real-count", "real-increment")
REAL_TITLE = "Tairitsu real component"
# What a loadable real build carries (`component` target). `glue/` and
# `wasi-shim/` are directories, checked separately.
REAL_DIST_FILES = (
    "index.html",
    "boot.js",
    "component-boot.js",
    "component-wrapper-loader.js",
    "tairitsu-capabilities.json",
    os.path.join("browser-glue", "__tairitsu_glue__.js"),
    os.path.join("component-wrapper", REAL_WASM_STEM + ".js"),
    # The jco wrapper's core module: the page instantiates THIS, and the
    # provenance check below looks for its fetch. A dist that lost it would pass
    # a completeness check that only knew about the wrapper entry.
    os.path.join("component-wrapper", REAL_WASM_STEM + ".core.wasm"),
    os.path.join("glue", "default-capabilities.json"),
    REAL_WASM_STEM + ".wasm",
)
REAL_DIST_DIRS = (
    "glue",
    "wasi-shim",
    # jco emits the WIT interface modules beside the wrapper entry.
    os.path.join("component-wrapper", "interfaces"),
)


def _tail(text, limit=2000):
    """The last `limit` characters of a command's output."""
    text = (text or "").strip()
    return text[-limit:]


def real_fixture_missing():
    """The fixture files that are absent, as repo-relative paths."""
    return [
        os.path.relpath(os.path.join(REAL_FIXTURE_DIR, name), REPO_ROOT)
        for name in REAL_FIXTURE_FILES
        if not os.path.isfile(os.path.join(REAL_FIXTURE_DIR, name))
    ]


def ensure_glue_esm():
    """The per-interface glue modules the packager copies into a dist (W5).

    `just glue-esm` emits them from the TypeScript sources; without them the
    packager refuses to build at all, and the emitted `default-capabilities.json`
    is the conservative default an undeclared component is served with.
    """
    manifest = os.path.join(
        REPO_ROOT, "packages", "browser-glue", "dist", "glue-esm", "default-capabilities.json"
    )
    if os.path.isfile(manifest):
        return
    script = os.path.join(
        REPO_ROOT, "packages", "browser-glue", "scripts", "emit-glue-esm.ts"
    )
    proc = subprocess.run(
        ["node", "--experimental-strip-types", script],
        cwd=REPO_ROOT,
        capture_output=True,
        text=True,
        timeout=300,
    )
    if proc.returncode != 0 or not os.path.isfile(manifest):
        raise RuntimeError(
            "the emitted glue modules are missing and could not be built "
            "(`node --experimental-strip-types "
            "packages/browser-glue/scripts/emit-glue-esm.ts`):\n" + _tail(proc.stderr)
        )


def ensure_glue_runtime_bundle():
    """`packages/browser-glue/dist/runtime.js`, built on demand.

    The packager copies this bundle into the dist as the page's `glue-runtime`
    (W4 instance API + every glue implementation). It resolves it from the
    monorepo path only, so a checkout that never ran `just build-glue-runtime`
    cannot produce a loadable dist.
    """
    dest = os.path.join(REPO_ROOT, "packages", "browser-glue", "dist", "runtime.js")
    if os.path.isfile(dest):
        return
    os.makedirs(os.path.dirname(dest), exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="tairitsu-glue-") as tmp:
        built = os.path.join(tmp, "runtime.js")
        # The same builder the isolation scenario uses; it prefers the
        # committed bundle only when its stamp matches the current sources, so
        # a stale artifact can never stand in for the runtime under test.
        if not ensure_glue_bundle(built):
            raise RuntimeError(
                "the glue runtime bundle is missing and could not be built "
                f"({GLUE_ENTRY} -> esbuild); run `just build-glue-runtime`"
            )
        shutil.move(built, dest)


# What the fallback build of the packager CLI asks for, and why it is NOT the
# default feature set: `default` pulls `dev-server` -> `ssr` -> `tairitsu-ssr`,
# and that crate does not compile against the wasmtime 48 line (its build-script
# stubs return `anyhow::Error` where wasmtime 48 has its own `Error` type), so a
# default-features build of the CLI dies before it ever touches a component.
# `cli` carries the whole `build --target component` path (clap + tokio + reqwest
# + the wasm/jco pipeline); it only drops dev-server, debug-browser, vtty,
# visual-diff and SSR pre-rendering, none of which this lane uses.
PACKAGER_FEATURES = ("--no-default-features", "--features", "cli")


def packager_binary():
    """The packager CLI that builds the real dist, building it if needed.

    Resolution order: `TAIRITSU_PACKAGER_BIN`, then the checkout's own
    `target/{release,debug}/tairitsu`, then `tairitsu` on PATH, and only then a
    local build (see `PACKAGER_FEATURES` for why that build is not the default
    feature set).
    """
    override = os.environ.get("TAIRITSU_PACKAGER_BIN")
    if override:
        if not os.path.isfile(override):
            raise RuntimeError(f"TAIRITSU_PACKAGER_BIN={override} is not a file")
        return override
    target_dir = os.environ.get("CARGO_TARGET_DIR") or os.path.join(REPO_ROOT, "target")
    for profile in ("release", "debug"):
        candidate = os.path.join(target_dir, profile, "tairitsu")
        if os.path.isfile(candidate):
            return candidate
    installed = shutil.which("tairitsu")
    if installed:
        return installed
    command = ["cargo", "build", "--package", "tairitsu-packager", *PACKAGER_FEATURES]
    print(
        "real-component: no tairitsu CLI found, building it first: "
        + " ".join(command)
        + " (set TAIRITSU_PACKAGER_BIN to reuse one)",
        file=sys.stderr,
    )
    proc = subprocess.run(command, cwd=REPO_ROOT, capture_output=True, text=True)
    built = os.path.join(target_dir, "debug", "tairitsu")
    if proc.returncode != 0 or not os.path.isfile(built):
        raise RuntimeError(
            "`" + " ".join(command) + "` failed:\n" + _tail(proc.stderr)
        )
    return built


RUSTUP_SHIM = '''#!/usr/bin/env python3
"""A `rustup` stand-in for the packager's wasip2 preflight (probe report T1).

`tairitsu build` shells out to `rustup target list --installed` before it
compiles anything. On a host that has the target installed but no `rustup`
binary (a distro toolchain, a shared sysroot — this workspace's own state) that
preflight fails for a reason that says nothing about the target. This stand-in
answers from `rustc --print sysroot`, i.e. from the target directories the
compiler will really use, so it cannot report a target that is not installed.
Nothing else is implemented: any other invocation exits non-zero.
"""
import os
import shutil
import subprocess
import sys


def sysroot():
    rustc = shutil.which('rustc') or 'rustc'
    out = subprocess.run([rustc, '--print', 'sysroot'], capture_output=True, text=True)
    return out.stdout.strip()


def installed_targets():
    rustlib = os.path.join(sysroot(), 'lib', 'rustlib')
    try:
        names = sorted(os.listdir(rustlib))
    except OSError:
        return []
    return [name for name in names if os.path.isdir(os.path.join(rustlib, name, 'lib'))]


args = sys.argv[1:]
if args[:3] == ['target', 'list', '--installed']:
    for name in installed_targets():
        print(name)
    sys.exit(0)
if args[:2] == ['target', 'list']:
    # `--installed` absent: rustup prints its whole catalogue. The packager
    # only ever asks for the installed set, so answer with that instead of
    # inventing a catalogue.
    for name in installed_targets():
        print(name)
    sys.exit(0)
sys.stderr.write('rustup shim: only `target list [--installed]` is implemented\\n')
sys.exit(1)
'''


def rustup_target_shim(directory):
    """Write the `rustup` stand-in into `directory`; returns the note to print.

    Used ONLY when `rustup` is absent (the packager's preflight is a hard
    dependency — probe report T1). The shim reports the compiler's real
    installed-target set, so it cannot make an uninstalled target look present.
    """
    path = os.path.join(directory, "rustup")
    with open(path, "w", encoding="utf-8") as fh:
        fh.write(RUSTUP_SHIM)
    os.chmod(path, 0o755)
    return (
        "no `rustup` on PATH: giving the packager's wasip2 preflight a stand-in "
        "that reports the targets the compiler really has installed (probe "
        "report T1 — the preflight is a hard rustup dependency)"
    )



def ensure_workspace_lock():
    """Bring the workspace `Cargo.lock` up to date, which `--locked` requires.

    Two reasons this is not optional: the repo gitignores `Cargo.lock`, and the
    packager always builds with `--locked`. A fresh checkout has no lock at all,
    and a lock that predates an edit to a member's dependencies is stale — both
    make `tairitsu build` fail on a lock problem instead of on the component.

    `cargo metadata` resolves the workspace and writes the lock while KEEPING
    the versions already pinned (`generate-lockfile` would re-resolve all of
    them). Offline first: the shared registry cache usually has everything.
    """
    lock = os.path.join(REPO_ROOT, "Cargo.lock")
    failures = []
    for extra in (["--offline"], []):
        proc = subprocess.run(
            ["cargo", "metadata", "--format-version", "1", *extra],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            timeout=900,
        )
        if proc.returncode == 0 and os.path.isfile(lock):
            return
        failures.append(_tail(proc.stderr))
    raise RuntimeError(
        "the workspace Cargo.lock could not be resolved (`cargo metadata`); "
        "the packager builds with --locked:\n" + "\n".join(failures)
    )


def build_real_dist():
    """Build `examples/e2e-real-component` through the packager; return the dist.

    Nothing here synthesizes a wrapper: the dist is the packager's own output.
    A missing toolchain is a hard error naming what to install — the lane is
    opt-in (`just browser-e2e-real`), so silence would be worse than a stop.
    """
    missing = real_fixture_missing()
    if missing:
        raise RuntimeError(
            "the real-component fixture is missing: " + ", ".join(missing)
        )
    ensure_glue_esm()
    ensure_glue_runtime_bundle()
    ensure_workspace_lock()
    binary = packager_binary()
    print(f"real-component: building {REAL_PACKAGE} with {binary}", file=sys.stderr)
    env = dict(os.environ)
    # T2 in the probe report: the packager resolves the guest at
    # `<workspace root>/target/wasm32-wasip2/<profile>/<crate>.wasm` and never
    # passes `--target-dir` to cargo, so a CARGO_TARGET_DIR in the environment
    # sends the artifact somewhere the packager will not look.
    if env.pop("CARGO_TARGET_DIR", None):
        print(
            "real-component: dropping CARGO_TARGET_DIR for the build — the "
            "packager resolves the guest under <workspace>/target (probe report T2)",
            file=sys.stderr,
        )
    with tempfile.TemporaryDirectory(prefix="tairitsu-real-toolchain-") as shims:
        if shutil.which("rustup") is None:
            print("real-component: " + rustup_target_shim(shims), file=sys.stderr)
            env["PATH"] = shims + os.pathsep + env.get("PATH", "")
        # `--debug` selects the packager's `dev-wasm` profile: same dist shape
        # and same jco/glue pipeline as a release build, without paying for a
        # whole-workspace release LTO on every e2e run.
        proc = subprocess.run(
            [binary, "build", "--target", "component", "--debug"],
            cwd=REAL_FIXTURE_DIR,
            env=env,
            capture_output=True,
            text=True,
            timeout=3600,
        )
        if proc.returncode != 0:
            raise RuntimeError(
                f"the packager could not build the real component (exit {proc.returncode}):\n"
                + _tail(proc.stdout)
                + "\n"
                + _tail(proc.stderr)
            )
    incomplete = [
        name for name in REAL_DIST_FILES if not os.path.isfile(os.path.join(REAL_DIST_DIR, name))
    ]
    incomplete += [
        name for name in REAL_DIST_DIRS if not os.path.isdir(os.path.join(REAL_DIST_DIR, name))
    ]
    if incomplete:
        raise RuntimeError(
            "the packager's dist is incomplete: " + ", ".join(incomplete)
        )
    print("real-component: dist -> " + REAL_DIST_DIR, file=sys.stderr)
    return REAL_DIST_DIR


CSP_POLICY = "script-src 'self' 'wasm-unsafe-eval'; object-src 'none'; base-uri 'none'"


class _QuietHandler(http.server.SimpleHTTPRequestHandler):
    def end_headers(self):
        if getattr(self.server, "csp", None):
            self.send_header("Content-Security-Policy", self.server.csp)
        super().end_headers()

    def log_message(self, *_args):  # noqa: D401 - silence the per-request log
        return


def serve(directory, csp=None):
    """Serve `directory` on an ephemeral port; returns (server, thread, url)."""
    handler = functools.partial(_QuietHandler, directory=directory)
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    server.csp = csp
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    port = server.server_address[1]
    return server, thread, f"http://127.0.0.1:{port}"


# ── CDP media emulation (the match-media scenario) ──────────────────────────
#
# shirabe's debug API deliberately exposes no raw CDP surface: it speaks only
# the handful of domains the scenarios need. Simulating a media preference
# (`Emulation.setEmulatedMedia`) is not one of them, and adding a debug endpoint
# for one scenario would widen that API for every caller.
#
# shirabe DOES launch Chromium with `--remote-debugging-port=<free port>`, so the
# browser-level websocket is reachable on loopback; this helper finds that port
# from the running process table and drives the one command it needs. It is
# opt-in per scenario and skipped (not failed) when the websocket client is
# absent, so the scenario degrades to "matches is a real boolean" on a host
# without `websocket-client`.
MEDIA_FEATURE = "prefers-reduced-motion"


def _devtools_port(parent_pid):
    """The Chromium devtools port the browser child of `parent_pid` opened, or None.

    Scoping to the CHILD processes of the shirabe instance this run started is
    not a detail. A plain `ps` scan for `--remote-debugging-port` finds the
    machine's other Chrome instances first — this host has a persistent
    profile browser on a fixed port (AGENTS §10.6: reuse the existing CDP
    endpoint, never spawn a second profile), and driving THAT one would flip a
    media preference in somebody else's browser while the shirabe page under
    test never changed. Only the children of our own debug server are ours.
    """
    def children(pid):
        try:
            out = subprocess.run(
                ["ps", "-o", "pid=", "--ppid", str(pid)], capture_output=True, text=True, timeout=10
            ).stdout
            return [int(line) for line in out.split() if line.strip().isdigit()]
        except (OSError, subprocess.TimeoutExpired):
            return []

    frontier = children(parent_pid)
    seen = set()
    while frontier:
        pid = frontier.pop()
        if pid in seen:
            continue
        seen.add(pid)
        try:
            args = subprocess.run(
                ["ps", "-o", "args=", "-p", str(pid)], capture_output=True, text=True, timeout=10
            ).stdout
        except (OSError, subprocess.TimeoutExpired):
            continue
        for token in args.split():
            if token.startswith("--remote-debugging-port="):
                try:
                    return int(token.split("=", 1)[1])
                except ValueError:
                    return None
        frontier.extend(children(pid))
    return None


class CdpMedia:
    """Flip `Emulation.setEmulatedMedia` on the page shirabe is driving."""

    def __init__(self, port, page_url):
        import websocket  # imported here: the lane stays optional
        self._page_url = page_url

        self._websocket = websocket
        version = json.load(
            urllib.request.urlopen(
                f"http://127.0.0.1:{port}/json/version", timeout=10
            )
        )
        # Chromium rejects a websocket whose Origin it does not allow; the lane
        # is a local driver, not a web page, so the origin is suppressed.
        self._ws = websocket.create_connection(
            version["webSocketDebuggerUrl"], timeout=20, suppress_origin=True
        )
        self._id = 0
        # Discovered before any session exists, so it goes out browser-level.
        self._session = None
        targets = self._send("Target.getTargets")["result"]["targetInfos"]
        pages = [t for t in targets if t["type"] == "page" and not t.get("url", "").startswith("chrome://")]
        if not pages:
            raise RuntimeError("the browser has no page target to attach to")
        # `Emulation.setEmulatedMedia` is a PAGE-domain command: sent on the
        # browser-level session it answers `-32601 wasn't found`. Attach to the
        # page we are testing and send every command on that session.
        #
        # Attach to the page we NAVIGATED TO, by URL, not "the last page": a
        # scenario's own server keeps a previous scenario's loopback page open,
        # and every scenario boots the same page shape, so a wrong tab would not
        # reliably fail — it would just read an unchanged preference. The port is
        # already scoped to this run's shirabe children, so this only has to
        # disambiguate among OUR tabs. Fallbacks stay loud: an exact-URL match,
        # then a same-origin match, then the last non-blank page.
        def origin(url):
            return url.split("/", 3)[:3]

        target = next((t for t in pages if t.get("url") == page_url), None)
        if target is None:
            target = next(
                (t for t in pages if t.get("url") and origin(t["url"]) == origin(page_url)),
                None,
            )
        if target is None:
            target = next(
                (t for t in reversed(pages) if t.get("url") not in ("", "about:blank")),
                pages[-1],
            )
        self._session = self._send(
            "Target.attachToTarget", {"targetId": target["targetId"], "flatten": True}
        )["result"]["sessionId"]

    def _send(self, method, params=None):
        self._id += 1
        message = {"id": self._id, "method": method}
        if self._session:
            message["sessionId"] = self._session
        if params:
            message["params"] = params
        self._ws.send(json.dumps(message))
        while True:
            reply = json.loads(self._ws.recv())
            if reply.get("id") == self._id:
                return reply

    def set_feature(self, value):
        """`reduce` / `no-preference` for prefers-reduced-motion; raises on refusal."""
        reply = self._send(
            "Emulation.setEmulatedMedia",
            {"features": [{"name": MEDIA_FEATURE, "value": value}]},
        )
        if "error" in reply:
            # A silent no-op here would make the assertions below pass on an
            # unchanged preference, so a refusal is a hard error.
            raise RuntimeError(f"Emulation.setEmulatedMedia({value}) refused: {reply['error']}")
        return reply

    def close(self):
        try:
            self._ws.close()
        except OSError:
            pass


def check_boot_state(state, scenario, *, real_dist=False):
    """The W3 assertions over ONE observed page state (pure: no browser).

    `state` = {ready, error, entryRan, appText}. Split out so `--self-check`
    can prove the assertions still bite (a control that cannot fail is not a
    control).
    """
    failures = []
    if not isinstance(state, dict):
        return [f"page state unreadable: {state!r}"]

    if scenario in ("capability-undeclared", "capability-overreach", "capability-wasi") and state.get("error") != "capability-denied":
        failures.append(
            "a capability mismatch was not reported as capability-denied "
            f"(got {state.get('error')!r})"
        )
    if scenario.startswith("mount-"):
        # A refused mount root has no guest shell to write a card into: the
        # machine signal is the kind, and the run loop asserts it (plus that the
        # host's own content survived).
        return failures
    if scenario in FAILING:
        if state.get("ready") is not None:
            failures.append(f"failed component reported ready ({state['ready']!r})")
        if not state.get("error"):
            failures.append("failed component set no data-tairitsu-error")
        if state.get("entryRan"):
            failures.append("failed component ran an entry")
        if "Tairitsu boot error" not in (state.get("appText") or ""):
            failures.append("no visible error card in #app")
        expected = EXPECTED_CARD.get(scenario)
        if expected and expected not in (state.get("appText") or ""):
            failures.append(f"{scenario}: the card does not name the failure ({expected!r} missing)")
    else:
        if scenario == "worker-kill":
            # The page is stuck on purpose (the component never returns); its
            # step-by-step probe owns the assertions. This must come BEFORE the
            # generic ready check, or the control could never pass.
            return failures
        if state.get("ready") != "hydrated":
            failures.append(f"good component not ready (ready={state.get('ready')!r})")
        if state.get("error"):
            failures.append(f"good component reported an error ({state['error']!r})")
        if scenario in WORKER_SCENARIOS:
            # The entry runs in the Worker: this pure check only sees ready/no
            # error; the "was it really the Worker" half lives in the run loop
            # (it needs the page).
            return failures
        if real_dist:
            # A real build is not instrumented: ready + no error is the whole
            # contract we can observe from the outside.
            return failures
        if not state.get("entryRan"):
            failures.append("the component's boot entry never ran")
        if "component booted" not in (state.get("appText") or ""):
            failures.append("#app was not updated by the component")
    return failures


ISOLATION_PROBE = """(() => {
    const api = globalThis.__TAIRITSU_INSTANCES__;
    if (!api) return { error: "the glue bundle exposed no instance API" };
    const A = api.current();
    const B = api.create();

    const store = (instance, value) => api.withInstance(instance, () => {
        const handle = globalThis.__nextHandle++;
        globalThis.__elementHandles.set(handle, value);
        return handle;
    });

    const handleB = store(B, { owner: "B" });
    const handleA = store(A, { owner: "A" });
    const inA = api.withInstance(A, () => globalThis.__elementHandles.get(handleA));
    const inB = api.withInstance(B, () => globalThis.__elementHandles.get(handleB));
    const crossRead = api.withInstance(A, () => globalThis.__elementHandles.get(handleB));

    api.dispose(A);
    const afterDisposeA = api.withInstance(A, () => globalThis.__elementHandles.get(handleA));
    const stillInB = api.withInstance(B, () => globalThis.__elementHandles.get(handleB));

    return {
        error: null,
        aOwner: inA && inA.owner,
        bOwner: inB && inB.owner,
        crossRead: crossRead === undefined ? null : (crossRead.owner || "?"),
        afterDisposeA: afterDisposeA === undefined ? null : "still resolvable",
        stillInB: stillInB && stillInB.owner,
        aDisposed: A.disposed,
        bDisposed: B.disposed,
        api_ok: true,
    };
})()"""


def check_isolation(state):
    """W4 acceptance ①/②: no cross-talk, and dispose reclaims only its own."""
    failures = []
    if not isinstance(state, dict) or state.get("error"):
        return [f"isolation probe failed: {(state or {}).get('error') if isinstance(state, dict) else state}"]
    if state.get("aOwner") != "A":
        failures.append(f"instance A resolved {state.get('aOwner')!r} from its own handle")
    if state.get("bOwner") != "B":
        failures.append(f"instance B resolved {state.get('bOwner')!r} from its own handle")
    if state.get("crossRead") is not None:
        failures.append(
            f"instance A could read B's handle ({state.get('crossRead')!r}) - handles cross instances"
        )
    if state.get("afterDisposeA") is not None:
        failures.append("a disposed instance's handle still resolved")
    if not state.get("aDisposed"):
        failures.append("the disposed instance was not marked disposed")
    if state.get("bDisposed"):
        failures.append("disposing A also disposed B")
    if state.get("stillInB") != "B":
        failures.append(f"disposing A broke B ({state.get('stillInB')!r})")
    return failures


def assert_boot_contract(base, scenario, *, real_dist=False):
    """Observe the live page, then apply the W3 assertions."""
    state = evaluate(
        base,
        """(() => {
            const root = document.documentElement;
            return {
                ready: root.dataset.tairitsuReady || null,
                error: root.dataset.tairitsuError || null,
                entryRan: globalThis.__w3_entry_ran === true,
                appText: (document.getElementById('app') || {}).textContent || '',
                bodyText: document.body ? document.body.innerText : '',
            };
        })()""",
    )
    return check_boot_state(state, scenario, real_dist=real_dist)




# Negative controls for this lane, each one run (apply -> observe -> revert)
# rather than reasoned about:
#
#   MUT:e2e-real-component-stub — put a JavaScript stub wrapper back where the
#   packager wrote `component-wrapper/<stem>.js`. This one renders nothing, so
#   `check_real_component` reds on "the first render never landed". A stub that
#   DOES render the same DOM reds on the provenance check instead; both were
#   measured, and so were the two shapes a looser predicate let through:
#   a stub that fetches the root `<stem>.wasm` once, and one that fetches the
#   right name at a 404 path (both red — the predicate parses origin and the last
#   path segment, and the network log reports the status).
#
#   MUT:e2e-real-component-forged-timeline — a rendering stub that monkeypatches
#   `performance.getEntriesByType` to claim a 200 core-module load and fetches
#   nothing: the page-side numbers are forged, so only the CDP-side network log
#   can see it, and it does ("the component core module was not loaded").
#
#   MUT:e2e-real-component-no-round-trip — delete the round-trip branch from
#   `check_real_component`. The self-check probes that pin it ("never driven" /
#   "did not land") stop biting, so `--self-check` exits 1 and names them: the
#   assertion cannot be dropped without the browser-free lane going red.
#
#   MUT:e2e-real-component-throwing-guest — make the guest's boot entry throw
#   (a panic inside `tairitsu_component_bootstrap` traps the wasm). The boot
#   runtime reports `entry-failed`, so the check reds on both the boot error
#   and the console/exception surface.
#

# ── real-component assertions ──────────────────────────────────────────────

REAL_PROBE_STATE = """(() => {
    const text = (id) => {
        const node = document.getElementById(id);
        return node ? node.textContent : null;
    };
    return {
        // The origin the provenance check compares against: a resource entry
        // from another origin proves nothing about THIS page's component.
        origin: location.origin,
        ready: document.documentElement.dataset.tairitsuReady || null,
        error: document.documentElement.dataset.tairitsuError || null,
        root: !!document.getElementById('real-component'),
        title: text('real-title'),
        count: text('real-count'),
        button: !!document.getElementById('real-increment'),
    };
})()"""

# Mark the first render's root before the update. A patch keeps the element;
# a re-mount (ReplaceNode at the root) drops the attribute. That is how
# "the update patched the DOM" is told apart from "the update redrew it".
REAL_MARK_ROOT = """(() => {
    const root = document.getElementById('real-component');
    if (!root) return false;
    root.setAttribute('data-e2e-patch-probe', 'kept');
    return true;
})()"""

REAL_CLICK_INCREMENT = """(() => {
    const button = document.getElementById('real-increment');
    if (!button) return false;
    button.click();
    return true;
})()"""

REAL_READ_COUNT = "(document.getElementById('real-count') || {}).textContent ?? null"

REAL_READ_ROOT_MARK = """(() => {
    const root = document.getElementById('real-component');
    return !!(root && root.getAttribute('data-e2e-patch-probe') === 'kept');
})()"""

# The provenance probe: a REAL build's jco wrapper fetches the component's core
# module. A hand-made stub that renders the same DOM never does, so this is the
# one signal in the lane a stub cannot satisfy by copying markup (measured: a
# ~30-line stub passes every DOM assertion below).
REAL_READ_WASM = """(() => {
    return performance.getEntriesByType('resource')
        .filter((entry) => entry.name.split('?')[0].endsWith('.wasm'))
        .map((entry) => ({
            name: entry.name,
            transferSize: entry.transferSize,
            // What the server actually sent: a forged entry has to invent these
            // too, and the network log below is checked independently.
            decodedBodySize: entry.decodedBodySize,
            responseStatus: entry.responseStatus,
        }));
})()"""

REAL_READ_SURFACE = """(() => ({
    ready: document.documentElement.dataset.tairitsuReady || null,
    error: document.documentElement.dataset.tairitsuError || null,
}))()"""


def real_component_console_errors(base):
    """Everything the page LOGGED at error level since it loaded.

    The boot runtime reports instantiate / entry failures with `console.error`,
    so this is where a failed boot becomes visible even when the DOM happens to
    look filled. It is NOT the exception surface: an uncaught exception that
    never logs anything does not reach here (measured) — `assert_real_component`
    reads shirabe's `/errors` for those.
    """
    data = call(base, "/console")
    entries = data.get("entries") if isinstance(data, dict) else None
    if entries is None:
        raise RuntimeError(
            "shirabe's console endpoint returned no entries, so the exception "
            f"surface cannot be asserted: {data!r}"
        )
    errors = []
    for entry in entries:
        if not isinstance(entry, dict):
            continue
        level = str(entry.get("level", "")).lower()
        if level in ("error", "assert"):
            errors.append(str(entry.get("text", "")).strip()[:300])
    return errors


def real_component_page_errors(base):
    """Uncaught exceptions and unhandled rejections, from shirabe's `/errors`.

    `/console` only carries what the page logged; the lead's probe (a throw
    inside a `setTimeout`, with the counter still updating) passed every other
    assertion in this lane. On shirabe 0.2.2 the unhandled rejections arrive in
    the `errors` list too — its `unhandled_rejections` field has no writer yet
    (shirabe #84) — so the second field is read defensively: if a future shirabe
    starts filling it, it is judged, and today it is simply empty.
    """
    data = call(base, "/errors")
    if not isinstance(data, dict):
        raise RuntimeError(f"shirabe's /errors returned no payload: {data!r}")
    errors = data.get("errors")
    rejections = data.get("unhandled_rejections")
    if not isinstance(errors, list) or not isinstance(rejections, list):
        raise RuntimeError(
            f"shirabe's /errors payload is not the documented shape: {data!r}"
        )
    reported = []
    for entry in errors:
        message = entry.get("message") if isinstance(entry, dict) else entry
        reported.append("uncaught " + str(message).strip()[:200])
    for entry in rejections:
        if isinstance(entry, dict):
            reason = entry.get("reason") or entry.get("message") or entry
        else:
            reason = entry
        reported.append("unhandled rejection " + str(reason).strip()[:200])
    return reported


def real_component_network(base):
    """The page's requests, as CDP saw them (shirabe `/network`).

    The page-side timeline is script-visible and therefore forgeable: a stub can
    replace `performance.getEntriesByType` and invent a 200 for the core module.
    This list comes from the browser, not from page script, so it is the
    authoritative half of the provenance check — and it is where a 404 on the
    core module shows up as 404 instead of as a resource entry.
    """
    data = call(base, "/network")
    if not isinstance(data, dict):
        raise RuntimeError(f"shirabe's /network returned no payload: {data!r}")
    resources = data.get("resources")
    if not isinstance(resources, list):
        raise RuntimeError(
            "shirabe's /network payload has no resources list; the core-module "
            f"load cannot be judged: {data!r}"
        )
    return resources


def drive_real_update_round_trip(base, expected="1", timeout=20.0):
    """Click the guest's button, then wait for the patched DOM.

    A real DOM click on a button the GUEST rendered: the host delivers the
    event through the glue, the guest's handler sets a signal, the runtime
    re-renders, the differ produces patches and they land in the DOM. Nothing
    in that chain is stubbed, so a break anywhere leaves the count unchanged.
    """
    observed = {"round_trip": None, "in_place": None, "after": None}
    if evaluate(base, REAL_MARK_ROOT) is not True:
        return observed
    if evaluate(base, REAL_CLICK_INCREMENT) is not True:
        return observed
    text = None
    deadline = time.time() + timeout
    while time.time() < deadline:
        text = evaluate(base, REAL_READ_COUNT)
        if text == expected:
            break
        time.sleep(0.1)
    observed["round_trip"] = text
    observed["in_place"] = evaluate(base, REAL_READ_ROOT_MARK)
    observed["after"] = evaluate(base, REAL_READ_SURFACE)
    return observed


REAL_HEALTHY_OBSERVED = {
    # The page's own origin, as the probe reads it back off the page.
    "page_origin": "http://127.0.0.1:1",
    "state": {
        "origin": "http://127.0.0.1:1",
        "ready": "hydrated",
        "error": None,
        "root": True,
        "title": REAL_TITLE,
        "count": "0",
        "button": True,
    },
    "round_trip": "1",
    "in_place": True,
    "after": {"ready": "hydrated", "error": None},
    # The jco wrapper loads the component's core module from the page's own
    # origin; a stub that copies the markup does not (that is the whole point of
    # this entry). Both sides carry the core module's real byte count, which a
    # forged resource entry also has to invent.
    "core_wasm_bytes": 408466,
    "network": [
        {
            "url": "http://127.0.0.1:1/component-wrapper/"
            + REAL_WASM_STEM
            + ".core.wasm",
            "status": 200,
            "size": 408466.0,
            "failed": None,
        }
    ],
    "wasm": [
        {
            "name": "http://127.0.0.1:1/component-wrapper/"
            + REAL_WASM_STEM
            + ".core.wasm",
            "responseStatus": 200,
            "decodedBodySize": 408466,
            "transferSize": 408766,
        }
    ],
    "console_errors": [],
    "page_errors": [],
}

def real_core_wasm_url(name, origin):
    """True when `name` is the same-origin URL of the component core module.

    Parsed, not substring-matched: the dist ships a root-level `<stem>.wasm`,
    the stem can appear in a query string or in a longer file name, and any
    cross-origin URL can end in the right name. The last path segment must BE
    `<stem>.core.wasm`, and the origin must be the page's own.
    """
    if not isinstance(name, str) or not isinstance(origin, str) or not origin:
        return False
    try:
        parsed = urllib.parse.urlsplit(name)
    except ValueError:
        return False
    if parsed.scheme not in ("http", "https"):
        return False
    if f"{parsed.scheme}://{parsed.netloc}" != origin.rstrip("/"):
        return False
    return parsed.path.rsplit("/", 1)[-1] == REAL_WASM_STEM + ".core.wasm"


def real_page_origin_usable(origin):
    """False for a missing origin or an opaque one.

    `about:blank` (and any sandboxed frame) reports `location.origin` as the
    string "null", which is not an origin to compare against: that is a page we
    cannot judge, distinct from a page that judged itself and did not load the
    module.
    """
    return isinstance(origin, str) and bool(origin.strip()) and origin.strip() != "null"


def real_core_module_failures(observed):
    """Two independent proofs that the component core module was LOADED.

    Both name the same thing — the same-origin `<stem>.core.wasm` — from two
    sides a stub cannot reconcile:

      * `network`: shirabe's `/network` log, which comes from CDP. A 404 on the
        core module appears here as `status: 404`, and page script cannot edit
        it, so a forged `performance` timeline does not help.
      * `wasm`: the page's own resource timeline, checked for a 200 (when the
        browser reports `responseStatus`) and for the core module's exact byte
        count — numbers a forged entry would also have to invent.

    What both prove is the LOAD, not instantiation: instantiation is only
    demonstrable from behaviour, and the update round-trip is that demonstration.
    """
    failures = []
    origin = observed.get("page_origin")
    expected = observed.get("core_wasm_bytes")
    expected_label = (
        f"exactly {expected} bytes" if expected is not None else "any size"
    )

    if not real_page_origin_usable(origin):
        return [
            "the component core-module load could not be judged: the page origin "
            "is missing or opaque"
        ]

    network = observed.get("network")
    if not isinstance(network, list):
        failures.append(
            "the component core-module load could not be judged: no network log"
        )
    else:
        loaded = [
            entry
            for entry in network
            if isinstance(entry, dict)
            and real_core_wasm_url(entry.get("url") or entry.get("name"), origin)
            and entry.get("status") == 200
            and not entry.get("failed")
        ]
        if not loaded:
            # No byte comparison here on purpose: the network log's size field
            # includes encoded/transfer overhead (measured 408,662 for a
            # 408,466-byte module), so it cannot be the file size. A 200 is the
            # unforgeable half; the byte count is checked below, from the page
            # timeline, where decodedBodySize IS the file size.
            failures.append(
                "the component core module was not loaded: shirabe's network log "
                "has no 200 response for the same-origin "
                + REAL_WASM_STEM
                + ".core.wasm"
            )

    wasm = observed.get("wasm")
    if not isinstance(wasm, list):
        failures.append("the page's resource timeline was never read")
    else:
        hits = [
            entry
            for entry in wasm
            if isinstance(entry, dict)
            and real_core_wasm_url(entry.get("name"), origin)
            and entry.get("responseStatus") in (None, 200)
            and (
                (
                    isinstance(entry.get("decodedBodySize"), int)
                    and expected is not None
                    and entry["decodedBodySize"] == expected
                )
                or (entry.get("decodedBodySize") is None and (entry.get("transferSize") or 0) > 0)
            )
        ]
        if not hits:
            failures.append(
                "the page's resource timeline shows no successful same-origin "
                + REAL_WASM_STEM
                + ".core.wasm (" + expected_label + ")"
            )
    return failures

def check_real_component(observed):
    """Everything the real-component lane requires of ONE observed page.

    Pure (no browser), so `--self-check` can prove every requirement still
    bites: dropping an assertion stops its probe from failing and the
    browser-free lane goes red — instead of the lane quietly accepting a page
    that never updated.
    """
    if not isinstance(observed, dict):
        return [f"real-component observations unreadable: {observed!r}"]
    state = observed.get("state")
    if not isinstance(state, dict):
        return ["the real-component page state was never read"]
    failures = []
    if state.get("ready") != "hydrated":
        failures.append(f"the real component is not ready (ready={state.get('ready')!r})")
    if state.get("error"):
        failures.append(f"the real component reported a boot error ({state['error']!r})")
    if not state.get("root"):
        failures.append("the first render never landed: #real-component is not in the DOM")
    elif state.get("title") != REAL_TITLE:
        failures.append(f"the first render is wrong: #real-title is {state.get('title')!r}")
    if not state.get("button"):
        failures.append("the first render carries no #real-increment button")
    if state.get("count") != "0":
        failures.append(
            f"the first render does not show the initial state (got {state.get('count')!r})"
        )
    round_trip = observed.get("round_trip")
    if round_trip is None:
        failures.append(
            "the update round-trip was never driven (click -> signal -> patch -> DOM)"
        )
    elif round_trip != "1":
        failures.append(
            "the update round-trip did not land: #real-count is "
            f"{round_trip!r} after the click, expected '1'"
        )
    if round_trip is not None:
        # Only meaningful once the update was driven: after a driven update a
        # missing read is a driver bug, never a quiet pass.
        in_place = observed.get("in_place")
        if in_place is None:
            failures.append("whether the update patched in place was never read")
        elif in_place is False:
            failures.append(
                "the update re-mounted the component instead of patching it "
                "(the marked root is gone)"
            )
    after = observed.get("after")
    if not isinstance(after, dict):
        failures.append("the page's state after the update was never read")
    else:
        if after.get("ready") != "hydrated":
            failures.append(
                "the page lost the ready attribute after the update "
                f"({after.get('ready')!r})"
            )
        if after.get("error"):
            failures.append(f"the update put the page in an error state ({after['error']!r})")
    failures.extend(real_core_module_failures(observed))
    console_errors = observed.get("console_errors")
    if not isinstance(console_errors, list):
        failures.append("the console surface was never read")
    elif console_errors:
        failures.append(
            "the page logged errors: " + "; ".join(str(e) for e in console_errors)
        )
    page_errors = observed.get("page_errors")
    if not isinstance(page_errors, list):
        failures.append("the uncaught-exception surface was never read")
    elif page_errors:
        failures.append(
            "the page raised uncaught errors: " + "; ".join(str(e) for e in page_errors)
        )
    return failures


def assert_real_component(base, dist):
    """Observe the live real-component page, drive the update, apply the checks.

    `dist` is needed for one number: the core module's byte count, which both
    provenance dimensions compare against. Reading it off the dist keeps the
    assertion drift-free (no pinned size in this file).
    """
    state = evaluate(base, REAL_PROBE_STATE)
    observed = {"state": state}
    observed.update({"round_trip": None, "in_place": None, "after": None})
    # The origin the provenance check compares against comes from the PAGE, not
    # from the URL this harness asked for: a redirect would make those differ.
    observed["page_origin"] = state.get("origin") if isinstance(state, dict) else None
    if isinstance(state, dict) and state.get("ready") == "hydrated" and not state.get("error"):
        observed.update(drive_real_update_round_trip(base))
    observed["network"] = real_component_network(base)
    observed["wasm"] = evaluate(base, REAL_READ_WASM)
    core_module = os.path.join(
        dist, "component-wrapper", REAL_WASM_STEM + ".core.wasm"
    )
    observed["core_wasm_bytes"] = (
        os.path.getsize(core_module) if os.path.isfile(core_module) else None
    )
    observed["console_errors"] = real_component_console_errors(base)
    observed["page_errors"] = real_component_page_errors(base)
    failures = check_real_component(observed)
    if not failures:
        print("real component: first render + update round-trip + clean console")
    return failures


GOOD_STATE = {
    "ready": "hydrated",
    "error": None,
    "entryRan": True,
    "appText": "component booted",
}
BAD_STATE = {
    "ready": None,
    "error": "no-entry",
    "entryRan": False,
    "appText": "Tairitsu boot error",
}



def real_fixture_failures():
    """The fixture has to exist and still be the thing the assertions describe.

    Offline on purpose: a deleted (or renamed-away) fixture must fail
    `--self-check`, not just make a browser run skip. The DOM ids and the boot
    entry are checked by NAME because the assertions look them up by name —
    renaming one in the guest would silently turn them into no-ops.
    """
    missing = real_fixture_missing()
    if missing:
        return ["the real-component fixture is missing: " + ", ".join(missing)]
    failures = []
    with open(os.path.join(REAL_FIXTURE_DIR, "src", "lib.rs"), encoding="utf-8") as handle:
        source = handle.read()
    # CODE lines only: a quoted id inside a comment says nothing about what the
    # guest renders, and a comment mentioning it would turn this into a false
    # green (the fixture's own doc comments are the obvious place for one).
    code = "\n".join(
        line
        for line in source.splitlines()
        if not line.lstrip().startswith("//")
    )
    for dom_id in REAL_DOM_IDS:
        if ('"' + dom_id + '"') not in code:
            failures.append(
                f"the fixture never renders #{dom_id}: the scenario's assertion is dead"
            )
    if "tairitsu_component_bootstrap" not in source:
        failures.append(
            "the fixture exports no tairitsu_component_bootstrap entry "
            "(tairitsu-web's lifecycle.start calls it)"
        )
    with open(os.path.join(REAL_FIXTURE_DIR, "Cargo.toml"), encoding="utf-8") as handle:
        manifest = handle.read()
    if "cdylib" not in manifest:
        failures.append("the fixture is not a cdylib, so it cannot build a wasm component")
    if "tairitsu-web" not in manifest:
        failures.append("the fixture does not depend on tairitsu-web")
    # A workspace member, so the packager's `cargo build --locked` resolves the
    # checkout's own path dependencies instead of a published crate.
    with open(os.path.join(REPO_ROOT, "Cargo.toml"), encoding="utf-8") as handle:
        workspace = handle.read()
    if "examples/e2e-real-component" not in workspace:
        failures.append("the real-component fixture is not a workspace member")
    return failures

# Every dimension `check_real_component` judges, and the probe that pins it.
# A deleted probe stops its mutation from failing and the browser-free lane goes
# quiet, so this list — not the probe table — is the authority: each label must
# appear in exactly one probe (same shape as REQUIRED_CONTROLS above).
REQUIRED_PROBES = (
    "a page that never became ready",
    "a page carrying a boot error",
    "a page whose first render never landed",
    "a page whose first render is wrong",
    "a page with no update button",
    "a page whose first render is not the initial state",
    "a page whose update round-trip never landed",
    "a page whose update was never driven",
    "a page whose update landed on the wrong value",
    "a page the update re-mounted instead of patching",
    "a page whose in-place result was never read",
    "a page that lost ready after the update",
    "a page in an error state after the update",
    "a page that logged errors",
    "a page whose console was never read",
    "a page whose network log was never read",
    "a page whose core module returned 404",
    "a page that loaded only the root wasm",
    "a page whose core module came from another origin",
    "a page that loaded a different component's core module",
    "an origin that only starts like the page's",
    "a page whose origin is opaque",
    "a page whose core module is only in a query string",
    "a page whose core-module name only starts the path",
    "a page whose resource timeline was never read",
    "a page whose resource entry reported a 404",
    "a page whose resource entry reported the wrong size",
    "a page that raised an uncaught error",
    "a page whose uncaught surface was never read",
    "a page whose observations were unreadable",
    "a page whose state was never read",
    "a page whose post-update state was never read",
)


def real_recipe_failures():
    """The lane's justfile recipe must exist and run this scenario.

    The justfile, the fixture README and this file all name
    `just browser-e2e-real`; losing the recipe would leave every one of them
    pointing at nothing, and nothing in the browser-free lane would notice.
    """
    path = os.path.join(REPO_ROOT, "justfile")
    try:
        with open(path, encoding="utf-8") as handle:
            lines = handle.read().splitlines()
    except OSError as error:
        return [f"the justfile is unreadable: {error}"]
    for index, line in enumerate(lines):
        if not line.startswith("browser-e2e-real:"):
            continue
        body = []
        for follow in lines[index + 1 :]:
            if follow and not follow[0].isspace():
                break
            body.append(follow)
        if "--scenario real-component" not in "\n".join(body):
            return [
                "the browser-e2e-real recipe does not run --scenario real-component"
            ]
        return []
    return ["the browser-e2e-real recipe is missing from the justfile"]

def real_component_self_check():
    """Prove every requirement of the real-component lane can still fail.

    Each probe differs from the healthy observation in EXACTLY ONE dimension
    and must produce exactly one failure naming that dimension — a probe that
    already trips a different assertion would make the others look alive while
    they are dead.
    """
    failures = []
    if check_real_component(REAL_HEALTHY_OBSERVED):
        failures.append("the real-component control rejects a healthy page")

    def observed_with(changes):
        observed = dict(REAL_HEALTHY_OBSERVED)
        for mapping in ("state", "after"):
            observed[mapping] = dict(REAL_HEALTHY_OBSERVED[mapping])
        for sequence in ("wasm", "console_errors", "page_errors"):
            observed[sequence] = list(REAL_HEALTHY_OBSERVED[sequence])
        for key, value in changes.items():
            if isinstance(value, dict):
                observed[key].update(value)
            else:
                observed[key] = value
        return observed

    # The two provenance dimensions. `CORE`/`ROOT` are the same-origin core
    # module and the dist's root wasm; every probe leaves the other dimension
    # healthy, so each one is single-dimension.
    CORE = ("http://127.0.0.1:1/component-wrapper/"
        + REAL_WASM_STEM
        + ".core.wasm"
    )
    ROOT = "http://127.0.0.1:1/" + REAL_WASM_STEM + ".wasm"

    probes = (
        ("a page that never became ready", {"state": {"ready": None}}, "not ready"),
        (
            "a page carrying a boot error",
            {"state": {"error": "entry-failed"}},
            "boot error",
        ),
        (
            "a page whose first render never landed",
            {"state": {"root": False}},
            "first render never landed",
        ),
        (
            "a page whose first render is wrong",
            {"state": {"title": "not the component's title"}},
            "first render is wrong",
        ),
        (
            "a page with no update button",
            {"state": {"button": False}},
            "no #real-increment button",
        ),
        (
            "a page whose first render is not the initial state",
            {"state": {"count": None}},
            "initial state",
        ),
        (
            "a page whose update round-trip never landed",
            {"round_trip": "0"},
            "did not land",
        ),
        (
            "a page whose update was never driven",
            {"round_trip": None},
            "never driven",
        ),
        (
            "a page whose update landed on the wrong value",
            {"round_trip": "2"},
            "did not land",
        ),
        (
            "a page the update re-mounted instead of patching",
            {"in_place": False},
            "re-mounted",
        ),
        (
            "a page whose in-place result was never read",
            {"in_place": None},
            "never read",
        ),
        (
            "a page that lost ready after the update",
            {"after": {"ready": None}},
            "lost the ready attribute",
        ),
        (
            "a page in an error state after the update",
            {"after": {"error": "patch-failed"}},
            "error state",
        ),
        (
            "a page that logged errors",
            {"console_errors": ["Uncaught TypeError: x is undefined"]},
            "logged errors",
        ),
        (
            "a page whose console was never read",
            {"console_errors": None},
            "never read",
        ),
        (
            "a page whose network log was never read",
            {"network": None},
            "core-module load could not be judged",
        ),
        (
            "a page whose core module returned 404",
            {"network": [{"url": CORE, "status": 404, "size": 520.0}]},
            "core module was not loaded",
        ),
        (
            "a page that loaded only the root wasm",
            {"network": [{"url": ROOT, "status": 200, "size": 408466.0}]},
            "core module was not loaded",
        ),
        (
            "a page whose core module came from another origin",
            {
                "network": [
                    {"url": "http://evil.example/x/" + REAL_WASM_STEM + ".core.wasm",
                     "status": 200, "size": 408466.0}
                ]
            },
            "core module was not loaded",
        ),
        (
            "a page that loaded a different component's core module",
            {
                "network": [
                    {"url": "http://127.0.0.1:1/x/other_component.core.wasm",
                     "status": 200, "size": 408466.0}
                ]
            },
            "core module was not loaded",
        ),
        (
            "an origin that only starts like the page's",
            {
                "network": [
                    {"url": "http://127.0.0.1:1@evil.example/component-wrapper/"
                     + REAL_WASM_STEM + ".core.wasm",
                     "status": 200, "size": 408466.0}
                ]
            },
            "core module was not loaded",
        ),
        (
            "a page whose origin is opaque",
            {"page_origin": "null"},
            "missing or opaque",
        ),
        (
            "a page whose core module is only in a query string",
            {
                "network": [
                    {"url": "http://127.0.0.1:1/x.wasm?" + REAL_WASM_STEM + ".core.wasm",
                     "status": 200, "size": 408466.0}
                ]
            },
            "core module was not loaded",
        ),
        (
            "a page whose core-module name only starts the path",
            {
                "network": [
                    {"url": CORE + ".map", "status": 200, "size": 408466.0}
                ]
            },
            "core module was not loaded",
        ),
        (
            "a page whose resource timeline was never read",
            {"wasm": None},
            "resource timeline was never read",
        ),
        (
            "a page whose resource entry reported a 404",
            {"wasm": [{"name": CORE, "responseStatus": 404, "decodedBodySize": 520}]},
            "resource timeline shows no successful",
        ),
        (
            "a page whose resource entry reported the wrong size",
            {"wasm": [{"name": CORE, "responseStatus": 200, "decodedBodySize": 999}]},
            "resource timeline shows no successful",
        ),

        (
            "a page that raised an uncaught error",
            {"page_errors": ["uncaught Error: boom"]},
            "raised uncaught errors",
        ),
        (
            "a page whose uncaught surface was never read",
            {"page_errors": None},
            "uncaught-exception surface was never read",
        ),
    )
    # Observations that are not even a dict: the three defensive branches above
    # judge them, and they get their own probes for the same reason.
    observed_probes = (
        ("a page whose observations were unreadable", "not an observation dict", "unreadable"),
        ("a page whose state was never read", {"state": None}, "state was never read"),
        (
            "a page whose post-update state was never read",
            {"after": None},
            "after the update was never read",
        ),
    )

    def judge(label, probe_failures, needle):
        if not probe_failures:
            failures.append(f"the real-component control would pass {label}")
            return
        off_target = [line for line in probe_failures if needle not in line]
        if off_target or len(probe_failures) != 1:
            failures.append(
                f"the real-component probe for {label} is not single-dimension "
                f"(failures: {probe_failures})"
            )

    for label, changes, needle in probes:
        judge(label, check_real_component(observed_with(changes)), needle)
    for label, observed, needle in observed_probes:
        if isinstance(observed, dict):
            observed = observed_with(observed)
        judge(label, check_real_component(observed), needle)

    # The probes themselves are pinned: a deleted one cannot silently thin the
    # lane, because the dimension it covered stops being judged and this reds.
    declared = [label for label, _changes, _needle in probes] + [
        label for label, _observed, _needle in observed_probes
    ]
    for label in REQUIRED_PROBES:
        seen = declared.count(label)
        if seen == 0:
            failures.append(f"the real-component probe {label!r} is missing")
        elif seen > 1:
            failures.append(
                f"the real-component probe {label!r} is declared {seen} times"
            )
    return failures


def self_check():
    """Offline: the negative controls must be able to fail, and must be present.

    This is the browser-free half of G2-W3 ①/③: if a control is deleted, or if
    the assertions stop catching a wrongly-ready page, this goes red — without
    needing shirabe or a Chromium binary (so it belongs in `just ci`).
    """
    failures = []

    expected_controls = {"bad-bytes", "missing-entry", "missing-import"}
    present = expected_controls & set(FAILING)
    missing = expected_controls - present
    if missing:
        failures.append(f"negative controls missing: {sorted(missing)}")
    for scenario in sorted(present):
        if scenario not in WRAPPERS:
            failures.append(f"control {scenario} has no component under test")
        # A control that cannot fail is not a control: the same scenario with a
        # page that wrongly reports ready MUST produce failures.
        if not check_boot_state(GOOD_STATE, scenario):
            failures.append(f"control {scenario} would pass a page that is wrongly ready")
        # Each probe differs from the honest state in EXACTLY ONE dimension:
        # a probe that already fails a different assertion would make the other
        # assertions look alive while they are dead.
        card = EXPECTED_CARD[scenario]
        honest = dict(BAD_STATE, appText="Tairitsu boot error\n" + card)
        probes = [
            (dict(honest, ready="hydrated"), "reported ready", "would pass a page that is wrongly ready"),
            (dict(honest, error=None), "no data-tairitsu-error", "would pass a page with no error attribute"),
            (
                dict(honest, appText="Tairitsu boot error: something else failed"),
                "does not name the failure",
                f"would pass a card that does not name {card!r}",
            ),
            (dict(honest, entryRan=True), "ran an entry", "would pass a page whose entry ran"),
        ]
        for state, needle, message in probes:
            probe_failures = check_boot_state(state, scenario)
            if not probe_failures:
                failures.append(f"control {scenario} {message}")
                continue
            off_target = [f for f in probe_failures if needle not in f]
            if off_target or len(probe_failures) != 1:
                failures.append(
                    f"control {scenario} probe for {needle!r} is not single-dimension "
                    f"(off-target failures: {off_target})"
                )
        # ... and the honest failure state (card naming THIS failure) must pass.
        if check_boot_state(honest, scenario):
            failures.append(f"control {scenario} rejects a correct error page")

    # W5: the CSP scenario is the D5 proof (a page that needed a blob URL or an
    # inline module cannot boot under `script-src 'self'`), so its absence must
    # fail the offline gate.
    if "csp" not in SCENARIOS:
        failures.append("the CSP scenario is missing")
    # Listed once, here. An earlier version iterated the same tuple it was
    # verifying, so deleting a scenario from SCENARIOS also deleted it from the
    # check.
    REQUIRED_CONTROLS = (
        "capability-exact",
        "capability-undeclared",
        "capability-overreach",
        "capability-wasi",
        "worker-boot",
        "worker-terminate",
        "worker-refused",
        "worker-kill",
        # W8: the host-owned mount root and its refusals have no other
        # browser-level control.
        "custom-root",
        "mount-conflict-shell",
        "mount-conflict-page",
        "mount-missing",
        "mount-inner-app",
    )
    for capability_scenario in REQUIRED_CONTROLS:
        if capability_scenario not in SCENARIOS:
            failures.append(f"the {capability_scenario} control is missing")
    if len(SCENARIOS) != len(set(SCENARIOS)):
        duplicates = sorted({name for name in SCENARIOS if SCENARIOS.count(name) > 1})
        failures.append(f"SCENARIOS has duplicates: {duplicates}")
    if "glue-imports" not in SCENARIOS:
        failures.append("the glue-imports scenario is missing (static resolution is unproven)")
    if "csp" not in WRAPPERS:
        failures.append("the CSP scenario has no component under test")

    # The real-component lane (T5): the one scenario with no JavaScript stub
    # anywhere in the chain. Two things have to hold without a browser — the
    # FIXTURE exists and is still the thing the assertions describe, and each
    # requirement below can still fail.
    if "real-component" not in SCENARIOS:
        failures.append("the real-component scenario is missing")
    else:
        fixture_failures = real_fixture_failures()
        failures.extend(fixture_failures)
        # Only judge the assertions once there IS a fixture: a deleted fixture
        # would otherwise report every probe as a phantom failure.
        if not fixture_failures:
            failures.extend(real_component_self_check())
        failures.extend(real_recipe_failures())

    # W4: the dual-instance isolation control must exist and its checks must be
    # able to fail (a control that cannot fail is not a control).
    if "two-instances" not in SCENARIOS:
        failures.append("the dual-instance isolation scenario is missing")
    else:
        healthy = {
            "aOwner": "A",
            "bOwner": "B",
            "crossRead": None,
            "afterDisposeA": None,
            "aDisposed": True,
            "bDisposed": False,
            "stillInB": "B",
        }
        if check_isolation(healthy):
            failures.append("the isolation control rejects a correctly isolated page")
        bleeding = [
            (dict(healthy, crossRead="B"), "would pass a page whose handles cross instances"),
            (
                dict(healthy, afterDisposeA="still resolvable"),
                "would pass a page that still resolves a disposed instance's handle",
            ),
            (dict(healthy, bDisposed=True), "would pass a page that disposed both instances"),
            (dict(healthy, stillInB=None), "would pass a page where disposing A broke B"),
            (dict(healthy, aOwner="B"), "would pass a page where A resolved B's object"),
        ]
        for state, message in bleeding:
            if not check_isolation(state):
                failures.append(f"the isolation control {message}")

    # The good-component assertions must bite in both directions too.
    if check_boot_state(GOOD_STATE, "component"):
        failures.append("the good scenario rejects a healthy page")
    if not check_boot_state(dict(GOOD_STATE, ready=None), "component"):
        failures.append("the good scenario accepts a page that never became ready")
    if not check_boot_state(dict(GOOD_STATE, entryRan=False), "component"):
        failures.append("the good scenario accepts a page whose entry never ran")
    if not check_boot_state(dict(GOOD_STATE, error="entry-failed"), "component"):
        failures.append("the good scenario accepts a page carrying an error")

    if failures:
        for line in failures:
            print(f"FAIL: {line}", file=sys.stderr)
        return 1
    print(
        "OK: browser-e2e self-check passed "
        f"({len(expected_controls & set(FAILING))} negative controls bite, "
        "good-component assertions bite both ways)"
    )
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--shirabe-bin",
        default=os.environ.get("SHIRABE_BIN", "shirabe"),
        help="shirabe binary (default: $SHIRABE_BIN or PATH lookup)",
    )
    ap.add_argument(
        "--port",
        type=int,
        default=0,
        help="shirabe debug port (default 0 = pick a free one; a fixed port can "
        "collide with a stale or another agent's instance, and then this script "
        "talks to that browser instead of its own)",
    )
    ap.add_argument(
        "--scenario",
        choices=SCENARIOS,
        default="component",
        help="component (real lifecycle, default) or one of the negative controls",
    )
    ap.add_argument(
        "--dist",
        default=None,
        help="serve an already-built dist (e.g. from `tairitsu build`) instead of "
        "the synthetic one; the boot contract is asserted the same way",
    )
    ap.add_argument(
        "--url",
        default=None,
        help="page to load; only meaningful with --scenario fixture",
    )
    ap.add_argument(
        "--expect",
        action="append",
        default=[],
        metavar="SELECTOR",
        help="fixture mode: CSS selector that must match (repeatable)",
    )
    ap.add_argument("--expect-text", default=None, help="fixture mode: text that must appear")
    ap.add_argument("--screenshot", default=None, help="save a PNG screenshot here")
    ap.add_argument(
        "--settle-seconds",
        type=float,
        default=2.0,
        help="wait this long after the first ready/error signal before asserting "
        "(the error attribute lands before the deferred boot IIFE settles)",
    )
    ap.add_argument(
        "--force-worker-kill",
        action="store_true",
        help="run the dead-loop kill control even on a single-process browser "
        "(it will hang: the worker shares the browser process)",
    )
    ap.add_argument(
        "--self-check",
        action="store_true",
        help="offline: prove the negative controls can fail (no browser needed)",
    )
    args = ap.parse_args()

    if args.self_check:
        return self_check()

    if args.scenario == "worker-kill" and not args.force_worker_kill:
        # Checked before anything is loaded: on this lane's browser (shirabe
        # starts Chrome with `--single-process`) a spinning Worker blocks the
        # browser process, so navigation itself never returns — the control
        # cannot even reach its own assertions. A multi-process browser runs it.
        print(
            "SKIP worker-kill: this lane's browser runs --single-process (shirabe), "
            "where a spinning Worker blocks the browser process — the exact property "
            "this control asserts. Re-run it against a multi-process browser with "
            "--force-worker-kill (SHIRABE_BIN may point at any shim that speaks the "
            "same debug HTTP contract); it passes there — see the PR's 复跑 paragraph.",
            file=sys.stderr,
        )
        return 0

    port = args.port or _free_port()
    base = f"http://127.0.0.1:{port}"
    # shirabe enforces a MACHINE-WIDE tab cap (SHIRABE_MAX_TABS, default 3) and
    # reuses one browser, so a run collides with any other agent/reviewer using
    # it ("tab cap reached (3/3)"). Raise the cap for this harness instead of
    # closing somebody else's tabs; the instance is torn down below.
    env = dict(os.environ)
    env.setdefault("SHIRABE_MAX_TABS", "8")
    # `shirabe` is a node shim over a native binary: terminating the shim
    # leaves the native process (and its tab slot) behind, so the harness owns
    # a process GROUP and kills the group.
    proc = subprocess.Popen(
        [args.shirabe_bin, "debug", "--port", str(port)],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        env=env,
        start_new_session=True,
    )
    failures = []
    tmp_root = None
    server = None
    try:
        wait_healthy(base, 60)

        if args.scenario == "fixture":
            url = args.url or "about:blank"
            call(base, "/navigate", {"url": url})
            if url == "about:blank":
                call(
                    base,
                    "/evaluate",
                    {
                        "expression": "document.body.innerHTML = %s; 'fixture'"
                        % json.dumps(DEFAULT_FIXTURE)
                    },
                )
            selectors = args.expect or (["#app"] if url == "about:blank" else [])
            for selector in selectors:
                ok = evaluate(base, f"document.querySelector({json.dumps(selector)}) !== null")
                if ok is not True:
                    failures.append(f"selector not found: {selector}")
            if args.expect_text:
                ok = evaluate(
                    base, f"document.body.innerText.includes({json.dumps(args.expect_text)})"
                )
                if ok is not True:
                    failures.append(f"text not found: {args.expect_text!r}")
        else:
            if args.dist:
                dist = args.dist
                if not os.path.isfile(os.path.join(dist, "index.html")):
                    raise RuntimeError(f"--dist {dist} has no index.html")
            elif args.scenario == "real-component":
                # The one lane without a synthesized dist: the packager builds
                # the guest, so `dist` is its own output directory.
                dist = build_real_dist()
            else:
                tmp_root = tempfile.mkdtemp(prefix="tairitsu-w3-e2e-")
                dist = os.path.join(tmp_root, "dist")
                build_dist(args.scenario, dist)
            if args.scenario == "csp":
                # Prove the policy bites: an inline script and a blob module must
                # both be refused, or the scenario proves nothing about D5.
                page_path = os.path.join(dist, "index.html")
                with open(page_path, encoding="utf-8") as fh:
                    page = fh.read()
                page = page.replace(
                    "</body>",
                    '<script>window.__inline_ran = true;</script>'
                    "<script type=\"module\">window.__blob_ran = true;</script></body>",
                )
                with open(page_path, "w", encoding="utf-8") as fh:
                    fh.write(page)
            server, _thread, url = serve(dist, csp=CSP_POLICY if args.scenario == "csp" else None)
            call(base, "/navigate", {"url": url + "/index.html"})
            # The page boots asynchronously (styles + lifecycle); poll briefly.
            # A real component also fetches its wrapper, core module, glue
            # modules and WASI shim, so its boot budget is larger.
            deadline = time.time() + (60 if args.scenario == "real-component" else 20)
            while time.time() < deadline:
                seen = evaluate(
                    base,
                    "!!(document.documentElement.dataset.tairitsuReady"
                    " || document.documentElement.dataset.tairitsuError)",
                )
                if seen is True:
                    break
                time.sleep(0.1)
            # The error attribute is written before the deferred boot IIFE
            # settles, so the FIRST signal is early: re-read after a settle
            # window, otherwise a page that wrongly becomes ready later passes.
            time.sleep(args.settle_seconds)
            if args.scenario == "real-component":
                # Not `assert_boot_contract`: a real build is not instrumented
                # (no `__w3_entry_ran`), so this lane observes the guest's own
                # DOM, its update round-trip and the console instead.
                failures.extend(assert_real_component(base, dist))
            else:
                failures.extend(
                    assert_boot_contract(base, args.scenario, real_dist=bool(args.dist))
                )
            if args.scenario == "match-media" and not failures:
                # The defect this scenario exists for: `window.match-media` had
                # no host implementation, so a guest reading
                # `(prefers-reduced-motion: reduce)` got nothing at all and
                # reduced-motion users silently kept the full animation set.
                # Two things must hold on a REAL browser:
                #   1. the read returns a real boolean (not undefined/throw);
                #   2. it TRACKS the preference when CDP flips
                #      Emulation.setEmulatedMedia: the three asserted deltas are
                #      reduce -> true, no-preference -> false, reduce -> true.
                #      The FIRST sample is the host's own default and is recorded
                #      but not asserted, because it is not ours to fix.
                read = (
                    "(() => {"
                    " try { return JSON.stringify(globalThis.__match_media.read()); }"
                    " catch (e) { return JSON.stringify({ error: String(e) }); }"
                    " })()"
                )

                def read_list():
                    raw = evaluate(base, read)
                    if not isinstance(raw, str):
                        return {"error": f"unreadable probe result: {raw!r}"}
                    return json.loads(raw)

                first = read_list()
                if first.get("error"):
                    failures.append(
                        "the match-media read threw in the page (the guest has no "
                        f"host implementation for it): {first['error']}"
                    )
                elif not isinstance(first.get("matches"), bool):
                    failures.append(
                        "matches is not a boolean (got "
                        f"{first.get('matches')!r}) — the op does not reach the browser"
                    )
                elif first.get("media") != "(prefers-reduced-motion: reduce)":
                    failures.append(f"the list does not echo its query: {first.get('media')!r}")
                else:
                    port_number = _devtools_port(proc.pid)
                    if port_number is None:
                        failures.append(
                            "could not locate the browser devtools port; the media flip "
                            "cannot be simulated (matches was only proven to be a boolean)"
                        )
                    else:
                        try:
                            cdp = CdpMedia(port_number, url + "/index.html")
                        except Exception as error:  # optional websocket client, etc.
                            failures.append(
                                f"CDP media emulation unavailable ({error}); the flip is unproven"
                            )
                            cdp = None
                        if cdp is not None:
                            try:
                                observed = [first["matches"]]
                                # The browser's default is whatever the host
                                # reports; the DELTAS are what must hold.
                                for value in ("reduce", "no-preference", "reduce"):
                                    cdp.set_feature(value)
                                    time.sleep(0.35)
                                    observed.append(read_list().get("matches"))
                            finally:
                                cdp.close()
                            if observed[1] is not True:
                                failures.append(
                                    f"matches did not become true under emulated reduce: {observed!r}"
                                )
                            elif observed[2] is not False:
                                failures.append(
                                    f"matches did not become false again: {observed!r}"
                                )
                            elif observed[3] is not True:
                                failures.append(
                                    f"matches did not follow the second flip: {observed!r}"
                                )
                            else:
                                print("match-media tracked the emulated preference:", observed)
            if args.scenario == "glue-imports" and not failures:
                probe = evaluate(
                    base,
                    """(() => ({
                        probe: globalThis.__w3_glue_probe || null,
                    }))()""",
                )
                state = (probe or {}).get("probe") if isinstance(probe, dict) else None
                if state is None:
                    failures.append("the wrapper's glue imports did not run")
                elif state.get("element") != "bigint" or state.get("style") != "function":
                    failures.append(f"the glue modules did not provide their exports: {state!r}")
                else:
                    print("glue imports resolved statically:", state)
            # Only the scenarios that must reach ready can prove the entry ran;
            # `worker-refused` is an expected failure.
            if args.scenario in ("worker-boot", "worker-terminate") and not failures:
                # Prove the lane: the Worker is live and the page's own realm
                # never ran the entry. Without this the scenario passes on the
                # main-thread lane too (it did once).
                state = evaluate(
                    base,
                    "(() => ({ workerActive: !!(globalThis.__TAIRITSU_WORKER__ && "
                    "globalThis.__TAIRITSU_WORKER__.active()), "
                    "pageRanEntry: globalThis.__w3_entry_ran === true }))()",
                )
                if not isinstance(state, dict):
                    failures.append("worker state unreadable: " + repr(state))
                elif state.get("workerActive") is not True:
                    failures.append("the component did not boot in a Worker")
                elif state.get("pageRanEntry") is True:
                    failures.append("the entry ran on the page: this is the main-thread lane")

            if args.scenario.startswith("mount-") and args.scenario != "mount-inner-app" and not failures:
                state = evaluate(
                    base,
                    "(() => ({"
                    " err: document.documentElement.dataset.tairitsuError || null,"
                    " ready: document.documentElement.dataset.tairitsuReady || null,"
                    " hostChild: !!document.getElementById('host-child'),"
                    " pageApp: (document.getElementById('app') || {}).textContent || '',"
                    " booted: !!document.getElementById('guest-content')"
                    "}))()",
                )
                expected_kind = (
                    "mount-root-missing" if args.scenario == "mount-missing" else "mount-root-conflict"
                )
                if not isinstance(state, dict):
                    failures.append("mount refusal state unreadable: " + repr(state))
                else:
                    if state.get("err") != expected_kind:
                        failures.append(
                            "the refusal kind was not preserved (got "
                            + repr(state.get("err")) + ", expected " + expected_kind + ")"
                        )
                    if state.get("booted"):
                        failures.append("the component booted despite a refused mount root")
                    if not state.get("hostChild"):
                        failures.append("the host's node was lost")
                    if state.get("pageApp") != "Loading…":
                        failures.append(
                            "the page-level #app was modified: " + repr(state.get("pageApp"))
                        )
                    if state.get("ready") is not None:
                        failures.append("a refused boot still reported ready")
            if args.scenario == "mount-inner-app" and not failures:
                state = evaluate(
                    base,
                    "(() => ({"
                    " hostSsr: !!document.getElementById('host-ssr'),"
                    " hostSsrText: (document.getElementById('host-ssr') || {}).textContent || '',"
                    " shells: document.querySelectorAll('#app').length,"
                    " guest: !!document.getElementById('guest-content'),"
                    " inPanel: !!document.getElementById('panel') &&"
                    "   document.getElementById('panel').contains(document.getElementById('guest-content'))"
                    "}))()",
                )
                if not isinstance(state, dict):
                    failures.append("inner-app state unreadable: " + repr(state))
                else:
                    if not state.get("hostSsr") or state.get("hostSsrText") != "host ssr":
                        failures.append("the host's server-rendered content was cleared")
                    if state.get("shells") != 1:
                        failures.append("expected exactly one #app shell, got " + repr(state.get("shells")))
                    if not state.get("guest") or not state.get("inPanel"):
                        failures.append("the guest did not render inside the container")
            if args.scenario == "custom-root":
                state = evaluate(
                    base,
                    "(() => ({"
                    " rootExists: !!document.getElementById('host-panel'),"
                    " hostNodeKept: !!document.getElementById('host-child'),"
                    " guestInsideRoot: !!(document.getElementById('host-panel') || {}).querySelector"
                    "   && !!document.getElementById('host-panel').querySelector('#guest-content'),"
                    " outsideUntouched: (document.getElementById('outside') || {}).textContent === 'untouched',"
                    " shellInsideRoot: !!document.getElementById('host-panel') &&"
                    "   (document.getElementById('host-panel').contains(document.getElementById('app'))),"
                    " hostIdKept: (document.getElementById('host-panel') || {}).id === 'host-panel',"
                    " mountHost: !!(globalThis.__TAIRITSU_MOUNT_ROOT__ || {}).host"
                    "}))()",
                )
                if not isinstance(state, dict):
                    failures.append("custom-root state unreadable: " + repr(state))
                else:
                    if not state.get("rootExists"):
                        failures.append("the host root was removed")
                    if not state.get("hostNodeKept"):
                        failures.append("the guest cleared the host node inside its root")
                    if not state.get("guestInsideRoot"):
                        failures.append("the guest content is not inside the host root")
                    if not state.get("outsideUntouched"):
                        failures.append("the boot touched content outside the mount root")
                    if not state.get("hostIdKept"):
                        failures.append("the boot changed the host root's own id")
                    if not state.get("shellInsideRoot"):
                        failures.append("the guest shell is not inside the host root")
                    if not state.get("mountHost"):
                        failures.append("the boot did not record the host root as host-owned")
            if args.scenario == "worker-terminate":
                # The kill path without a spinning worker: boot normally, then
                # terminate and check both halves of the reclaim — the Worker is
                # gone AND the page's W4 instance was disposed.
                active_before = evaluate(
                    base,
                    "!!(globalThis.__TAIRITSU_WORKER__ && globalThis.__TAIRITSU_WORKER__.active())",
                )
                instances_before = evaluate(
                    base,
                    "globalThis.__TAIRITSU_INSTANCES__ ? globalThis.__TAIRITSU_INSTANCES__.list().length : -1",
                )
                killed = evaluate(
                    base,
                    "globalThis.__TAIRITSU_WORKER__ ? globalThis.__TAIRITSU_WORKER__.terminate() : 'missing'",
                )
                active_after = evaluate(
                    base,
                    "!!(globalThis.__TAIRITSU_WORKER__ && globalThis.__TAIRITSU_WORKER__.active())",
                )
                instances_after = evaluate(
                    base,
                    "globalThis.__TAIRITSU_INSTANCES__ ? globalThis.__TAIRITSU_INSTANCES__.list().length : -1",
                )
                if active_before is not True:
                    failures.append("the worker was not running before terminate")
                if killed is not True:
                    failures.append(f"terminate() did not report a kill ({killed!r})")
                if active_after is not False:
                    failures.append("the worker was still active after terminate")
                if not (instances_before >= 1 and instances_after == 0):
                    failures.append(
                        "terminate() did not dispose the page's W4 instance "
                        f"({instances_before} -> {instances_after})"
                    )
                if not failures:
                    print(
                        "worker terminated; W4 instance disposed "
                        f"({instances_before} -> {instances_after})"
                    )
            if args.scenario == "worker-kill":
                # The page is stuck by design; drive terminate + re-boot from
                # here (an async in-page probe would never resolve).
                started = time.time()
                while time.time() - started < 10:
                    if evaluate(base, "!!(globalThis.__TAIRITSU_WORKER__ && globalThis.__TAIRITSU_WORKER__.active())") is True:
                        break
                    time.sleep(0.2)
                active_before = evaluate(
                    base, "!!(globalThis.__TAIRITSU_WORKER__ && globalThis.__TAIRITSU_WORKER__.active())"
                )
                killed = evaluate(base, "globalThis.__TAIRITSU_WORKER__ ? globalThis.__TAIRITSU_WORKER__.terminate() : 'missing'")
                active_after = evaluate(
                    base, "!!(globalThis.__TAIRITSU_WORKER__ && globalThis.__TAIRITSU_WORKER__.active())"
                )
                if active_before is not True:
                    failures.append("the dead-loop worker was not running before terminate")
                # `ready` may only follow a returned entry: this page's entry
                # never returns, so announcing ready before the kill would be a
                # host claiming success it never observed.
                premature = evaluate(
                    base, "document.documentElement.dataset.tairitsuReady || null"
                )
                if premature is not None:
                    failures.append(
                        "the page reported ready although the entry never returned "
                        "(" + repr(premature) + ")"
                    )
                if killed is not True:
                    failures.append(f"terminate() did not report a kill ({killed!r})")
                if active_after is not False:
                    failures.append("the worker was still active after terminate")
                # A fresh component must boot in the same, still-alive browser:
                # load the healthy sibling page and require it to reach ready.
                call(base, "/navigate", {"url": url + "/healthy/index.html"})
                started = time.time()
                while time.time() - started < 15:
                    fresh = evaluate(base, "document.documentElement.dataset.tairitsuReady || null")
                    if fresh == "hydrated":
                        break
                    time.sleep(0.3)
                if fresh != "hydrated":
                    failures.append("a fresh component could not boot after the kill (" + repr(fresh) + ")")
                if not failures:
                    print("worker killed; main thread alive; a fresh component booted ready")
            if args.scenario == "csp" and not failures:
                enforcement = evaluate(
                    base,
                    """(() => ({
                        inlineRan: globalThis.__inline_ran === true,
                    }))()""",
                )
                if not isinstance(enforcement, dict) or enforcement.get("inlineRan"):
                    failures.append(
                        "the CSP policy is not enforced (an inline script ran)"
                        if isinstance(enforcement, dict)
                        else f"CSP enforcement probe failed: {enforcement!r}"
                    )
                else:
                    print("CSP enforced: inline scripts blocked, component still boots")
            if args.scenario == "two-instances" and not failures:
                failures.extend(check_isolation(evaluate(base, ISOLATION_PROBE)))

        if args.screenshot:
            data = call(base, "/screenshot", {})
            raw = data.get("data") if isinstance(data, dict) else None
            if not isinstance(raw, str):
                failures.append("screenshot response carried no base64 data")
            else:
                with open(args.screenshot, "wb") as fh:
                    fh.write(base64.b64decode(raw))
                print(f"screenshot -> {args.screenshot}")
    finally:
        try:
            # Leave no tab behind on an instance that outlives this run.
            call(base, "/browser/close", {})
        except Exception:  # noqa: BLE001 - best effort teardown
            pass
        if server is not None:
            server.shutdown()
            server.server_close()
        if tmp_root is not None:
            shutil.rmtree(tmp_root, ignore_errors=True)
        try:
            os.killpg(os.getpgid(proc.pid), signal.SIGTERM)
        except (ProcessLookupError, PermissionError):
            pass
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            try:
                os.killpg(os.getpgid(proc.pid), signal.SIGKILL)
            except (ProcessLookupError, PermissionError):
                proc.kill()

    if failures:
        print("FAIL:", "; ".join(failures), file=sys.stderr)
        return 1
    if args.scenario == "worker-kill-skipped":
        print("SKIPPED: worker-kill needs a multi-process browser (see stderr)")
        return 0
    print(f"OK: boot e2e passed (scenario={args.scenario})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
