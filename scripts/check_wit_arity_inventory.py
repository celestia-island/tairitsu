#!/usr/bin/env python3
"""Inventory pin for the arity gate's controls, derived from RUNNING them.

WHY THIS RUNS THE SUITE INSTEAD OF READING IT
=============================================
Two earlier revisions tried to pin the control file from text, and both were measured to be
bypassable on this very file:

  1. counting `test(` and `assert.` occurrences with a line-oriented scan — a control's whole
     body, including its three assertions, was moved inside a column-0 block comment and the
     count did not move, because the commented lines still LOOK like code;
  2. anchoring on a line's first token — same defect: a block comment's interior lines have
     no `//` or `*` prefix, and a multi-line template literal produces lines that look like
     code too.

The general lesson is the one this PR already applies to the arity gate itself: do not infer
a fact from source text when the fact can be MEASURED. So this script runs the suite and
takes two numbers from the run:

  * which controls PASSED — the names in the TAP report. A control that never runs is not
    in the report, whatever the file says about it;
  * how many assertions actually RAN — the test file wraps node:assert and writes the count
    to the sidecar file this script names in TAIRITSU_ARITY_ASSERT_LOG. Text in a comment or
    a template literal is not an execution, so it cannot inflate the count, and moving code
    into a comment cannot keep it up.

The manifest below is the fixed point and lives OUTSIDE the control file, so gutting that
file cannot turn this check green (the control file cannot edit its own pin).

WHAT THIS CANNOT SEE (stated, not papered over)
==============================================
  * an assertion whose ARGUMENTS were weakened while the control still runs and still
    passes. The runtime count catches removed/never-executed assertions, not a changed one.
    Behaviour is pinned by the controls themselves: each drives the gate and requires a
    specific verdict, so a weakened assertion usually turns some control red on its own.
  * a control rewritten to assert the same number of times without exercising the gate.
    Same answer: the control's own verdict is the behavioural pin.

Usage:
    python3 scripts/check_wit_arity_inventory.py --check   # run the suite and compare
    python3 scripts/check_wit_arity_inventory.py --list    # print the manifest rows to paste
"""
from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
PACKAGE_DIR = REPO_ROOT / "packages" / "browser-glue"
TEST_FILE = "test/wit-arity.test.ts"
NODE = os.environ.get("TAIRITSU_NODE", "node")
NODE_TIMEOUT_SECONDS = 900

#: The controls that must RUN AND PASS, in the order the runner reports them.
#:
#: HOW TO UPDATE: add or change a control, then run
#: `python3 scripts/check_wit_arity_inventory.py --list` and paste the output here. A mismatch
#: is the point of the check, so the edit shows up in review.
CONTROLS: tuple[str, ...] = (
    "check_wit_arity.py: green on the tree as it stands, and it says what it compared",
    "check_wit_arity.py: the gate reuses the ops gate's registry reader (no second copy)",
    "check_wit_arity.py: the implementation side is measured, never read from source",
    "check_wit_arity.py: the fixture is GREEN before any mutation (no vacuous pass)",
    "check_wit_arity.py: a 3-ary removeEventListener turns the gate RED (the real incident)",
    "check_wit_arity.py: Function.length, not source text, decides (a default parameter)",
    "check_wit_arity.py: an interface dropped from the table is RED, not silently skipped",
    "check_wit_arity.py: deleting a load-bearing allowance turns the gate RED",
    "check_wit_arity.py: an allowance pointing the WRONG WAY turns the gate RED",
    "check_wit_arity.py: an allowance that has gone STALE turns the gate RED",
    "check_wit_arity.py: an allowance for an unimplemented op turns the gate RED",
    "check_wit_arity.py: an allowance for a func the WIT no longer declares turns the gate RED",
    "check_wit_arity.py: the compared-op count is an EQUALITY, not a floor",
    "check_wit_arity.py: the allowance count is pinned too",
    "check_wit_arity.py: an allowance reason is a record, not a placeholder",
    "check_wit_arity.py: a closing paren inside a block comment is not counted",
    "check_wit_arity.py: a comma inside a line comment is not a separator",
    "check_wit_arity.py: a nested generic type is ONE parameter",
    "check_wit_arity.py: --selftest pins the counter, and --check runs it first",
    "check_wit_arity.py: a broken counter turns --check RED before it measures the tree",
    "check_wit_arity.py: an unparseable parameter list fails CLOSED and names the func",
    "check_wit_arity.py: a func-set disagreement with the ops gate is RED, not a silent shrink",
    "check_wit_arity.py: a DUPLICATE interface block is RED, never first-wins",
    "check_wit_arity.py: an adapter exported under the KEBAB name is RED and NAMED",
    "check_wit_arity.py: an allowance on a wired-but-undeclared interface is STALE",
    "check_wit_arity.py: --check is RED when the self-test did not run",
    "check_wit_arity.py: the gate READS no runtime source, measured not asserted",
    "check_wit_arity.py: a PLANTED source read turns --check RED",
    "check_wit_arity.py: --list-compared prints the pin's number, not every declared op",
    "check_wit_arity.py: a column-0 brace comment keeps the func after it in the world",
    "check_wit_arity.py: disabling the comment stripper turns --check RED via its own shapes",
    "check_wit_ops.py: its OWN reader refuses a duplicate block, and the refusal is the pin",
    "column-0 brace comment hiding an UNIMPLEMENTED op: ops gate RED and names it, arity count holds",
    "check_wit_arity.py: the audit phase is MEASURED from the call stack, not relabelable",
    "check_wit_arity.py: a read at the measurement point is attributed to MEASURE, not wiring",
    "check_wit_arity.py: no module-global phase exists for the audit to consult",
    "check_wit_arity.py: a SECOND read of the wiring table is caught (occurrences, not a set)",
    "check_wit_arity.py: the audit records ONE entry per read (no hook double-counting)",
    "check_wit_arity.py: TWO reads of the wiring table in the SAME phase are RED",
)

#: Assertions that must EXECUTE across the whole run. Derived from a green run (`--list`
#: prints it); it is a runtime count, so it moves when an assertion stops running.
EXPECTED_ASSERTIONS = 164


class InventoryError(RuntimeError):
    """The suite could not be run or its report could not be read."""


def probe() -> tuple[list[str], list[str], int]:
    """(passed names, failed names, assertions executed) from one real run."""
    with tempfile.TemporaryDirectory(prefix="tairitsu-arity-inventory-") as scratch:
        sidecar = Path(scratch) / "assertions.json"
        environment = dict(os.environ)
        environment["TAIRITSU_ARITY_ASSERT_LOG"] = str(sidecar)
        try:
            completed = subprocess.run(
                [
                    NODE,
                    "--experimental-strip-types",
                    "--test",
                    "--test-reporter=tap",
                    TEST_FILE,
                ],
                cwd=str(PACKAGE_DIR),
                capture_output=True,
                text=True,
                env=environment,
                timeout=NODE_TIMEOUT_SECONDS,
            )
        except FileNotFoundError as error:
            raise InventoryError(f"could not run {NODE!r}: {error}") from error
        except subprocess.TimeoutExpired as error:
            raise InventoryError(
                f"the suite did not finish within {NODE_TIMEOUT_SECONDS}s"
            ) from error
        passed = re.findall(r"(?m)^ok \d+ - (.+)$", completed.stdout)
        failed = re.findall(r"(?m)^not ok \d+ - (.+)$", completed.stdout)
        if not sidecar.is_file():
            raise InventoryError(
                "the run produced no assertion sidecar; the control file must install the"
                " runtime counter (see its instrumentation block) or this pin measures nothing."
                f" runner rc={completed.returncode}, stderr head={completed.stderr.strip()[:400]!r}"
            )
        try:
            executed = int(json.loads(sidecar.read_text(encoding="utf-8"))["assertions"])
        except (json.JSONDecodeError, KeyError, TypeError, ValueError) as error:
            raise InventoryError(f"the assertion sidecar is unreadable: {error}") from error
        if completed.returncode != 0 and not failed:
            raise InventoryError(
                f"the suite failed (rc={completed.returncode}) without a `not ok` block; the"
                f" runner output is not a TAP report this script can read."
                f" stderr head={completed.stderr.strip()[:400]!r}"
            )
        return passed, failed, executed


def inventory_problems() -> tuple[list[str], str]:
    passed, failed, executed = probe()
    problems: list[str] = []
    if failed:
        problems.append(f"{len(failed)} control(s) FAILED: {failed}")
    # (a) the set of controls that ran and passed must equal the manifest, both ways: a
    #     control that disappeared never runs, and a manifest row nobody runs is an orphan.
    passed_set = set(passed)
    manifest_set = set(CONTROLS)
    missing = sorted(manifest_set - passed_set)
    extra = sorted(passed_set - manifest_set)
    if missing:
        problems.append(
            f"{len(missing)} control(s) in the manifest did not run or did not pass: {missing}"
        )
    if extra:
        problems.append(
            f"{len(extra)} control(s) ran without being in the manifest: {extra}"
        )
    # (b) counts, so a duplicated name cannot hide a missing one.
    if len(passed) != len(CONTROLS):
        problems.append(
            f"the run reported {len(passed)} passing controls, the manifest lists "
            f"{len(CONTROLS)}"
        )
    if len(set(CONTROLS)) != len(CONTROLS):
        problems.append("the manifest lists a control name twice")
    # (c) the runtime assertion count: the number of assertions that EXECUTED.
    if executed != EXPECTED_ASSERTIONS:
        problems.append(
            f"{executed} assertions executed, expected {EXPECTED_ASSERTIONS}. A control whose"
            " body stopped executing (moved into a comment or a template literal) keeps its"
            " name in the report but drops this number"
        )
    summary = (
        f"{len(passed)} controls ran and passed, {executed} assertions executed, "
        f"{len(passed_set)} distinct names"
    )
    return problems, summary


def list_manifest() -> int:
    """Print the manifest rows exactly as they should be pasted above."""
    try:
        passed, failed, executed = probe()
    except InventoryError as error:
        print(f"WIT arity inventory failed: {error}", file=sys.stderr)
        return 1
    for name in passed:
        print(f'    "{name}",')
    print(f"# EXPECTED_ASSERTIONS = {executed}", file=sys.stderr)
    if failed:
        print(f"# {len(failed)} FAILED: {failed}", file=sys.stderr)
        return 1
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--check", action="store_true", help="run the suite and compare")
    group.add_argument("--list", action="store_true", help="print the manifest rows")
    args = parser.parse_args()
    if args.list:
        return list_manifest()
    try:
        problems, summary = inventory_problems()
    except InventoryError as error:
        print(f"WIT arity inventory failed: {error}", file=sys.stderr)
        return 1
    if problems:
        print("WIT arity inventory failed:", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        return 1
    print(f"WIT arity inventory OK: {summary}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
