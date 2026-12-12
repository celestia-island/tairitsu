#!/usr/bin/env python3
"""Inventory pin for the arity gates controls, derived from RUNNING them.

WHY THIS RUNS THE SUITE INSTEAD OF READING IT
=============================================
Two earlier revisions pinned this from source text, and both were measured to be bypassable
on this very file: a controls whole body moved inside a column-0 block comment, or into a
multi-line template literal, still LOOKS like code to a line scan while nothing executes.
Do not infer a fact from source text when the fact can be measured.

WHY ATTRIBUTION IS OWNED BY THIS SCRIPT
=======================================
An earlier runtime revision recorded (control name, assertion) pairs from inside the control
file, using a module-level "current control" variable. That was measured to be FORGEABLE: a
control could set the variable to another controls name and replay that controls expected
sequence while making no real assertions of its own, and the pin read green. The manifest
lives outside the file, but the MEASUREMENT lived inside it, so the file could rewrite the
measurement instead of the manifest.

So the control file now records ONE flat list of assertion method names and nothing else: no
names, no current-control state. This script owns attribution by construction - it runs each
control in its own process with `--test-name-pattern`, so the only assertions in that process
after the module-scope prefix are the controls own. A control cannot relabel another
controls assertions because no label exists anywhere in the file.

WHAT IS MEASURED, PER CONTROL
=============================
  1. a BASELINE run whose pattern matches nothing: the assertions executed at module scope
     (import-time work). They are a prefix of every later run, and are subtracted, so padding
     a control with module-scope assertions cannot help it.
  2. one run per manifest control: the TAP block must show that control passing, and the
     sidecars sequence after the baseline prefix must equal the expected sequence.

WHAT THIS CANNOT SEE (stated, not papered over)
==============================================
  * the ARGUMENTS of an assertion. `assert.equal(rc, 0, ...)` narrowed to `assert.equal(rc, 1,
    ...)`, or an exact regex widened into a loose one, keeps the method and the count:
    measured, this check stayed green. What catches that class is the gate itself drifting -
    a control then fails on its own verdict.
  * a boolean-valued assertion. `assert.ok(x)` and `assert.ok(true)` are the same call with the
    same first argument at run time, so "reject literal booleans" cannot be implemented on
    values alone. The method sequence still moves when one replaces a different method.
  * assertion ORDER across controls: each controls own sequence is pinned, but the order of
    the controls themselves is the TAP order, which is the file order.

Usage:
    python3 scripts/check_wit_arity_inventory.py --check   # run every control and compare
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
NODE_TIMEOUT_SECONDS = 600
#: A pattern that matches no control; the baseline run uses it to measure module-scope work.
NO_CONTROL = "__tairitsu_inventory_matches_no_control__"

#: One entry per control, IN FILE ORDER: (control name, assertion methods it made, in order).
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


class InventoryError(RuntimeError):
    """The suite could not be run or its report could not be read."""


def run_one(pattern: str) -> tuple[list[str], list[str], list[str]]:
    """(passing names, failing names, assertion methods executed) for one invocation."""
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
            raise InventoryError(f"one run did not finish within {NODE_TIMEOUT_SECONDS}s") from error
        passed = re.findall(r"(?m)^ok \d+ - (.+?)\s*$", completed.stdout)
        failed = re.findall(r"(?m)^not ok \d+ - (.+?)\s*$", completed.stdout)
        # `# SKIP` blocks are not passes; they appear as `ok N - name # SKIP ...`.
        skipped = re.findall(r"(?m)^ok \d+ - (.+?) # SKIP", completed.stdout)
        passed = [name for name in passed if name not in skipped]
        # The runner reports the FILE itself as a subtest when no control matched; it is
        # not a control and must never be counted as one.
        file_entry = re.escape(TEST_FILE)
        passed = [name for name in passed if not re.fullmatch(file_entry, name)]
        failed = [name for name in failed if not re.fullmatch(file_entry, name)]
        if not sidecar.is_file():
            combined = (completed.stdout or "") + (completed.stderr or "")
            reason = next(
                (line.strip() for line in combined.splitlines() if "Error" in line),
                combined.strip().splitlines()[-1] if combined.strip() else "no output",
            )
            raise InventoryError(
                "the run produced no assertion sidecar; the control file must keep its"
                " instrumentation block."
                f" runner rc={completed.returncode}, reason={reason[:400]!r}"
            )
        try:
            payload = json.loads(sidecar.read_text(encoding="utf-8"))
            sequence = [str(method) for method in payload["sequence"]]
        except (json.JSONDecodeError, KeyError, TypeError, ValueError) as error:
            raise InventoryError(f"the assertion sidecar is unreadable: {error}") from error
        if completed.returncode != 0 and not failed:
            raise InventoryError(
                f"a run failed (rc={completed.returncode}) without a `not ok` block; the runner"
                " output is not a TAP report this script can read."
                f" stderr head={completed.stderr.strip()[:400]!r}"
            )
        return passed, failed, sequence


def probe() -> tuple[dict[str, list[str]], list[str]]:
    """({control: own sequence}, problems) by running the baseline and then each control."""
    baseline_passed, baseline_failed, baseline = run_one(NO_CONTROL)
    problems: list[str] = []
    if baseline_passed or baseline_failed:
        problems.append(
            f"the baseline run matched {baseline_passed + baseline_failed}; the pattern must"
            " select nothing, or the module-scope prefix this script subtracts is wrong"
        )
    prefix = len(baseline)
    owned: dict[str, list[str]] = {}
    for name, _expected in CONTROLS:
        passed, failed, sequence = run_one(re.escape(name))
        if failed:
            problems.append(f"control {name!r} FAILED: {failed}")
            owned[name] = []
            continue
        if passed != [name]:
            # A pattern that matches more than the intended control makes the split
            # ambiguous; refusing is the only honest answer.
            problems.append(
                f"control {name!r} did not run alone: the runner reported {passed}. Its"
                " assertion sequence cannot be attributed, so this pin refuses it"
            )
            owned[name] = []
            continue
        if len(sequence) < prefix or sequence[:prefix] != baseline:
            problems.append(
                f"control {name!r} ran with a different module-scope prefix than the"
                " baseline run, so subtracting it would mis-attribute assertions"
            )
            owned[name] = []
            continue
        owned[name] = sequence[prefix:]
    return owned, problems


def inventory_problems() -> tuple[list[str], str]:
    owned, problems = probe()
    total = 0
    for name, expected in CONTROLS:
        actual = owned.get(name, [])
        total += len(actual)
        if actual != list(expected):
            problems.append(
                f"control {name!r} made {actual}, expected {list(expected)}. A control that"
                " lost a verdict assertion - or swapped one for a different method - shows up"
                " here even when the run still passes"
            )
    summary = (
        f"{len(CONTROLS)} controls each run in their own process, {total} assertions in"
        f" their own bodies, {len(CONTROLS)} distinct names"
    )
    return problems, summary


def all_control_names() -> list[str]:
    """Every control the runner reports, in report order (its runtime answer, not source)."""
    passed, _failed, _sequence = run_one(NO_CONTROL)
    if passed:
        raise InventoryError(
            f"the baseline pattern matched {passed}; it must select nothing"
        )
    # A second run without a pattern restriction: this is the only place this script needs
    # the file's full list, and it is derived from the runner, not from the source text.
    full = run_full()
    return full


def run_full() -> list[str]:
    """The names of every control, from one unrestricted TAP run."""
    with tempfile.TemporaryDirectory(prefix="tairitsu-arity-inventory-") as scratch:
        sidecar = Path(scratch) / "assertions.json"
        environment = dict(os.environ)
        environment["TAIRITSU_ARITY_ASSERT_LOG"] = str(sidecar)
        completed = subprocess.run(
            [NODE, "--experimental-strip-types", "--test", "--test-reporter=tap", TEST_FILE],
            cwd=str(PACKAGE_DIR),
            capture_output=True,
            text=True,
            env=environment,
            timeout=NODE_TIMEOUT_SECONDS,
        )
        skipped = re.findall(r"(?m)^ok \d+ - (.+?) # SKIP", completed.stdout)
        names = re.findall(r"(?m)^ok \d+ - (.+?)\s*$", completed.stdout)
        file_entry = re.escape(TEST_FILE)
        return [name for name in names if name not in skipped and not re.fullmatch(file_entry, name)]


def list_manifest() -> int:
    """Print the manifest rows exactly as they should be pasted above."""
    names = all_control_names()
    _passed, _failed, baseline = run_one(NO_CONTROL)
    prefix = len(baseline)
    problems = []
    for name in names:
        passed, failed, sequence = run_one(re.escape(name))
        if failed:
            problems.append(f"control {name!r} FAILED: {failed}")
            continue
        if passed != [name]:
            problems.append(f"control {name!r} did not run alone: {passed}")
            continue
        own = sequence[prefix:]
        rendered = ", ".join(chr(34) + method + chr(34) for method in own)
        escaped = name.replace(chr(92), chr(92) * 2).replace(chr(34), chr(92) + chr(34))
        print("    (" + chr(34) + escaped + chr(34) + ", (" + rendered + ")),")
    for problem in problems:
        print(f"# {problem}", file=sys.stderr)
    return 0 if not problems else 1


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--check", action="store_true", help="run every control and compare")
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
