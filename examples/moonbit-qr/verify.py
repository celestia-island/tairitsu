#!/usr/bin/env python3
"""Check the built MoonBit component against recorded reference matrices.

The matrices in `expected/` were produced by hikari's Rust QR component
(`hikari/packages/wasm/qr`, the `qrcode` crate) for the same inputs, so a match
means the two components agree module-for-module on the cases recorded here.

How to run it without a JS toolchain
------------------------------------
The component is transpiled once with `jco transpile` and then driven from
Node. Both are only needed for this check, not for building the component:

    jco transpile qr.component.wasm -o verify-js
    python3 verify.py --js verify-js/qr.component.js

Wire it into a pipeline that already has `jco` on PATH, or skip it: the
component itself is verified by `wasm-tools validate` during the build.

Why a recorded matrix instead of re-encoding with the Rust crate
----------------------------------------------------------------
Re-running the Rust component would make the check depend on hikari, a second
toolchain, and a second build. Recording the output makes this a plain file
comparison that works offline, and the `expected/` header records exactly which
producer and inputs each file corresponds to.
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXPECTED = HERE / "expected"
WIT_COPY = HERE / "wit" / "qr.wit"

#: The hikari contract this directory mirrors. `wit/qr.wit` is a copy, so it can
#: drift; when a hikari checkout is reachable the copy is compared byte for byte.
WIT_UPSTREAM = Path("packages") / "wasm" / "qr" / "wit" / "qr.wit"
WIT_CHECK = "ran"
HIKARI_ENV = "HIKARI_MANIFEST_DIR"

# name -> (text, options). Must match the header recorded in the .txt files.
CASES = [
    ("hello-world-m", "HELLO WORLD", None),
    ("celestia-m", "celestia", None),
    ("url-m", "https://example.com/path?q=1", None),
    ("hello-world-q", "HELLO WORLD", {"ecc": "q"}),
    ("hello-world-h", "HELLO WORLD", {"ecc": "h"}),
]

JS_DRIVER = """
import(process.argv[2]).then(async (m) => {
  const cases = JSON.parse(process.argv[3]);
  const out = {};
  for (const [name, text, opts] of cases) {
    const r = m.encode(text, opts ?? undefined);
    out[name] = { size: r.size, version: r.version, ecc: r.ecc,
                  modules: Array.from(r.modules, Boolean) };
  }
  process.stdout.write(JSON.stringify(out));
});
"""


def load_expected(name: str) -> tuple[dict, list[bool]]:
    lines = (EXPECTED / f"{name}.txt").read_text().splitlines()
    # `;` not `#`: a `#` is a dark module, so it cannot also mark a comment.
    header = [ln for ln in lines if ln.startswith(";")]
    rows = [ln for ln in lines if ln and not ln.startswith(";")]
    meta = {}
    for ln in header:
        for key in ("size", "version", "ecc"):
            if f"{key}=" in ln:
                meta[key] = ln.split(f"{key}=")[1].split()[0]
    flat = [ch == "#" for row in rows for ch in row]
    # A truncated fixture would otherwise fail with a confusing "N modules
    # differ" instead of saying the fixture is short: the shape is part of the
    # reference, not just its contents.
    want = int(meta.get("size", "0")) ** 2
    if len(rows) != int(meta.get("size", "0")) or len(flat) != want:
        raise SystemExit(
            f"{name}.txt: expected {meta.get('size')} rows / {want} modules, "
            f"found {len(rows)} rows / {len(flat)} modules")
    return meta, flat


def find_hikari() -> Path | None:
    """Locate a hikari checkout, mirroring how the wasip2-closure gate does it."""
    env = os.environ.get(HIKARI_ENV)
    if env:
        cand = Path(env)
        return cand.parent if cand.name == "Cargo.toml" else cand
    # <workspace>/tairitsu (or _worktree/tairitsu/<slug>) -> <workspace>/hikari
    here = HERE.resolve()
    for parent in here.parents:
        sibling = parent / "hikari"
        if (sibling / "Cargo.toml").is_file():
            return sibling
    return None


def check_wit_copy() -> bool:
    """`wit/qr.wit` must stay a copy of hikari's contract, not a fork.

    MUT:wit-drift — appending a single byte to `wit/qr.wit` makes this report
    FAIL and `verify.py` exit 1; measured by doing exactly that and re-running.
    """
    hikari = find_hikari()
    if hikari is None or not (hikari / WIT_UPSTREAM).is_file():
        why = ("no hikari checkout" if hikari is None
               else f"{hikari / WIT_UPSTREAM} not found")
        # Not a failure — a clean clone legitimately has no sibling checkout —
        # but the run must not read as full coverage, so the summary says so.
        global WIT_CHECK
        WIT_CHECK = f"skipped ({why})"
        print(f"  skip wit copy: {why} "
              f"(set {HIKARI_ENV} or place it beside this repo)")
        return True
    upstream = hikari / WIT_UPSTREAM
    if upstream.read_bytes() == WIT_COPY.read_bytes():
        print("  ok   wit/qr.wit is byte-identical to hikari's contract")
        return True
    print(f"  FAIL wit/qr.wit has drifted from {upstream}")
    print("       re-copy it; the example must track hikari, not fork it")
    return False


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--js", required=True, help="transpiled component module (jco output)")
    ap.add_argument("--node", default="node")
    args = ap.parse_args()

    cases = [[name, text, opts] for name, text, opts in CASES]
    with __import__("tempfile").NamedTemporaryFile("w", suffix=".mjs", delete=False) as fh:
        fh.write(JS_DRIVER)
        driver = fh.name

    proc = subprocess.run(
        # argv[0]=node, argv[1]=driver, argv[2]=component module, argv[3]=cases
        [args.node, driver, str(Path(args.js).resolve()), json.dumps(cases)],
        capture_output=True, text=True,
    )
    Path(driver).unlink(missing_ok=True)
    if proc.returncode != 0:
        print(proc.stdout[-2000:], file=sys.stderr)
        print(proc.stderr[-2000:], file=sys.stderr)
        return 1

    got = json.loads(proc.stdout)
    failures = 0
    if not check_wit_copy():
        failures += 1
    for name, _text, _opts in CASES:
        meta, expected = load_expected(name)
        actual = got[name]
        same_meta = (
            str(actual["size"]) == meta.get("size")
            and str(actual["version"]) == meta.get("version")
            and actual["ecc"] == meta.get("ecc")
        )
        same_modules = actual["modules"] == expected
        status = "ok  " if same_meta and same_modules else "FAIL"
        if status == "FAIL":
            failures += 1
            if not same_meta:
                print(f"  {status} {name}: metadata {actual['size']}/{actual['version']}/"
                      f"{actual['ecc']} != {meta.get('size')}/{meta.get('version')}/{meta.get('ecc')}")
            else:
                diff = sum(1 for a, b in zip(actual["modules"], expected) if a != b)
                print(f"  {status} {name}: {diff} of {len(expected)} modules differ")
        else:
            print(f"  {status} {name}: {actual['size']}x{actual['size']} v{actual['version']} "
                  f"{actual['ecc']} matches")

    # The verdict has to say what it did not check, or a clean clone reads as a
    # full pass while the contract-drift check silently did nothing.
    tail = "" if WIT_CHECK == "ran" else f"  (wit copy {WIT_CHECK})"
    print(f"\nverify: {'ok' if failures == 0 else f'{failures} failure(s)'}{tail}")
    return 0 if failures == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
