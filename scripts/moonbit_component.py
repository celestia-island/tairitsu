#!/usr/bin/env python3
"""Build a MoonBit component from a WIT world and verify it against this repo.

Why this is in the repository
-----------------------------
MoonBit is a second guest language for the component-model runtime this repo
maintains. A WIT world can be implemented in Rust (the existing lane:
`cargo build --target wasm32-wasip2`) or in MoonBit; both produce components
that this repo's own runtime loads. Keeping the MoonBit lane in-tree means it is
gated, reviewed and versioned like everything else, instead of living as a
local-side script nobody else can run.

The one non-obvious thing this script exists for
------------------------------------------------
`wit-bindgen moonbit` emits identifiers verbatim from the WIT. Some of them are
reserved by the MoonBit compiler, and the set of reserved words cannot be
maintained as a table: the compiler's published keyword file lags its released
binaries by months, and the binaries reserve contextual words that appear in no
table at all (measured: `extend`, `enumview`, `proof_let`, `proof_assert` are
all rejected by `moonc v1.0.0-rc2` and none is in `lex_keyword_tbl.ml`).

So instead of shipping a list, this pipeline **asks the compiler**: it probes
every WIT-derived identifier with `moonc syncheck`, rewrites only the ones the
compiler refuses, and then lets the same compiler judge the result. That check
is the actual gate — a keyword list can be wrong in both directions (missing a
reserved word, or needlessly rewriting a free one), while "the generated package
parses" is the property we care about.

Escaping never touches `#export_name` literals. Those carry the WIT spelling,
so the component's external contract is byte-identical no matter what the
MoonBit-side identifiers are called.

Usage
-----
    python3 scripts/moonbit_component.py build \\
        --wit examples/moonbit-qr/wit/qr.wit --world qr \\
        --out target/moonbit/qr

    python3 scripts/moonbit_component.py selftest

Exit codes: 0 success, 1 a stage failed, 2 missing tool or input.
"""
from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(Path(__file__).resolve().parent))
from moonbit_kw_probe import cached_probe, to_moonbit_ident, wit_identifiers  # noqa: E402

STAGES = ["generate", "probe", "escape", "overlay", "check", "build", "component"]


class StageError(RuntimeError):
    def __init__(self, stage: str, cmd: list[str], out: str, code: int):
        self.stage, self.cmd, self.out, self.code = stage, cmd, out, code
        super().__init__(f"stage {stage} failed (rc={code})")


def run_stage(stage: str, cmd: list[str], cwd: Path | None = None, env=None) -> str:
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, env=env)
    text = (r.stdout or "") + (r.stderr or "")
    if r.returncode != 0:
        raise StageError(stage, cmd, text, r.returncode)
    return text


def which_or_die(name: str, hint: str) -> str:
    found = shutil.which(name)
    if not found:
        print(f"error: `{name}` not found — {hint}", file=sys.stderr)
        raise SystemExit(2)
    return found


GENERATED_DIRS = ("gen", "interface", "world")


def _generated_mbt(tree: Path):
    """`.mbt` files wit-bindgen wrote — never dependency sources."""
    for name in GENERATED_DIRS:
        d = tree / name
        if d.is_dir():
            yield from sorted(d.rglob("*.mbt"))


def stage_escape(tree: Path, reserved: set[str]) -> int:
    """Rewrite only MoonBit-side identifiers the compiler refused.

    Declarations and call sites must both change, or the package will not
    resolve. String literals are skipped: `#export_name` carries the WIT
    spelling and changing it would alter the component's contract.
    """
    if not reserved:
        return 0
    changed = 0
    # Only the generated tree: `.mooncakes/` holds the source of every
    # dependency, and `rglob` over the whole tree rewrote those too (measured:
    # a tree with one dependency reported "2 file(s) rewritten"). Renaming a
    # third party's identifiers is not ours to do, and the rewrite is persistent.
    # `_build/` is compiler output and has no `.mbt`, but it is excluded by the
    # same rule rather than by luck.
    for f in sorted(_generated_mbt(tree)):
        src = f.read_text()
        out = src
        for w in reserved:
            out = re.sub(rf"(\bpub\s+fn\s+){re.escape(w)}\(", rf"\1{w}_(", out)
            out = re.sub(rf"(\bdeclare\s+pub\s+fn\s+){re.escape(w)}\(", rf"\1{w}_(", out)
            # Protect what must not be rewritten: double-quoted strings (they
            # carry `#export_name` spellings) and comments (rewriting prose turns
            # a correct comment into a lie — measured: `// coded as extend(x)`
            # came back as `extend_(x)`). A `#|` WASM body is deliberately not
            # protected: its tokens are `local.get` / `(local i32)`, which match
            # none of the three patterns below.
            parts = re.split(r'("(?:[^"\\]|\\.)*"|//[^\n]*)', out)
            for i in range(0, len(parts), 2):
                seg = parts[i]
                seg = re.sub(rf"(?<![\w.]){re.escape(w)}\(", f"{w}_(", seg)
                # A parameter has to move with its declaration or the package
                # does not resolve: a WIT argument called `nobreak` is emitted
                # as `(nobreak : UInt)` in the signature and `(nobreak)` at the
                # call site. Rewriting only `name(` left the signature alone and
                # the build failed at `moon check` with a type error that never
                # mentions a reserved word — which is why the reserved-word
                # fixture in examples/moonbit-reserved exists.
                seg = re.sub(rf"(?<![\w.])({re.escape(w)})(\s*~?\s*:)", rf"{w}_\2", seg)
                seg = re.sub(rf"\(({re.escape(w)})\)", f"({w}_)", seg)
                # A record field named after a reserved word is emitted twice:
                # `struct Opts { extend : UInt; }` and the access `(o).extend`.
                # Renaming only the declaration leaves the two disagreeing, so
                # the access moves with it.
                seg = re.sub(rf"(?<![\w])\.{re.escape(w)}(?![\w])", f".{w}_", seg)
                parts[i] = seg
            out = "".join(parts)
        if out != src:
            f.write_text(out)
            changed += 1
    return changed


def stage_overlay(tree: Path, impl: Path | None) -> int:
    """Copy a hand-written implementation over the generated stub tree.

    `wit-bindgen` emits `declare pub fn ...` for every export, which only tells
    the compiler the signature. A real implementation has to live in that same
    package, so it is overlaid after generation and before `moon check` — which
    means the compiler, not this script, decides whether the implementation
    actually matches the generated interface.

    The impl directory mirrors the generated tree layout, e.g.
    `impl/gen/world/qr/encode.mbt` lands at `<tree>/gen/world/qr/encode.mbt`.

    MUT:overlay-path — `selftest` asserts the mirrored path, so changing the
    copy target makes "overlay copies mirrored path" fail.
    """
    if impl is None:
        return 0, set()
    impl = impl.resolve()
    if not impl.is_dir():
        raise StageError("overlay", [], f"impl directory not found: {impl}", 1)
    n = 0
    touched: set[Path] = set()
    for src in sorted(impl.rglob("*")):
        if not src.is_file():
            continue
        if src.is_symlink():
            # `copy2` would follow the link and copy its target, so an impl tree
            # containing a symlink pulls content from outside the tree into a
            # file the compiler then reads.
            raise StageError("overlay", [], f"refusing symlink in --impl: {src}", 1)
        rel = src.relative_to(impl)
        dst = tree / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, dst)
        n += 1
        # a `.mbt` file makes the package need the declared deps
        if src.suffix == ".mbt":
            touched.add(dst.parent)
    return n, touched


def stage_deps(tree: Path, deps: list[str]) -> int:
    """Add registry dependencies to the generated `moon.mod`.

    `wit-bindgen` writes the manifest from scratch on every run, so an
    implementation that needs a library (a QR encoder, a parser, …) would lose
    its `import { ... }` block. Passing the same dependency here keeps the
    manifest reproducible from the command line instead of hand-edited and
    silently overwritten on the next generation.
    """
    if not deps:
        return 0
    bad = [d for d in deps if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_./-]+@[^\s]+", d)]
    if bad:
        raise StageError("deps", [], f"--dep wants MODULE@VERSION, got {bad}", 1)
    manifest = tree / "moon.mod"
    if not manifest.is_file():
        raise StageError("deps", [], f"no moon.mod under {tree}", 1)
    text = manifest.read_text()
    if "import {" in text:
        raise StageError("deps", [], f"{manifest} already has an import block", 1)
    lines = "".join(f'  "{d}",\n' for d in deps)
    manifest.write_text(text.rstrip("\n") + "\n\nimport {\n" + lines + "}\n")
    return len(deps)


def ensure_package_imports(pkg_dirs: set[Path], deps: list[str]) -> int:
    """Make every overlaid package import the dependencies it now needs.

    The overlaid code calls into the dependency, but the package manifest that
    says so is generated, so it is added here rather than hand-maintained. Only
    the *import* block is touched; `warnings = "-44"` and the link options the
    generator wrote stay exactly as generated.

    MUT:deps-wiring — `selftest` asserts both halves: the import appears with an
    alias, and the pre-existing `warnings = "-44"` line survives.
    """
    if not deps or not pkg_dirs:
        return 0
    # `moon.mod` carries `module@version`; a `moon.pkg` import names the module
    # only — the version lives in the module manifest, not the package one.
    install = []
    for dep in deps:
        mod = dep.split("@", 1)[0]
        # The alias is spelled out rather than left to the default: the default
        # for `author/moon-qrcode` is not `@qrcode`, and guessing it produces an
        # error ("package qrcode is not imported") that looks like the overlay
        # is wrong when it is only the alias that differs.
        alias = mod.rsplit("/", 1)[-1].replace("-", "_").replace(".", "_")
        install.append((mod, alias))
    touched = 0
    for d in sorted(pkg_dirs):
        pkg = d / "moon.pkg"
        text = pkg.read_text() if pkg.exists() else ""
        missing = [(m, a) for m, a in install if f'"{m}"' not in text]
        if not missing:
            continue
        block = "import {\n" + "".join(f'  "{m}" @{a},\n' for m, a in missing) + "}\n\n"
        pkg.write_text(block + text)
        touched += 1
    return touched


def cmd_build(args) -> int:
    wit = Path(args.wit).resolve()
    if not wit.exists():
        print(f"error: {wit} not found", file=sys.stderr)
        return 2
    out = Path(args.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    tree = out / "gen-tree"

    wit_bindgen = args.wit_bindgen or which_or_die("wit-bindgen", "pass --wit-bindgen")
    moonc = args.moonc or which_or_die("moonc", "pass --moonc or put the MoonBit toolchain on PATH")
    wasm_tools = args.wasm_tools or which_or_die("wasm-tools", "pass --wasm-tools")

    env = dict(os.environ)
    if args.moon_home:
        env["MOON_HOME"] = args.moon_home
        env["PATH"] = str(Path(args.moon_home) / "bin") + os.pathsep + env.get("PATH", "")

    total = len(STAGES)
    print(f"[1/{total}] generate  ({wit.name} -> {tree})")
    if tree.exists() and args.clean:
        shutil.rmtree(tree)
    tree.mkdir(parents=True, exist_ok=True)
    run_stage("generate", [wit_bindgen, "moonbit", str(wit), "--out-dir", str(tree)])

    if args.dep:
        stage_deps(tree, list(args.dep))
        print(f"          dependencies: {', '.join(args.dep)}")

    print(f"[2/{total}] probe     (asking the compiler which identifiers are reserved)")
    raw = sorted({to_moonbit_ident(n) for n in wit_identifiers(wit.read_text())})
    raw = [n for n in raw if re.fullmatch(r"[a-z_][a-z0-9_]*", n)]
    cache = Path(args.cache or "/mnt/work/moonbit-kw/cache.json")
    verdict, soft = cached_probe(moonc, raw, "generate", cache, args.layer)
    reserved = {n for n, bad in verdict.items() if bad}
    latent = {n for n in soft if n not in reserved}
    # The set is printed, not just a count: a shared cache warmed by another
    # world makes counts ambiguous across runs.
    print(f"          reserved {len(reserved)}: {sorted(reserved) or '(none)'}")
    if latent:
        print(f"          latent (reserved-for-future, still compiles) {len(latent)}: {sorted(latent)}")

    print(f"[3/{total}] escape    (rewriting only what the compiler refused)")
    changed = stage_escape(tree, reserved)
    print(f"          {changed} file(s) rewritten")

    print(f"[4/{total}] overlay   (hand-written implementation over the stubs)")
    overlay, overlay_pkgs = stage_overlay(tree, Path(args.impl) if args.impl else None)
    print(f"          {overlay} file(s) overlaid" if overlay else "          (no --impl: stubs only)")
    if overlay_pkgs and args.dep:
        wired = ensure_package_imports(overlay_pkgs, list(args.dep))
        print(f"          deps wired into {wired} overlaid package(s)")

    print(f"[5/{total}] check     (moon check — the gate)")
    run_stage("check", ["moon", "check", "--target", "wasm"], cwd=tree, env=env)
    print("          clean")

    print(f"[6/{total}] build     (moon build --release)")
    run_stage("build", ["moon", "build", "--target", "wasm", "--release"], cwd=tree, env=env)
    cores = sorted((tree / "_build" / "wasm" / "release" / "build").rglob("*.wasm"),
                   key=lambda p: p.stat().st_size)
    if not cores:
        raise StageError("build", ["moon", "build"], "no .wasm produced", 1)
    core = cores[-1]
    print(f"          {core.name}: {core.stat().st_size} B")

    print(f"[7/{total}] component (wasm-tools embed + new)")
    # `--encoding utf16` is not optional for MoonBit: its strings are UTF-16 and
    # omitting this flag lets every string cross the ABI as interleaved-NUL
    # garbage, silently.
    emb = out / f"{args.world}.embedded.wasm"
    comp = out / f"{args.world}.component.wasm"
    run_stage("embed", [wasm_tools, "component", "embed", str(wit), "--world", args.world,
                        "--encoding", "utf16", str(core), "-o", str(emb)])
    run_stage("new", [wasm_tools, "component", "new", str(emb), "-o", str(comp)])
    # `component new` can emit a component that does not validate — a bad string
    # encoding or a stack-discipline error in inline wasm only surfaces here — so
    # the artefact is checked rather than assumed good.
    run_stage("validate", [wasm_tools, "validate", str(comp)])
    print(f"          {comp.name}: {comp.stat().st_size} B")

    print("\nOK")
    if args.json:
        Path(args.json).write_text(
            json.dumps({"wit": str(wit), "world": args.world,
                        "reserved": sorted(reserved), "latent": sorted(latent),
                        "files_escaped": changed,
                        "core_bytes": core.stat().st_size,
                        "component": str(comp)}, indent=1) + "\n")
        print(f"json -> {args.json}")
    return 0


# --- selftest ---------------------------------------------------------------
def cmd_selftest(_args) -> int:
    fails = []

    def check(name, cond, detail=""):
        print(f"  {'ok  ' if cond else 'FAIL'} {name}{'' if cond else '  ' + str(detail)}")
        if not cond:
            fails.append(name)

    tmp = Path(tempfile.mkdtemp(prefix="mbc-selftest-"))
    try:
        (tmp / "gen").mkdir()
        f = tmp / "gen" / "a.mbt"
        f.write_text(
            'declare pub fn extend(x : UInt) -> UInt\n'
            'pub fn w(p : Int) -> Int {\n'
            '  let r : UInt = extend((p).reinterpret_as_uint())\n'
            '  r.reinterpret_as_int()\n'
            '}\n'
            '#export_name("docs:i/iface@0.1.0#extend")\n'
        )
        n = stage_escape(tmp, {"extend"})
        out = f.read_text()
        check("escapes the declaration", "declare pub fn extend_(" in out, out)
        check("escapes the call site", "= extend_((" in out, out)
        check("leaves export_name untouched",
              '#export_name("docs:i/iface@0.1.0#extend")' in out, out)
        check("reports one changed file", n == 1, n)

        n2 = stage_escape(tmp, {"extend"})
        check("second pass is a no-op", n2 == 0 and f.read_text() == out, n2)

        f.write_text("pub fn keep_me(x : Int) -> Int { x }\n")
        before = f.read_text()
        stage_escape(tmp, {"extend"})
        check("unrelated identifiers untouched", f.read_text() == before)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)

    check("stage list complete", STAGES == ["generate", "probe", "escape", "overlay", "check", "build", "component"])

    # overlay: files land at the mirrored path, and a missing dir is refused
    ow = Path(tmp) / "overlay-tree"
    oi = Path(tmp) / "overlay-impl"
    (ow).mkdir(parents=True)
    (oi / "gen" / "world").mkdir(parents=True)
    (oi / "gen" / "world" / "e.mbt").write_text("pub fn f() -> Int { 1 }\n")
    n, _pkgs = stage_overlay(ow, oi)
    # MUT:escape-scope — rewriting dependency sources is not ours to do, and
    # `rglob` over the tree did exactly that (a tree with one dependency
    # reported "2 file(s) rewritten").
    _d = Path(tmp) / "scopetree"
    (_d / "gen").mkdir(parents=True)
    (_d / "gen" / "top.mbt").write_text("pub fn extend(x : Int) -> Int { x }\n")
    (_d / ".mooncakes" / "dep").mkdir(parents=True)
    (_d / ".mooncakes" / "dep" / "lib.mbt").write_text("pub fn extend(x : Int) -> Int { x }\n")
    _n = stage_escape(_d, {"extend"})
    check("escape rewrites generated code", _n == 1, _n)
    check("escape leaves dependency sources alone",
          (_d / ".mooncakes" / "dep" / "lib.mbt").read_text().startswith("pub fn extend("))

    check("overlay copies mirrored path", n == 1 and (ow / "gen" / "world" / "e.mbt").exists())
    try:
        stage_overlay(ow, Path(tmp) / "definitely-missing")
        check("overlay rejects missing impl dir", False)
    except StageError:
        check("overlay rejects missing impl dir", True)

    # deps get wired into exactly the packages an .mbt landed in
    dp = Path(tmp) / "dep-tree" / "gen" / "world"
    dp.mkdir(parents=True)
    (dp / "moon.pkg").write_text('warnings = "-44"\n')
    wired = ensure_package_imports({dp}, ["lib/qr@0.2.0"])
    body = (dp / "moon.pkg").read_text()
    check("deps wired into overlaid package",
          wired == 1 and '"lib/qr" @qr' in body and "@0.2.0" not in body
          and 'warnings = "-44"' in body)
    check("deps are idempotent", ensure_package_imports({dp}, ["lib/qr@0.2.0"]) == 0)

    print(f"\nselftest: {'ok' if not fails else 'FAILED'} ({len(fails)} failure(s))")
    return 0 if not fails else 1


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="moonbit_component", description=__doc__.splitlines()[0])
    sub = ap.add_subparsers(dest="cmd", required=True)

    b = sub.add_parser("build", help="WIT -> MoonBit component")
    b.add_argument("--wit", required=True)
    b.add_argument("--world", required=True)
    b.add_argument("--out", required=True)
    b.add_argument("--layer", default="both", choices=["parse", "semantic", "both"])
    b.add_argument("--clean", action="store_true")
    b.add_argument("--impl", default="", help="directory mirroring the generated tree; copied over it after generation")
    b.add_argument("--dep", action="append", default=[], metavar="MODULE@VERSION", help="registry dependency to add to the generated moon.mod; repeatable")
    b.add_argument("--wit-bindgen", default="")
    b.add_argument("--moonc", default="")
    b.add_argument("--moon-home", default="")
    b.add_argument("--wasm-tools", default="")
    b.add_argument("--cache", default="")
    b.add_argument("--json", default="")
    b.set_defaults(func=cmd_build)

    s = sub.add_parser("selftest", help="offline checks for the escaping logic")
    s.set_defaults(func=cmd_selftest)

    args = ap.parse_args(argv)
    try:
        return args.func(args)
    except StageError as e:
        print(f"\nERROR at stage `{e.stage}` (rc={e.code})", file=sys.stderr)
        print(f"  command: {' '.join(e.cmd)}", file=sys.stderr)
        print(e.out[-2000:], file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
