/**
 * `island-markdown`: the first third-party JS island, host-side half.
 *
 * Three things are being pinned here, and each one is a place this wiring can
 * fail silently:
 *
 *   1. ARITY. jco calls a WIT import with exactly the declared parameter count,
 *      so an adapter with a second parameter would bind the guest's argument to
 *      the wrong name and leave the extra one undefined (#224's incident, one
 *      interface later). `check_wit_arity.py` measures `Function.length`; this
 *      file pins the same number from inside the process AND pins it against the
 *      declaration, so a WIT/adapter disagreement cannot be fixed by moving only
 *      one side.
 *   2. THE PLACEHOLDER CONTRACT. In this cut the island module itself is a
 *      separate package. The adapter must answer `err` when it is absent, and
 *      must add NOTHING to the island's output when it is present — the whole
 *      point of the island is one implementation, so an adapter that post-
 *      processed the HTML would be the second one.
 *   3. FAIL-CLOSED CAPABILITY. A guest that DECLARES the island gets a named
 *      refusal from the boot before instantiate when the host does not provide
 *      it; it must never be a blank card. That refusal lives in
 *      `packages/packager/src/wasm/boot.template.js::buildImports`, so this file
 *      extracts that real function and drives it.
 *
 * Run with: npm run test
 *       or: node --experimental-strip-types --test test/island-markdown.test.ts
 */

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { register } from "node:module";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

// The runtime sources use bundler-style extensionless imports; teach the ESM
// resolver the same trick so the tests import the real modules.
register("./ts-resolve-hook.ts", import.meta.url);

const HERE = dirname(fileURLToPath(import.meta.url));
const PKG = join(HERE, "..");
const REPO = join(PKG, "..", "..");
const WIT_DIR = join(REPO, "packages", "browser-worlds", "wit", "composed");
const WIT_MIRROR_DIR = join(REPO, "packages", "web", "wit", "composed");
const BOOT = join(REPO, "packages", "packager", "src", "wasm", "boot.template.js");
const ISLAND = "@tairitsu-island/markdown";
const SPECIFIER = "@tairitsu-glue/island-markdown";

/**
 * The registry must be installable BEFORE the runtime modules are imported:
 * `islandMarkdown.ts` reads `globalThis.__TAIRITSU_ISLAND_MODULES__` at CALL time
 * (that is what makes an island installable after the glance and injectable by a
 * test), so an empty map here is the "host with no island" state.
 */
function installIsland(module) {
  const registry = new Map();
  if (module !== undefined) registry.set(ISLAND, module);
  globalThis.__TAIRITSU_ISLAND_MODULES__ = registry;
  return registry;
}

installIsland(undefined);

const { INTERFACES } = await import("../src/runtime/registry.ts");
const { islandMarkdown_exports } = await import("../src/runtime/islandMarkdown.ts");

/** The render export, typed as the loose callable the tests drive. */
const render = islandMarkdown_exports.render;

/** Function names declared by an interface in a composed WIT copy. */
function declaredFunctions(witFile, interfaceName, dir = WIT_DIR) {
  const text = readFileSync(join(dir, witFile), "utf8");
  const start = text.indexOf(`interface ${interfaceName} {`);
  assert.notEqual(start, -1, `${interfaceName} not found in ${witFile}`);
  const body = text.slice(start, text.indexOf("\n}", start));
  return [...body.matchAll(/^\s+([a-z][a-z0-9-]*): func\(/gm)].map((m) => m[1]);
}

/** The declared parameter count of one func, from the WIT text. */
function declaredArity(witFile, interfaceName, funcName) {
  const text = readFileSync(join(WIT_DIR, witFile), "utf8");
  const start = text.indexOf(`interface ${interfaceName} {`);
  assert.notEqual(start, -1, `${interfaceName} not found in ${witFile}`);
  const body = text.slice(start, text.indexOf("\n}", start));
  const match = body.match(new RegExp(`^\\s+${funcName}:\\s*func\\(([^)]*)\\)`, "m"));
  assert.ok(match, `${interfaceName}.${funcName} is not declared`);
  const params = match[1].trim();
  if (params === "") return 0;
  // Top-level commas only: a nested generic (`list<u8>`) carries none, but the
  // island stays scalar so the split is exact rather than approximately right.
  let depth = 0;
  let count = 1;
  for (const char of params) {
    if (char === "<") depth++;
    else if (char === ">") depth--;
    else if (char === "," && depth === 0) count++;
  }
  return count;
}

// ---------------------------------------------------------------------------
// 1. The interface is in the world, and both composed copies agree.
// ---------------------------------------------------------------------------

test("island-markdown: declared in the world with exactly one op", () => {
  // The four wiring points start here: without the WIT a guest cannot even
  // compile a call to it, and the other three have nothing to wire.
  // MUT:island-wit-missing
  const declared = declaredFunctions("_handwritten.wit", "island-markdown");
  assert.deepEqual(declared, ["render"], "the interface must declare exactly `render`");

  const world = readFileSync(join(WIT_DIR, "browser-full.wit"), "utf8");
  assert.match(
    world,
    /^\s+import island-markdown;$/m,
    "the world must import island-markdown, or a guest cannot import it",
  );
});

test("island-markdown: the embedded and single-source WIT copies agree", () => {
  // The page builds against packages/web/wit/composed (build.rs prefers it) and
  // the gates read packages/browser-worlds/wit/composed. A declaration in one
  // copy only is the shape that let `get-momentum` desync before W2.
  // MUT:island-wit-unsynced
  assert.deepEqual(
    declaredFunctions("_handwritten.wit", "island-markdown"),
    declaredFunctions("_handwritten.wit", "island-markdown", WIT_MIRROR_DIR),
    "the embedded and single-source WIT disagree: run `just wit-sync`",
  );
});

// ---------------------------------------------------------------------------
// 2. Arity: one, measured on the adapter AND parsed out of the WIT.
// ---------------------------------------------------------------------------

test("island-markdown.render: the adapter takes one parameter (Function.length)", () => {
  // MUT:island-adapter-2-ary
  assert.equal(typeof render, "function", "the adapter must export render");
  assert.equal(
    render.length,
    1,
    "jco passes the declared arguments positionally; a second parameter binds the " +
      "guest\'s argument to the wrong name and leaves the extra one undefined (#224)",
  );
});

test("island-markdown.render: the WIT declares the same one parameter", () => {
  // Pin BOTH sides of the count. `render.length === 1` alone would stay green if
  // the WIT later grew a parameter, which is the direction the guest notices.
  // MUT:island-wit-arity-drift
  assert.equal(declaredArity("_handwritten.wit", "island-markdown", "render"), 1);
  assert.deepEqual(
    Object.keys(islandMarkdown_exports).map((name) => name.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)),
    ["render"],
    "the adapter must export exactly the ops the WIT declares",
  );
});

// ---------------------------------------------------------------------------
// 3. The placeholder contract.
// ---------------------------------------------------------------------------

test("island-markdown.render: no island installed answers err, never an empty ok", () => {
  // An `ok("")` would mount as a blank card the guest cannot tell apart from an
  // empty document. The failure has to be reportable, so it is the err arm.
  // MUT:island-missing-becomes-ok
  installIsland(undefined);
  const result = render("**x**");
  assert.equal(result.tag, "err", "an absent island must not report success");
  assert.match(String(result.val), /not installed/);
  assert.doesNotMatch(String(result.val), /^$/, "the reason must say what is missing");
});

test("island-markdown.render: an installed island\'s HTML comes back VERBATIM", () => {
  // The adapter is a shim, not a second renderer: whatever the island returns is
  // the answer. A wrapper that post-processed it would be the duplicate
  // implementation this island exists to delete, and it would do so invisibly.
  // MUT:island-adapter-post-processes
  const html = '<p><strong>x</strong></p>\n<img src="x" onerror="alert(1)">';
  installIsland({ render: (src) => `${src}::${html}` });
  const result = render("**x**");
  assert.equal(result.tag, "ok");
  assert.equal(result.val, "**x**::" + html, "the adapter must not add, sanitise or reorder anything");
});

test("island-markdown.render: a throwing island becomes err with its own message", () => {
  // The guest needs a diagnosable failure, not a trap: an exception escaping an
  // import is a wasm trap, which loses the reason entirely.
  // MUT:island-throw-escapes
  installIsland({
    render: () => {
      throw new Error("parse failed at line 2");
    },
  });
  const result = render("# broken");
  assert.equal(result.tag, "err");
  assert.equal(result.val, "parse failed at line 2");
});

test("island-markdown.render: an installed module without render() is err, not a trap", () => {
  // A resolution that "succeeded" is not the same as a usable island.
  // MUT:island-installed-without-render
  installIsland({});
  const result = render("x");
  assert.equal(result.tag, "err");
  assert.match(String(result.val), /exports no render/);
});

test("island-markdown.render: a callable module is INSTALLED, not reported absent", () => {
  // A module namespace is an object, but a bundled module can be a function. Both
  // mean "installed"; the usable/unusable distinction belongs to the render check,
  // and conflating them would report a present-but-wrong island as missing — which
  // sends an operator looking for an install that is already there.
  // MUT:island-callable-read-as-absent
  installIsland(function islandModule() {});
  const result = render("x");
  assert.equal(result.tag, "err");
  assert.match(String(result.val), /exports no render/, "a function module must not read as absent");
});

test("island-markdown: the registry wires it under the bare WIT name", () => {
  // Point ② of the four: the boot builds the import object from this registry,
  // so an interface missing here is refused before instantiate — a declared
  // capability the host cannot provide.
  // MUT:island-registry-entry-dropped
  assert.equal(INTERFACES[SPECIFIER], islandMarkdown_exports);
});

// ---------------------------------------------------------------------------
// 4. Fail-closed capability: the boot\'s own refusal, driven for real.
// ---------------------------------------------------------------------------

/**
 * The REAL `buildImports` out of the boot template, closed over an injected
 * realm. Extracted by source offsets the way `instance.test.ts` does it — a
 * re-implementation here would prove nothing about the shipped refusal.
 */
function buildImportsFromBoot(glue) {
  const boot = readFileSync(BOOT, "utf8");
  const start = boot.indexOf("const normalizeInterface = (name) =>");
  const start2 = boot.indexOf("const buildImports = async (capabilities) => {");
  assert.ok(start > 0 && start2 > start, "the boot template no longer carries buildImports");
  const end = boot.indexOf("\n        };", start2);
  assert.ok(end > start, "buildImports does not end where expected");
  const body = boot.slice(start, end + "\n        };".length);
  const realm = { __TAIRITSU_GLUE__: { INTERFACES: glue }, __wasiShimModules: null };
  const factory = new Function("globalThis", body + "\nreturn buildImports;");
  return factory(realm);
}

test("a guest declaring island-markdown on a host without the adapter is REFUSED by name", () => {
  // Point ④: the capability is what a guest declares, and the boot refuses a
  // declared-but-unprovided interface BEFORE instantiate. Without this the call
  // would reach jco as a missing import — an opaque LinkError, or worse, a
  // renderer that mounts nothing and shows a blank card.
  // MUT:island-capability-refusal-removed
  const glue = {
    // The rest of the registry, so the refusal under test is the island\'s and
    // not "everything is missing".
    "@tairitsu-glue/document": { createElement: () => ({}) },
  };
  const buildImports = buildImportsFromBoot(glue);
  return (async () => {
    await assert.rejects(
      () => buildImports({ interfaces: ["document", "island-markdown"], wasiModules: [] }),
      (error) => {
        assert.match(
          String(error && error.message),
          /declares capabilities the host does not provide: island-markdown$/,
          "the refusal must NAME the island, and it must be the boot\'s own error",
        );
        return true;
      },
    );
  })();
});

test("a guest declaring island-markdown on a host WITH the adapter boots", () => {
  // The other arm, so the refusal above cannot be satisfied by refusing
  // everything: the same declaration with the adapter wired must produce the
  // import entry the wrapper expects.
  // MUT:island-capability-refusal-overbroad
  const buildImports = buildImportsFromBoot({ [SPECIFIER]: islandMarkdown_exports });
  return (async () => {
    const imports = await buildImports({ interfaces: ["island-markdown"], wasiModules: [] });
    assert.deepEqual(Object.keys(imports), ["tairitsu-browser:full/island-markdown@0.2.0"]);
    assert.equal(imports["tairitsu-browser:full/island-markdown@0.2.0"], islandMarkdown_exports);
  })();
});

test("the same guest still fails closed when it also declares something absent", () => {
  // The island must not become a hole in the general rule: a declaration that
  // names one unprovided interface is refused even when the island is available.
  // MUT:island-availability-short-circuits
  const buildImports = buildImportsFromBoot({ [SPECIFIER]: islandMarkdown_exports });
  return (async () => {
    await assert.rejects(
      () => buildImports({ interfaces: ["island-markdown", "island-terminal"], wasiModules: [] }),
      /declares capabilities the host does not provide: island-terminal/,
    );
  })();
});
