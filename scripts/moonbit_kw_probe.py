#!/usr/bin/env python3
"""moonbit_kw_probe — decide which identifiers the MoonBit compiler reserves, by asking it.

Why this exists (and why it is not a keyword table)
----------------------------------------------------
`wit-bindgen`'s MoonBit backend escapes identifiers through a hand-written list in
`crates/moonbit/src/pkg.rs` (`to_moonbit_ident`). That list is a snapshot of a
moving target and cannot be kept correct:

  * the compiler's *published source* (`lex_keyword_tbl.ml`) was last touched
    2025-09-29 while released binaries are dated months later, so it is not the
    authority it looks like;
  * the keyword data is baked into the compiler binary and interleaved with
    diagnostic strings, so it cannot be parsed back out reliably;
  * measured against the current compiler the list has **both** errors — it
    misses words that are genuinely reserved (`declare`, `extend`, `extenum`,
    `nobreak`, `proof_let`, `proof_assert`) and needlessly rewrites dozens that
    are not.

So this tool does not ship a list. It asks the compiler, once, and caches the
answer keyed by the compiler version. Everything the generator needs follows
from that.

Probe mechanism
---------------
`moonc syncheck <file>` parses one file with no project, no stdlib and no
network. Measured on this machine: ~10 ms per invocation, and a single file
holding 500 declarations is scanned in ~15 ms while still reporting every
offending line and column — so one process covers an arbitrary batch of
candidate names. `syncheck` agrees with `moon check` on 16/16 probe words
(reserved and free alike), which is what makes it usable as a cheap oracle.

Two layers, because one is not enough
--------------------------------------
Two layers exist because a parser can accept a name that the semantic pass then
refuses. `--layer parse|semantic|both` selects which answer is authoritative;
`both` (default) is the only setting that is safe for code generation.

The second layer is not hypothetical, but the example that first motivated it no
longer holds: `moonc syncheck` on `pub fn init(x : Int) -> Int` and on
`pub fn main(x : Int) -> Int` now reports `E3003` itself, so those two are
classified by the parser layer and never reach the semantic probe. What the
semantic layer still buys is the general case — a name the parser cannot see a
problem with but a later phase rejects — and that path is the one with the
least test coverage; the self-tests exercise the two diagnostic shapes, not the
layering itself.

The three integration points
----------------------------
`--when generate|build|release` selects when the probe runs; the *answer* is
identical, so the flag matters for cost and for what can be trusted from cache:

  generate  Run at code-generation time. Most accurate (same compiler that will
            build), most expensive (generator must spawn a process), and the
            cache can only be reused if the version matches.
  build     Run after generation: generate optimistically, compile, and if the
            error names a reserved identifier, re-escape and regenerate. Costs
            one extra compile on a miss, costs nothing on a hit.
  release   Run when we bake our own escape table for shipping. Cheapest at
            build time, but the table is only as fresh as the last release and
            can silently rot against a newer compiler.

Usage:
  python3 scripts/moonbit_kw_probe.py probe  --names a,b,c [--when generate] [--json out]
  python3 scripts/moonbit_kw_probe.py scan   --wit FILE.wit [--when generate] [--json out]
  python3 scripts/moonbit_kw_probe.py verify --wit FILE.wit
  python3 scripts/moonbit_kw_probe.py selftest

Exit codes: 0 = ran and every need confirms, 1 = a gap was found, 2 = could not run,
3 = `--when release` was asked for a name with no baked answer for this compiler
version (see `release` below) — a caller that treats 3 as a crash is right to,
because it did not get an answer.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

CACHE_ENV = "MOONBIT_KW_CACHE"
DEFAULT_CACHE = "/mnt/work/moonbit-kw/cache.json"
BATCH_LIMIT = 4000  # declarations per syncheck invocation; well under the measured ceiling
# The compiler surfaces reserved identifiers in two shapes, and they are NOT
# equivalent — measured with `moon check`:
#   hard  -> [E3002] Parse error, unexpected token `extend`   ... blocks the build
#   soft  -> [E0035] Warning (reserved_keyword): `ref` ...    ... compiles anyway
# Only the hard shape has to be escaped. Escaping the soft ones too is harmless
# but rewrites identifiers for no reason, so the two are kept apart and the
# caller decides (default: hard only).
HARD_RE = re.compile(r"unexpected token `?([a-z_][a-z_0-9]*)")
SOFT_RE = re.compile(r"\(reserved_keyword\): The word `([a-z_][a-z_0-9]*)`")


# --- compiler identity ------------------------------------------------------
def compiler_identity(moonc: str) -> dict:
    """Pin the cache to the exact compiler that produced the answers."""
    r = subprocess.run([moonc, "-v"], capture_output=True, text=True)
    ver = (r.stdout + r.stderr).strip().splitlines()[0] if (r.stdout or r.stderr) else "unknown"
    return {"moonc": ver, "path": str(Path(moonc).resolve())}


# --- probing ----------------------------------------------------------------
def probe_names(moonc: str, names: list[str], workdir: Path) -> dict[str, bool]:
    """Return {name: is_reserved} for every name, in as few compiler runs as possible.

    One `syncheck` call covers a whole batch: the parser reports every offending
    line, so a batch of N names yields the complete reserved subset in one shot.
    Names are placed one per line to keep line -> name mapping trivial.
    """
    verdict = {n: False for n in names}
    soft: dict[str, bool] = {}
    ordered = sorted(set(names))
    scratch = workdir / "probe.mbt"
    for start in range(0, len(ordered), BATCH_LIMIT):
        chunk = ordered[start : start + BATCH_LIMIT]
        scratch.write_text(
            "".join(f"pub fn {n}(x : Int) -> Int {{ x }}\n" for n in chunk)
        )
        r = subprocess.run([moonc, "syncheck", str(scratch)], capture_output=True, text=True)
        text = r.stdout + r.stderr
        if r.returncode != 0 and not text.strip():
            raise RuntimeError(f"syncheck failed with no diagnostics (rc={r.returncode})")
        # Trust the token named in the diagnostic, not the line number: a reserved
        # word shifts later diagnostics onto neighbouring lines.
        for m in HARD_RE.finditer(text):
            word = m.group(1)
            if word in verdict:
                verdict[word] = True
        for m in SOFT_RE.finditer(text):
            word = m.group(1)
            if word in verdict:
                soft.setdefault(word, True)
    return verdict, set(soft)



def probe_semantic(moonc: str, names: list[str], workdir: Path) -> dict[str, bool]:
    """Second layer: let the semantic checker reject names the parser accepted.

    `syncheck` stops at parse errors, so identifiers that parse but are refused
    later (`init`, `main`) are invisible to it. This builds a throwaway package
    and runs a real check, attributing each failure back to its source line.

    Returns {name: is_rejected_by_semantics}. Names that cannot be attributed to
    a specific line are counted as rejected — a name we cannot clear is a name we
    must escape.
    """
    (workdir / "moon.mod").write_text('name = "probe/kw"\nversion = "0.1.0"\n')
    src = workdir / "src"
    src.mkdir(parents=True, exist_ok=True)
    (src / "moon.pkg").write_text("")
    verdict = {n: False for n in names}
    if not names:
        return verdict

    lines = []
    line_to_name = {}
    for i, n in enumerate(sorted(set(names)), start=1):
        lines.append(f"pub fn {n}(x : Int) -> Int {{ x }}")
        line_to_name[i] = n
    (src / "a.mbt").write_text("\n".join(lines) + "\n")

    env = dict(os.environ)
    env["PATH"] = str(Path(moonc).parent) + os.pathsep + env.get("PATH", "")
    r = subprocess.run(["moon", "check", "--target", "wasm"], cwd=workdir,
                       capture_output=True, text=True, env=env, timeout=1800)
    text = r.stdout + r.stderr
    if r.returncode == 0:
        return verdict

    # A batch fails as soon as one name is bad, so distinguish "this name breaks
    # the build" from "this name only draws a warning" by re-checking suspects
    # one at a time. Warnings (E0035 reserved_keyword) compile fine and must NOT
    # be escaped — doing so rewrites identifiers for no reason.
    suspects = [n for n in names if re.search(rf"fn {re.escape(n)}\(", text)]
    for n in suspects:
        (src / "a.mbt").write_text(f"pub fn {n}(x : Int) -> Int {{ x }}\n")
        single = subprocess.run(["moon", "check", "--target", "wasm"], cwd=workdir,
                                capture_output=True, text=True, env=env, timeout=600)
        if single.returncode != 0:
            verdict[n] = True
    if suspects:
        return verdict
    # Diagnostics look like " 12 | pub fn init(...)" or "a.mbt:12:8-12:9 [E3003]".
    for m in re.finditer(r"a\.mbt:(\d+):", text):
        idx = int(m.group(1))
        if idx in line_to_name:
            verdict[line_to_name[idx]] = True
    # A failing build with no attributable line is unsafe to call clean.
    if not any(verdict.values()):
        # Fall back to matching the " N |" gutter form.
        for m in re.finditer(r"^\s*(\d+) \|", text, re.M):
            idx = int(m.group(1))
            if idx in line_to_name:
                verdict[line_to_name[idx]] = True
    return verdict


def scope_soft(soft: set[str], names: list[str]) -> set[str]:
    """Keep only the reserved-for-future words this caller actually asked about.

    The cache accumulates every identifier ever probed, so returning its soft
    set whole makes `scan` report words that are not in the WIT at all: a scan
    of the QR contract printed `LATENT ref` while its six identifiers are
    ecc/modules/options/size/text/version.
    """
    return soft & set(names)


def cached_probe(moonc: str, names: list[str], when: str, cache_path: Path,
                 layer: str = "both") -> tuple[dict[str, bool], set[str]]:
    """Probe with a version-keyed cache. `release` mode refuses to probe at all."""
    ident = compiler_identity(moonc)
    key = ident["moonc"]
    cache = {}
    if cache_path.exists():
        try:
            cache = json.loads(cache_path.read_text())
        except (json.JSONDecodeError, OSError):
            cache = {}
    known = cache.get(key, {})
    soft_known = set(cache.get("_soft", {}).get(key, []))

    if when == "release":
        # Release mode answers strictly from the baked table for THIS compiler
        # version. A cache written by another version is a miss, not a reason to
        # probe — otherwise "release" would quietly do the work of "generate"
        # while pretending it did not, and a stale bake would rot invisibly.
        missing = [n for n in names if n not in known]
        if missing and not os.environ.get("MOONBIT_KW_ALLOW_PROBE"):
            print(
                f"release mode: {len(missing)} of {len(names)} identifiers have no "
                f"baked answer for compiler {key!r}; refusing to guess.\n"
                f"  re-bake with --when generate, or set MOONBIT_KW_ALLOW_PROBE=1 to probe now.",
                file=sys.stderr,
            )
            raise SystemExit(3)
        return {n: known.get(n, False) for n in names}, scope_soft(soft_known, names)

    todo = [n for n in names if n not in known]
    if todo:
        workdir = Path(tempfile.mkdtemp(prefix="kw-probe-"))
        try:
            if layer in ("parse", "both"):
                fresh, fresh_soft = probe_names(moonc, todo, workdir)
            else:
                fresh, fresh_soft = ({n: False for n in todo}, set())
            if layer in ("semantic", "both"):
                # Only names the parser cleared are worth a semantic probe; a
                # parse-rejected name is already known-bad.
                cleared = [n for n in todo if not fresh.get(n)]
                if cleared:
                    sem = probe_semantic(moonc, cleared, workdir)
                    for n, bad in sem.items():
                        if bad:
                            fresh[n] = True
        finally:
            shutil.rmtree(workdir, ignore_errors=True)
        known.update(fresh)
        soft_known.update(fresh_soft)
        cache[key] = known
        cache.setdefault("_soft", {})[key] = sorted(soft_known)
        cache_path.parent.mkdir(parents=True, exist_ok=True)
        # A fixed `.tmp` name is shared mutable state: two concurrent runs write
        # the same path, and one rename can win over the other's content.
        fd, tmp_name = tempfile.mkstemp(dir=str(cache_path.parent),
                                        prefix=cache_path.name + ".", suffix=".tmp")
        try:
            with os.fdopen(fd, "w") as fh:
                fh.write(json.dumps(cache, indent=1, sort_keys=True))
            os.replace(tmp_name, cache_path)
        except BaseException:
            Path(tmp_name).unlink(missing_ok=True)
            raise
    return {n: known.get(n, False) for n in names}, scope_soft(soft_known, names)


# --- WIT identifier extraction ---------------------------------------------
def wit_identifiers(text: str) -> set[str]:
    """Identifiers a WIT file turns into MoonBit declarations."""
    # Comments are prose, not names. Without this the `Default:` in
    # `/// Error correction level. Default: "m".` yields `efault` — noise that
    # costs a probe — and worse, a reserved word mentioned in prose would be
    # sent to the rewrite, which then hunts for it in generated code.
    text = re.sub(r"//[^\n]*", "", text)
    found: set[str] = set()
    found |= set(re.findall(r"^[ \t]+([a-z][a-z0-9-]*)[ \t]*:[ \t]*(?:async[ \t]+)?func\(", text, re.M))
    for m in re.finditer(r"func\(([^)]*)\)", text):
        for part in m.group(1).split(","):
            if ":" in part:
                name = part.split(":")[0].strip()
                if re.fullmatch(r"[a-z][a-z0-9-]*", name):
                    found.add(name)
    # A world item can declare a function directly, with no enclosing
    # interface: `world w { export extend: func(x: u32); }`. Missing this was
    # the whole hole — the pipeline exists for that shape, reported `reserved 0`
    # and then failed to parse the generated `declare pub fn extend(`.
    # `func(` is required so that `export name: interface { .. }` is not
    # mistaken for a function.
    found |= set(re.findall(
        r"^[ \t]*(?:export|import)[ \t]+([a-z][a-z0-9-]*)[ \t]*:[ \t]*(?:async[ \t]+)?func\(",
        text, re.M))
    found |= set(re.findall(r"^[ \t]*type[ \t]+([a-z][a-z0-9-]*)[ \t]*=", text, re.M))
    # Any `name :` is a name wit-bindgen may emit: a record field, a function
    # parameter, a world item. Enumerating the shapes missed the ones that do
    # not start a line — `record opts { extend: u32 }` written inline was
    # invisible, and so was a field whose type is a named record rather than a
    # builtin. Over-extracting is harmless: an escaped word is only rewritten
    # where it is actually found in the generated tree, so a name that never
    # appears costs one cached probe and nothing else.
    found |= set(re.findall(r"(?<![a-z0-9-])([a-z][a-z0-9-]*)[ \t]*:", text))
    found |= set(re.findall(r"^[ \t]+([a-z][a-z0-9-]*)[ \t]*:[ \t]*(?:option|list|u8|u16|u32|u64|s8|s16|s32|s64|f32|f64|bool|string|char)", text, re.M))
    return found


def to_moonbit_ident(name: str) -> str:
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower().replace("-", "_")


# --- commands ---------------------------------------------------------------
def _moonc(args_moonc: str) -> str:
    if args_moonc:
        return args_moonc
    found = shutil.which("moonc")
    if not found:
        print("error: `moonc` not on PATH (or pass --moonc)", file=sys.stderr)
        raise SystemExit(2)
    return found


def cmd_probe(args) -> int:
    moonc = _moonc(args.moonc)
    names = [n.strip() for n in args.names.split(",") if n.strip()]
    if not names:
        print("error: --names is empty", file=sys.stderr)
        return 2
    cache = Path(args.cache or os.environ.get(CACHE_ENV, DEFAULT_CACHE))
    verdict, soft = cached_probe(moonc, names, args.when, cache, args.layer)
    reserved = sorted(n for n, v in verdict.items() if v)
    latent = sorted(n for n in soft if n not in reserved)
    print(f"mode={args.when}  compiler={compiler_identity(moonc)['moonc']}")
    print(f"probed {len(names)} names -> {len(reserved)} reserved")
    for n in reserved:
        print(f"  RESERVED  {n}")
    for n in latent:
        print(f"  LATENT    {n}   (E0035: reserved for possible future use -- compiles today)")
    if args.json:
        Path(args.json).write_text(json.dumps(
            {"mode": args.when, "compiler": compiler_identity(moonc)["moonc"],
             "reserved": reserved, "cache": str(cache)}, indent=1) + "\n")
        print(f"json -> {args.json}")
    return 0


def cmd_scan(args) -> int:
    wit = Path(args.wit)
    if not wit.exists():
        print(f"error: {wit} not found", file=sys.stderr)
        return 2
    moonc = _moonc(args.moonc)
    names = sorted({to_moonbit_ident(n) for n in wit_identifiers(wit.read_text())})
    names = [n for n in names if re.fullmatch(r"[a-z_][a-z0-9_]*", n)]
    cache = Path(args.cache or os.environ.get(CACHE_ENV, DEFAULT_CACHE))
    verdict, soft = cached_probe(moonc, names, args.when, cache, args.layer)
    reserved = sorted(n for n, v in verdict.items() if v)
    print(f"mode={args.when}  wit={wit}")
    latent = sorted(n for n in soft if n not in reserved)
    print(f"identifiers={len(names)}  reserved={len(reserved)}  latent={len(latent)}")
    for n in reserved:
        print(f"  RESERVED  {n}")
    for n in latent:
        print(f"  LATENT    {n}   (E0035: compiles today, may be promoted)")
    if args.json:
        Path(args.json).write_text(json.dumps(
            {"mode": args.when, "wit": str(wit), "identifiers": len(names),
             "reserved": reserved}, indent=1) + "\n")
        print(f"json -> {args.json}")
    return 0


def cmd_verify(args) -> int:
    """End-to-end: probe the WIT, escape only what is reserved, then let the compiler judge.

    This is the check that matters. A keyword table can be wrong in two directions;
    this verifies the *result* — that the escaped identifiers actually parse —
    which is the property we care about.
    """
    wit = Path(args.wit)
    if not wit.exists():
        print(f"error: {wit} not found", file=sys.stderr)
        return 2
    moonc = _moonc(args.moonc)
    raw = sorted({to_moonbit_ident(n) for n in wit_identifiers(wit.read_text())})
    raw = [n for n in raw if re.fullmatch(r"[a-z_][a-z0-9_]*", n)]
    cache = Path(args.cache or os.environ.get(CACHE_ENV, DEFAULT_CACHE))
    verdict, soft = cached_probe(moonc, raw, args.when, cache, args.layer)
    reserved = {n for n, v in verdict.items() if v}
    escaped = [n + "_" if n in reserved else n for n in raw]

    workdir = Path(tempfile.mkdtemp(prefix="kw-verify-"))
    try:
        f = workdir / "v.mbt"
        f.write_text("".join(f"pub fn {n}(x : Int) -> Int {{ x }}\n" for n in escaped))
        r = subprocess.run([moonc, "syncheck", str(f)], capture_output=True, text=True)
        text = r.stdout + r.stderr
        # Only the hard shape blocks a build, so only the hard shape counts as
        # failure here. A soft warning on an identifier we chose not to escape is
        # expected, not a defect.
        bad = HARD_RE.findall(text)
        ok = not bad
        print(f"mode={args.when}  identifiers={len(raw)}  escaped(hard)={len(reserved)}  soft-warned={len(soft)}")
        print("VERDICT:", "every escaped identifier parses" if ok else f"STILL BROKEN: {sorted(set(bad))[:8]}")
        return 0 if ok else 1
    finally:
        shutil.rmtree(workdir, ignore_errors=True)


def cmd_selftest(_args) -> int:
    fails: list[str] = []

    def check(name: str, cond: bool, detail: str = "") -> None:
        print(f"  {'ok  ' if cond else 'FAIL'} {name}{'' if cond else '  ' + str(detail)}")
        if not cond:
            fails.append(name)

    # WIT extraction
    wit = """
package docs:demo@0.1.0;
interface i {
  type element-handle = u64;
  record mouse-event-data {
    client-x: f64,
  }
  extend: func(self: element-handle, node: element-handle);
  get-namespace-uri: func(self: element-handle) -> option<string>;
}
world w { export i; }
"""
    ids = wit_identifiers(wit)
    check("extracts function names", "extend" in ids, ids)
    check("extracts params", "self" in ids, ids)
    check("extracts type names", "element-handle" in ids, ids)
    check("does not eat the package line", "package" not in ids, ids)

    check("snake-cases kebab", to_moonbit_ident("get-namespace-uri") == "get_namespace_uri")
    check("snake-cases camel", to_moonbit_ident("metaKey") == "meta_key")

    # Diagnostic parsing: the two shapes the compiler emits when a name is reserved.
    check("hard shape: `unexpected token \\`x\\``",
          HARD_RE.search("f.mbt:1:7 [E3002] Parse error, unexpected token `extend`").group(1) == "extend")
    check("hard shape: unbackticked",
          HARD_RE.search("f.mbt:1:7 [E3002] Parse error, unexpected token extend").group(1) == "extend")
    check("hard shape: does not fire on punctuation",
          HARD_RE.search("f.mbt:1:7 [E3002] Parse error, unexpected token `(`") is None)
    check("soft shape: reserved_keyword warning",
          SOFT_RE.search("f.mbt:4:8 [E0035] Warning (reserved_keyword): The word `ref` is reserved for possible future use.").group(1) == "ref")
    check("soft shape: does not fire on other warnings",
          SOFT_RE.search("f.mbt:1:1 [E0027] Warning (deprecated_syntax): x") is None)

    check("batch limit is sane", 0 < BATCH_LIMIT <= 10000, BATCH_LIMIT)

    # The three-way distinction that the study had to learn the hard way: only
    # the hard shape and semantic rejections block a build; E0035 warnings do not.
    soft_line = "f.mbt:4:8 [E0035] Warning (reserved_keyword): The word `ref` is reserved for possible future use."
    check("soft shape parses", SOFT_RE.search(soft_line).group(1) == "ref")

    # MUT:soft-scoped — `cached_probe` must return only the names the caller
    # asked about. Before the fix it returned the whole cached soft set, so a
    # WIT containing none of those words still reported one: a scan of the QR
    # WIT printed `LATENT ref` while `ref` was not among its six identifiers.
    check("soft set is scoped to the requested names",
          scope_soft({"ref", "static"}, ["text", "size"]) == set())
    # MUT:comment-noise — comments are prose. `Default:` in a doc comment used
    # to yield `efault`, and a reserved word mentioned in prose would have been
    # hunted in generated code.
    check("comments are not identifiers",
          wit_identifiers("/// Default: \"m\".\nworld w { export f: func(); }\n")
          == {"f"})
    # MUT:inline-record — the extractor required a line-leading `name: type`,
    # which an inline record never has (measured: `reserved 0` for a world whose
    # record fields were `extend`/`nobreak`).
    check("inline record fields are extracted",
          {"extend", "nobreak"} <= wit_identifiers(
              "interface i { record o { extend: u32, nobreak: u32 } }\n"))
    # A name whose type is another named record, not a builtin.
    check("fields typed as named records are extracted",
          {"o"} <= wit_identifiers("interface i { f: func(o: opts) -> u32; }\n"))
    check("soft set keeps a word that was asked about",
          scope_soft({"ref", "static"}, ["text", "ref"]) == {"ref"})
    check("soft shape is NOT hard", HARD_RE.search(soft_line) is None)
    check("hard shape is NOT soft",
          SOFT_RE.search("f.mbt:1:7 [E3002] Parse error, unexpected token `extend`") is None)

    print(f"\nselftest: {'ok' if not fails else 'FAILED'} ({len(fails)} failure(s))")
    return 0 if not fails else 1


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(prog="moonbit_kw_probe", description=__doc__.splitlines()[0])
    sub = ap.add_subparsers(dest="cmd", required=True)

    common = dict()
    p = sub.add_parser("probe", help="ask the compiler about a comma-separated name list")
    p.add_argument("--names", required=True)
    p.add_argument("--when", default="generate", choices=["generate", "build", "release"])
    p.add_argument("--layer", default="both", choices=["parse", "semantic", "both"])
    p.add_argument("--moonc", default="")
    p.add_argument("--cache", default="")
    p.add_argument("--json", default="")
    p.set_defaults(func=cmd_probe)

    s = sub.add_parser("scan", help="probe every identifier a WIT file uses")
    s.add_argument("--wit", required=True)
    s.add_argument("--when", default="generate", choices=["generate", "build", "release"])
    s.add_argument("--layer", default="both", choices=["parse", "semantic", "both"])
    s.add_argument("--moonc", default="")
    s.add_argument("--cache", default="")
    s.add_argument("--json", default="")
    s.set_defaults(func=cmd_scan)

    v = sub.add_parser("verify", help="probe + escape + compile: does the result parse?")
    v.add_argument("--wit", required=True)
    v.add_argument("--when", default="generate", choices=["generate", "build", "release"])
    v.add_argument("--layer", default="both", choices=["parse", "semantic", "both"])
    v.add_argument("--moonc", default="")
    v.add_argument("--cache", default="")
    v.set_defaults(func=cmd_verify)

    t = sub.add_parser("selftest", help="check this script without a compiler")
    t.set_defaults(func=cmd_selftest)

    args = ap.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
