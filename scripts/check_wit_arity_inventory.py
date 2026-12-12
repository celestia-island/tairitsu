#!/usr/bin/env python3
"""Inventory pin for the arity gates controls, by MUTATION-OBSERVATION.

WHY THIS OBSERVES RATHER THAN READS
===================================
Every earlier revision had the control file WRITE its evidence somewhere (a count, a method
sequence, a per-control tally) and this script read it. All of those were bypassable, and the
reason is structural: the writer is the thing under test, so it can write whatever the pin
wants to see - a control that asserts nothing could push the expected method names onto the
list (measured). No amount of extra checks inside the file fixes that.

What the driver observes - and the file cannot fabricate - is the runner verdict on the
UNMUTATED tree: every listed control must pass there, and a control that stopped doing work
still has to be a real control. The suppressed-run verdict is a different matter: the
suppression switch is a boolean the file reads, so a control carrying an explicit
`if (SUPPRESS_MUTATIONS) assert.fail(...)` line passes both arms (measured). What this pin
buys is that a control which does NOT contain such a line cannot be silently gutted; the
forgery that remains is an explicit, diff-visible statement in a control body, which is code
review work rather than a pin work.

WHAT IS RUN, PER CONTROL
=========================
  1. the whole suite, normally: every listed control must pass, and the set of names the
     runner reports must equal the manifest in both directions (so an undeclared control is
     caught too).
  2. for every control that carries a mutation id: the SAME control with
     `TAIRITSU_ARITY_SUPPRESS_MUTATIONS=1`. The fixture is then built WITHOUT the mutation, so
     a working control fails its own "the gate must be RED" assertion. The runner reports
     `not ok`, and this script reads that from the report - not from any file the control
     file wrote.

A control whose assertions were deleted cannot go red under suppression, so it is caught. A
mutation that no longer lands is caught by the same arm, which is exactly the property the pin
should have: it pins that the mutation is real.

WHAT THIS CANNOT SEE (stated, not papered over)
==============================================
  * the ARGUMENTS of an assertion. A control that still goes red for the wrong reason passes
    this arm. The argument-level pin is the control itself: it fails on its own verdict.
  * four controls apply a harmless mutation (an extra WIT comment or generic shape) and
    assert only that the unmutated tree STAYS GREEN. They carry no red arm, so a gutted
    body is invisible to this pin - they are pinned only by passing. Marked `stay-green`
    in the manifest and counted in the summary; adding a red arm would change what those
    controls mean and is out of scope.
  * one control applies NO mutation at all (an empty mutator); it asserts the untouched
    fixture is green. Marked `baseline`, counted separately so it is not confused with the
    stay-green group.
  * a control that contains its own `if (SUPPRESS_MUTATIONS) fail` - even one whose mutation
    is harmless - satisfies both arms: this pin cannot distinguish a real observation from a
    conditional the control writes for itself. What it does buy: removing a verdict WITHOUT
    such a line is caught, and that line is visible in any diff. Any pin can be defeated by
    code aimed at it; this one makes the aim explicit.
  * the suppression switch is honoured by BOTH fixture runners. It used to be honoured
    only by runGateAgainst, so an ops-gate control applied its mutation in both rounds and
    the suppressed round went red on a DIFFERENT assertion (the arity one) - measured, and
    fixed. A NEW runner that forgets the switch would reintroduce that silently; the
    summary counts the classes so an extra stay-green/baseline row is visible.
  * a control that deliberately reds when the suppression switch is set: it passes both arms,
    because the switch is a value the control file reads. Such a line is an explicit,
    diff-visible statement rather than a silent hole - a control WITHOUT that line cannot be
    gutted unnoticed, and that is the guarantee this pin provides.

Usage:
    python3 scripts/check_wit_arity_inventory.py --check   # observe every control
    python3 scripts/check_wit_arity_inventory.py --list    # print the manifest rows
"""
from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
PACKAGE_DIR = REPO_ROOT / "packages" / "browser-glue"
TEST_FILE = "test/wit-arity.test.ts"
NODE = os.environ.get("TAIRITSU_NODE", "node")
NODE_TIMEOUT_SECONDS = 600
SUPPRESS_ENV = "TAIRITSU_ARITY_SUPPRESS_MUTATIONS"
#: Manifest value for a control that APPLIES a mutation but asserts only that the
#: unmutated tree stays green. It has no red arm, so it is listed rather than faked.
STAY_GREEN = "stay-green"
#: Manifest value for a control whose "mutation" is EMPTY (it applies nothing and asserts the
#: unmutated fixture is green). It is neither behavioural nor a red arm.
BASELINE = "baseline"

#: One entry per control: (control name, the mutation id it pins, or None).
#:
#: HOW TO UPDATE: add or change a control, run --list, and paste the output here. A mismatch
#: is the point of the check, so the edit shows up in review.
CONTROLS: tuple[tuple[str, str | None], ...] = (
    ("check_wit_arity.py: green on the tree as it stands, and it says what it compared", None),
    ("check_wit_arity.py: the gate reuses the ops gate's registry reader (no second copy)", None),
    ("check_wit_arity.py: the implementation side is measured, never read from source", None),
    ("check_wit_arity.py: the fixture is GREEN before any mutation (no vacuous pass)", BASELINE),
    ("check_wit_arity.py: a 3-ary removeEventListener turns the gate RED (the real incident)", "remove-event-listener-3-ary"),
    ("check_wit_arity.py: Function.length, not source text, decides (a default parameter)", "default-parameter-counted-as-present"),
    ("check_wit_arity.py: an interface dropped from the table is RED, not silently skipped", "table-entry-dropped"),
    ("check_wit_arity.py: deleting a load-bearing allowance turns the gate RED", "allowance-deleted"),
    ("check_wit_arity.py: an allowance pointing the WRONG WAY turns the gate RED", "allowance-direction-inverted"),
    ("check_wit_arity.py: an allowance that has gone STALE turns the gate RED", "allowance-stale-backfill"),
    ("check_wit_arity.py: an allowance for an unimplemented op turns the gate RED", "allowance-stale-unimplemented"),
    ("check_wit_arity.py: an allowance for a func the WIT no longer declares turns the gate RED", "allowance-stale-undeclared"),
    ("check_wit_arity.py: the compared-op count is an EQUALITY, not a floor", "compared-count-is-a-floor"),
    ("check_wit_arity.py: the allowance count is pinned too", "allowance-count-unpinned"),
    ("check_wit_arity.py: an allowance reason is a record, not a placeholder", "allowance-reason-placeholder"),
    ("check_wit_arity.py: a closing paren inside a block comment is not counted", "stay-green"),
    ("check_wit_arity.py: a comma inside a line comment is not a separator", "stay-green"),
    ("check_wit_arity.py: a nested generic type is ONE parameter", "stay-green"),
    ("check_wit_arity.py: --selftest pins the counter, and --check runs it first", None),
    ("check_wit_arity.py: a broken counter turns --check RED before it measures the tree", "counter-off-by-one"),
    ("check_wit_arity.py: an unparseable parameter list fails CLOSED and names the func", "wit-unparseable-guessed"),
    ("check_wit_arity.py: a func-set disagreement with the ops gate is RED, not a silent shrink", "func-set-disagreement"),
    ("check_wit_arity.py: a DUPLICATE interface block is RED, never first-wins", "duplicate-interface-first-wins"),
    ("check_wit_arity.py: an adapter exported under the KEBAB name is RED and NAMED", "kebab-export-unresolved"),
    ("check_wit_arity.py: an allowance on a wired-but-undeclared interface is STALE", "stale-allowance-wired-undeclared"),
    ("check_wit_arity.py: --check is RED when the self-test did not run", "selftest-skipped"),
    ("check_wit_arity.py: the gate READS no runtime source, measured not asserted", None),
    ("check_wit_arity.py: a PLANTED source read turns --check RED", "planted-source-read"),
    ("check_wit_arity.py: --list-compared prints the pin's number, not every declared op", None),
    ("check_wit_arity.py: a column-0 brace comment keeps the func after it in the world", "column-0-brace-truncates-body"),
    ("check_wit_arity.py: disabling the comment stripper turns --check RED via its own shapes", "stripper-disabled"),
    ("check_wit_ops.py: its OWN reader refuses a duplicate block, and the refusal is the pin", "ops-gate-duplicate-first-wins"),
    ("column-0 brace comment hiding an UNIMPLEMENTED op: ops gate RED and names it, arity count holds", "column-0-brace-hides-unimplemented-op"),
    ("check_wit_arity.py: the audit phase is MEASURED from the call stack, not relabelable", "stay-green"),
    ("check_wit_arity.py: a read at the measurement point is attributed to MEASURE, not wiring", "audit-phase-relabel-plus-read"),
    ("check_wit_arity.py: no module-global phase exists for the audit to consult", None),
    ("check_wit_arity.py: a SECOND read of the wiring table is caught (occurrences, not a set)", "audit-same-phase-duplicate-read"),
    ("check_wit_arity.py: the audit records ONE entry per read (no hook double-counting)", None),
    ("check_wit_arity.py: TWO reads of the wiring table in the SAME phase are RED", "audit-same-phase-duplicate-read-in-wiring"),
)


class InventoryError(RuntimeError):
    """The suite could not be run or its report could not be read."""


def run_once(pattern: str, suppress: bool) -> tuple[list[str], list[str]]:
    """(passing names, failing names) for one runner invocation."""
    environment = dict(os.environ)
    environment.pop(SUPPRESS_ENV, None)
    if suppress:
        environment[SUPPRESS_ENV] = "1"
    try:
        completed = subprocess.run(
            [
                NODE,
                "--experimental-strip-types",
                "--test",
                "--test-reporter=tap",
                f"--test-name-pattern={pattern}",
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
        raise InventoryError(f"a run did not finish within {NODE_TIMEOUT_SECONDS}s") from error
    skipped = re.findall(r"(?m)^ok \d+ - (.+?) # SKIP", completed.stdout)
    passed = [
        name for name in re.findall(r"(?m)^ok \d+ - (.+?)\s*$", completed.stdout) if name not in skipped
    ]
    failed = re.findall(r"(?m)^not ok \d+ - (.+?)\s*$", completed.stdout)
    # The runner reports the FILE itself as a subtest; it is not a control.
    file_entry = re.escape(TEST_FILE)
    passed = [name for name in passed if not re.fullmatch(file_entry, name)]
    failed = [name for name in failed if not re.fullmatch(file_entry, name)]
    return passed, failed


def inventory_problems() -> tuple[list[str], str]:
    problems: list[str] = []
    # 1. The whole suite, normally: every listed control passes and nothing undeclared runs.
    passed, failed = run_once(".*", suppress=False)
    if failed:
        problems.append(f"{len(failed)} control(s) FAILED: {failed}")
    manifest = [name for name, _mutation in CONTROLS]
    reported = set(passed)
    declared = set(manifest)
    undeclared = sorted(reported - declared)
    missing = sorted(declared - reported)
    if len(declared) != len(manifest):
        problems.append("the manifest lists a control name twice")
    if undeclared:
        problems.append(f"{len(undeclared)} control(s) ran without being in the manifest: {undeclared}")
    if missing:
        problems.append(f"{len(missing)} control(s) in the manifest did not run or did not pass: {missing}")
    if len(passed) != len(manifest):
        problems.append(
            f"the runner reported {len(passed)} passing controls, the manifest lists {len(manifest)}"
        )
    # 2. Mutation observation: with the mutation suppressed, the control must go RED.
    observed = 0
    stay_green = 0
    baseline = 0
    for name, mutation in CONTROLS:
        if mutation is None:
            # Structural: asserts a static property, no mutation to observe.
            continue
        if mutation == BASELINE:
            # Applies an EMPTY mutation: it asserts the untouched fixture is green.
            baseline += 1
            continue
        if mutation == STAY_GREEN:
            # Applies a harmless mutation and asserts only that the unmutated tree stays
            # green. No red arm, so a gutted body is invisible here; pinned only by
            # passing. Counted and reported rather than hidden.
            stay_green += 1
            continue
        observed += 1
        still_passed, went_red = run_once(re.escape(name), suppress=True)
        if name in went_red:
            continue
        if name in still_passed:
            problems.append(
                f"control {name!r} did not go RED under its own mutation {mutation!r}: with"
                " the mutation suppressed it still passed, so its assertions no longer check"
                " what the mutation changes"
            )
            continue
        problems.append(
            f"control {name!r} neither passed nor failed with the mutation suppressed"
            f" (passed={still_passed}, failed={went_red})"
        )
    summary = (
        f"{len(passed)} controls passed unmutated, {observed} went RED with their mutation"
        f" suppressed, {stay_green} apply a harmless mutation but assert stay-green,"
        f" {baseline} apply no mutation at all,"
        f" {len(manifest)} manifest rows"
    )
    return problems, summary


def list_manifest() -> int:
    """Print the manifest rows for the runner-declared controls, keeping known mutation ids."""
    known = dict(CONTROLS)
    passed, failed = run_once(".*", suppress=False)
    for name in passed:
        escaped = name.replace(chr(92), chr(92) * 2).replace(chr(34), chr(92) + chr(34))
        mutation = known.get(name)
        if mutation is None:
            print("    (" + chr(34) + escaped + chr(34) + ", None),")
        else:
            print("    (" + chr(34) + escaped + chr(34) + ", " + chr(34) + mutation + chr(34) + "),")
    for name in failed:
        print(f"# FAILED: {name}", file=sys.stderr)
    return 0 if not failed else 1


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--check", action="store_true", help="observe every control and compare")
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
