#!/usr/bin/env python3
"""Gate: the composed WIT tree must PARSE, not merely scan.

Why this gate exists: the five WIT gates (`sync`, `surface`, `ops`, `arity`,
`inventory`) all read the WIT as text — regular expressions over the declared
lines, `Function.length` over the runtime. None of them hands the tree to a
WIT parser. PR #268 shipped a parameter named `type` and another named
`func` (both WIT keywords) and every one of those gates was green, because a
regex does not know a keyword from a name. The guest crate's `wit-bindgen`
build step is what refused it, at `cargo check --target wasm32-wasip2`, three
gates too late.

What this runs: `wit-bindgen`'s own parser over `packages/web/wit/composed`
for the `browser-full` world — the same path and world the build step
generates from — through a tiny scratch crate. A keyword, a duplicate name, a
malformed type is red here with the parser's own message and line. It says
nothing about whether the ops are implemented; that is `ops`.

Usage:
    python3 scripts/check_wit_parses.py --check
    python3 scripts/check_wit_parses.py --selftest

Exit codes:
    0   the tree parses
    1   the parser refused it (the message is printed)
    2   could not run (cargo missing, scratch build failed for a reason that is not a parse)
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
COMPOSED = REPO_ROOT / "packages" / "web" / "wit" / "composed"

EXIT_OK, EXIT_FAILED, EXIT_ENV = 0, 1, 2

# The parser refuses with these words; anything else is the probe's own fault
# (an offline registry, a missing target) and must never read as a verdict.
PARSE_REFUSALS = (
    "failed to resolve directory while parsing WIT",
    "expected an identifier",
    "found keyword",
)


def parse_tree(composed: Path) -> tuple[int, str]:
    """Run wit-bindgen's parser over `composed` for the `browser-full` world."""
    if not composed.is_dir():
        return EXIT_ENV, f"no composed tree at {composed}"
    with tempfile.TemporaryDirectory(prefix="wit-parse-") as scratch:
        scratch_path = Path(scratch)
        crate = scratch_path / "probe"
        (crate / "src").mkdir(parents=True)
        # A macro-only crate: the bindings are generated in place and never
        # compiled further (no world exports, no guest), so the parser is the
        # only thing that runs.
        (crate / "src" / "lib.rs").write_text(
            "wit_bindgen::generate!({ path: \"" + str(composed) + "\", world: \"browser-full\" });\n"
        )
        (crate / "Cargo.toml").write_text(
            "[package]\nname = \"wit-parse-probe\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n"
            "[lib]\npath = \"src/lib.rs\"\n\n"
            "[dependencies]\nwit-bindgen = \"0.57\"\n"
        )
        (crate / ".cargo").mkdir()
        # `target-dir`, not `target`: the latter names a target TRIPLE.
        (crate / ".cargo" / "config.toml").write_text(
            "[build]\ntarget-dir = \"" + str(scratch_path / "target") + "\"\n"
        )
        env = {**os.environ, "CARGO_NET_OFFLINE": "true"}
        result = subprocess.run(
            ["cargo", "check", "--offline", "--quiet"],
            cwd=crate,
            capture_output=True,
            text=True,
            env=env,
        )
        if result.returncode == 0:
            return EXIT_OK, f"composed WIT parses: {composed}"
        out = result.stderr + result.stdout
        if any(mark in out for mark in PARSE_REFUSALS):
            lines = [
                line.strip()
                for line in out.splitlines()
                if "-->" in line or "expected" in line or "found keyword" in line
            ]
            return EXIT_FAILED, "the composed WIT does not parse:\n  " + "\n  ".join(lines[:6])
        return EXIT_ENV, "could not run the parser: " + out.strip()[-400:]


def selftest() -> tuple[int, str]:
    failures = []

    def expect(condition: bool, what: str) -> None:
        if not condition:
            failures.append(what)

    # The real tree parses.
    code, text = parse_tree(COMPOSED)
    expect(code == EXIT_OK, f"the composed tree as committed parses: {text[:120]}")
    # A keyword parameter is refused: copy the tree, rename one parameter to
    # `type`, and the parser must say so with the file in hand.
    with tempfile.TemporaryDirectory(prefix="wit-parse-mut-") as scratch:
        copy = Path(scratch) / "composed"
        shutil.copytree(COMPOSED, copy)
        target = copy / "_handwritten.wit"
        source = target.read_text(encoding="utf-8")
        mutated, n = re.subn(
            r"clear-color: func\(self: context-handle, red: f32",
            "clear-color: func(self: context-handle, type: f32",
            source,
            count=1,
        )
        expect(n == 1, "the mutation found clear-color's first parameter")
        target.write_text(mutated, encoding="utf-8")
        code, text = parse_tree(copy)
        expect(
            code == EXIT_FAILED and "type" in text,
            f"a keyword parameter is refused by name: {text[:120]}",
        )
    expect((EXIT_OK, EXIT_FAILED, EXIT_ENV) == (0, 1, 2), "exit codes are the documented ones")

    if failures:
        return EXIT_FAILED, "wit-parse selftest: FAILED\n  " + "\n  ".join(failures)
    return EXIT_OK, "wit-parse selftest: assertions passed"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n", 1)[0])
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--check", action="store_true", help="run the gate")
    group.add_argument("--selftest", action="store_true", help="check the checker")
    args = parser.parse_args()
    if args.selftest:
        code, text = selftest()
    else:
        code, text = parse_tree(COMPOSED)
    print(text)
    if code != EXIT_OK:
        return EXIT_FAILED if code == EXIT_FAILED else EXIT_ENV
    return EXIT_OK


if __name__ == "__main__":
    sys.exit(main())