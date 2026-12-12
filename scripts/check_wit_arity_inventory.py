#!/usr/bin/env python3
"""Inventory pin for the arity gates controls, derived from RUNNING them.

WHY THIS RUNS THE SUITE INSTEAD OF READING IT
=============================================
Two earlier revisions pinned this from source text, and both were measured to be bypassable
on this very file: a controls whole body moved inside a column-0 block comment, or into a
multi-line template literal, still LOOKS like code to a line scan while nothing executes.
The lesson is the one this PR applies to the arity gate itself: do not infer a fact from
source text when the fact can be measured. So this script runs the suite and takes three
things from the run:

  * which controls PASSED - the names in the TAP report;
  * which ASSERTION each control made, in order - the test file tags every assert call with
    the name of the control that is running (see its instrumentation block) and writes the
    tally to the sidecar named by TAIRITSU_ARITY_ASSERT_LOG;
  * how many assertions ran in total.

The per-control METHOD SEQUENCE is the load-bearing part. A total alone measures only how
many assertions ran: a control could lose its two verdict assertions while another control
gained two dummies and the total would not move (measured). Pinning the sequence per control
catches that, and also an in-place swap such as `assert.equal(rc, 1)` -> `assert.ok(true)`,
because the method name changes.

The manifest below is the fixed point and lives OUTSIDE the control file, so gutting that
file cannot turn this check green (it cannot edit its own pin).

WHAT THIS CANNOT SEE (stated, not papered over)
==============================================
  * the ARGUMENTS of an assertion. `assert.equal(rc, 0, ...)` narrowed to
    `assert.equal(rc, 1, ...)`, or an exact regex widened into a loose one, keeps the method
    and the count: measured, the total stayed at 164 and this check read green. What catches
    that class is the gate itself drifting - a control then fails on its own verdict.
  * a boolean-valued assertion. `assert.ok(x)` and `assert.ok(true)` are the SAME call with
    the same first argument at run time, so "reject literal booleans" cannot be implemented
    on values alone (26 legitimate calls in this file take a boolean first argument). The
    calls are recorded in the sidecar and counted, not judged.
  * the order of assertions ACROSS controls is not pinned; only within each control.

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

#: One entry per control, IN TAP ORDER: (control name, assertion methods it made, in order).
#:
#: HOW TO UPDATE: change a control, then run
#: `python3 scripts/check_wit_arity_inventory.py --list` and paste the output here. A mismatch
#: is the point of the check, so the edit shows up in review.
CONTROLS: tuple[tuple[str, tuple[str, ...]], ...] = (
    ("check_wit_arity.py: green on the tree as it stands, and it says what it compared", ("equal", "match", "match")),
    ("check_wit_arity.py: the gate reuses the ops gate's registry reader (no second copy)", ("match", "doesNotMatch")),
    ("check_wit_arity.py: the implementation side is measured, never read from source", ("match", "match", "doesNotMatch")),
    ("check_wit_arity.py: the fixture is GREEN before any mutation (no vacuous pass)", ("equal", "match")),
    ("check_wit_arity.py: a 3-ary removeEventListener turns the gate RED (the real incident)", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: Function.length, not source text, decides (a default parameter)", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: an interface dropped from the table is RED, not silently skipped", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: deleting a load-bearing allowance turns the gate RED", ("equal", "match", "match")),
    ("check_wit_arity.py: an allowance pointing the WRONG WAY turns the gate RED", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: an allowance that has gone STALE turns the gate RED", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: an allowance for an unimplemented op turns the gate RED", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: an allowance for a func the WIT no longer declares turns the gate RED", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: the compared-op count is an EQUALITY, not a floor", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: the allowance count is pinned too", ("equal", "match")),
    ("check_wit_arity.py: an allowance reason is a record, not a placeholder", ("equal", "match")),
    ("check_wit_arity.py: a closing paren inside a block comment is not counted", ("equal", "ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: a comma inside a line comment is not a separator", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: a nested generic type is ONE parameter", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: --selftest pins the counter, and --check runs it first", ("match", "equal", "match")),
    ("check_wit_arity.py: a broken counter turns --check RED before it measures the tree", ("ok", "notEqual", "equal", "match", "match")),
    ("check_wit_arity.py: an unparseable parameter list fails CLOSED and names the func", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: a func-set disagreement with the ops gate is RED, not a silent shrink", ("ok", "notEqual", "equal", "match", "match")),
    ("check_wit_arity.py: a DUPLICATE interface block is RED, never first-wins", ("notEqual", "equal", "match")),
    ("check_wit_arity.py: an adapter exported under the KEBAB name is RED and NAMED", ("ok", "notEqual", "equal", "match", "match")),
    ("check_wit_arity.py: an allowance on a wired-but-undeclared interface is STALE", ("equal", "match")),
    ("check_wit_arity.py: --check is RED when the self-test did not run", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: the gate READS no runtime source, measured not asserted", ("equal", "deepEqual", "match", "equal")),
    ("check_wit_arity.py: a PLANTED source read turns --check RED", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: --list-compared prints the pin's number, not every declared op", ("equal", "equal", "equal")),
    ("check_wit_arity.py: a column-0 brace comment keeps the func after it in the world", ("equal", "equal", "ok", "notEqual", "match")),
    ("check_wit_arity.py: disabling the comment stripper turns --check RED via its own shapes", ("ok", "notEqual", "equal", "match", "match", "match")),
    ("check_wit_ops.py: its OWN reader refuses a duplicate block, and the refusal is the pin", ("equal", "match", "notEqual", "notEqual", "equal", "match", "notEqual", "notEqual", "notEqual", "ok", "equal", "match", "doesNotMatch")),
    ("column-0 brace comment hiding an UNIMPLEMENTED op: ops gate RED and names it, arity count holds", ("ok", "notEqual", "equal", "match", "ok", "notEqual", "match", "match")),
    ("check_wit_arity.py: the audit phase is MEASURED from the call stack, not relabelable", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: a read at the measurement point is attributed to MEASURE, not wiring", ("ok", "notEqual", "equal", "match", "match")),
    ("check_wit_arity.py: no module-global phase exists for the audit to consult", ("doesNotMatch", "match", "match", "match", "doesNotMatch")),
    ("check_wit_arity.py: a SECOND read of the wiring table is caught (occurrences, not a set)", ("ok", "notEqual", "equal", "match")),
    ("check_wit_arity.py: the audit records ONE entry per read (no hook double-counting)", ("equal", "equal", "doesNotMatch", "match", "match")),
    ("check_wit_arity.py: TWO reads of the wiring table in the SAME phase are RED", ("ok", "notEqual", "equal", "match", "match")),
)

#: Assertions that must execute across the whole run; kept so a change in a HELPER (whose
#: calls are not attributed to a control) is still visible.
EXPECTED_ASSERTIONS = 164


class InventoryError(RuntimeError):
    """The suite could not be run or its report could not be read."""


def probe():
    """(passed, failed, per-control methods, total assertions, boolean-first calls)."""
    with tempfile.TemporaryDirectory(prefix="tairitsu-arity-inventory-") as scratch:
        sidecar = Path(scratch) / "assertions.json"
        environment = dict(os.environ)
        environment["TAIRITSU_ARITY_ASSERT_LOG"] = str(sidecar)
        try:
            completed = subprocess.run(
                [NODE, "--experimental-strip-types", "--test", "--test-reporter=tap", TEST_FILE],
                cwd=str(PACKAGE_DIR),
                capture_output=True,
                text=True,
                env=environment,
                timeout=NODE_TIMEOUT_SECONDS,
            )
        except FileNotFoundError as error:
            raise InventoryError(f"could not run {NODE!r}: {error}") from error
        except subprocess.TimeoutExpired as error:
            raise InventoryError(f"the suite did not finish within {NODE_TIMEOUT_SECONDS}s") from error
        passed = re.findall(r"(?m)^ok \d+ - (.+)$", completed.stdout)
        failed = re.findall(r"(?m)^not ok \d+ - (.+)$", completed.stdout)
        if not sidecar.is_file():
            raise InventoryError(
                "the run produced no assertion sidecar; the control file must keep its"
                " instrumentation block or this pin measures nothing."
                f" runner rc={completed.returncode}, stderr head={completed.stderr.strip()[:400]!r}"
            )
        try:
            payload = json.loads(sidecar.read_text(encoding="utf-8"))
            per_control = {
                str(name): [str(method) for method in methods]
                for name, methods in payload["perControl"].items()
            }
            executed = int(payload["assertions"])
            boolean_calls = list(payload.get("booleanCalls", []))
        except (json.JSONDecodeError, KeyError, TypeError, ValueError) as error:
            raise InventoryError(f"the assertion sidecar is unreadable: {error}") from error
        if completed.returncode != 0 and not failed:
            raise InventoryError(
                f"the suite failed (rc={completed.returncode}) without a `not ok` block; the"
                " runner output is not a TAP report this script can read."
                f" stderr head={completed.stderr.strip()[:400]!r}"
            )
        return passed, failed, per_control, executed, boolean_calls


def inventory_problems():
    passed, failed, per_control, executed, boolean_calls = probe()
    problems = []
    if failed:
        problems.append(f"{len(failed)} control(s) FAILED: {failed}")
    manifest = dict(CONTROLS)
    if len(manifest) != len(CONTROLS):
        problems.append("the manifest lists a control name twice")
    passed_set = set(passed)
    manifest_set = set(manifest)
    missing = sorted(manifest_set - passed_set)
    extra = sorted(passed_set - manifest_set)
    if missing:
        problems.append(f"{len(missing)} control(s) in the manifest did not run or did not pass: {missing}")
    if extra:
        problems.append(f"{len(extra)} control(s) ran without being in the manifest: {extra}")
    if len(passed) != len(manifest):
        problems.append(f"the run reported {len(passed)} passing controls, the manifest lists {len(manifest)}")
    for name, expected in CONTROLS:
        actual = per_control.get(name)
        if actual is None:
            continue
        if actual != list(expected):
            problems.append(
                f"control {name!r} made {actual}, expected {list(expected)}. A control that"
                " lost a verdict assertion - or swapped one for a different method - shows up"
                " here even when the run still passes and the total is made up elsewhere"
            )
    if executed != EXPECTED_ASSERTIONS:
        problems.append(
            f"{executed} assertions executed, expected {EXPECTED_ASSERTIONS}; helpers count"
            " here too, so an assertion dropped outside a control is visible"
        )
    summary = (
        f"{len(passed)} controls ran and passed, {executed} assertions executed,"
        f" {len(passed_set)} distinct names, {len(boolean_calls)} boolean-first calls recorded"
    )
    return problems, summary


def list_manifest():
    """Print the manifest rows exactly as they should be pasted above."""
    try:
        passed, failed, per_control, executed, _boolean = probe()
    except InventoryError as error:
        print(f"WIT arity inventory failed: {error}", file=sys.stderr)
        return 1
    for name in passed:
        methods = per_control.get(name, [])
        rendered = ", ".join(chr(34) + method + chr(34) for method in methods)
        escaped = name.replace(chr(92), chr(92) * 2).replace(chr(34), chr(92) + chr(34))
        print("    (" + chr(34) + escaped + chr(34) + ", (" + rendered + ")),")
    print(f"# EXPECTED_ASSERTIONS = {executed}", file=sys.stderr)
    if failed:
        print(f"# {len(failed)} FAILED: {failed}", file=sys.stderr)
        return 1
    return 0


def main():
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
