#!/usr/bin/env python3
"""Inventory pin for the arity gate's control file, kept OUTSIDE that file.

WHY THIS IS A SEPARATE SCRIPT
=============================
An earlier revision tried to pin the control file from inside the control file: a test that
counted its own `test(` and `assert.` occurrences and compared them to literals in the same
file. Two bypasses were measured on it, and both left the suite fully green:

  1. replacing `assert.equal(count, PIN, ...)` with a tautology such as
     `assert.ok(count >= 0, ...)` keeps the call count identical, so a count-only pin cannot
     see it;
  2. deleting two load-bearing assertions and adding two COMMENT lines that spell
     `assert.` keeps the count identical as well, because the count scanned raw text.

A test file cannot prove that it has not been gutted - that needs a constraint that lives
outside the file's own content. So the inventory lives here: this script reads the control
file, derives the facts mechanically, and compares them to THIS file's literal manifest.
Gutting the control file therefore cannot turn this check green, and there is no recursion
(a pin of a pin): the manifest below is the single fixed point.

WHAT "MECHANICAL" MEANS HERE, AND WHY IT IS NOT A TYPESCRIPT LEXER
==================================================================
The arity gate refuses to parse TypeScript for the runtime adapters (see the argument in
check_wit_arity.py: a mis-lexed adapter reads GREEN over a real defect). This script is not
that: it never judges a TypeScript EXPRESSION, only the file's own layout, and its failure
direction is RED.

Every count below is anchored on a LINE START, which is why comments and strings cannot fool
it:

  * a control starts at a line beginning `test(` (column 0) and ends at the first following
    line that is exactly `});` (column 0);
  * an assertion is a line whose first token is `assert.<identifier>(` - a comment cannot
    begin that way (`//` or `*` is its first token), and neither can a string.

That layout is what this file already writes, and it is ENFORCED below: the check fails when
the file stops matching it (`orphans` / `bare` problems), so the rule cannot silently stop
applying. Measured on the current file: 111 assertion calls, all line-anchored, 109 inside
controls and 2 inside the `patch()` helper.

The pinned facts, per control, IN FILE ORDER: the `MUT:` ids it carries (empty for the one
control that pins a baseline rather than a mutation), and the SEQUENCE of assertion receivers
it contains.

The sequence closes bypass 1: weakening `assert.equal` to `assert.ok` changes the receiver
without changing the call count. The line anchor closes bypass 2: a comment that spells
`assert.` is not a line that STARTS with it.

WHAT THIS CANNOT SEE (stated, not papered over)
==============================================
  * the ARGUMENTS of an assertion: `assert.equal(rc, 0, ...)` rewritten to
    `assert.equal(rc, rc, ...)` keeps the receiver. Behaviour is pinned by the suite, where
    each control drives the gate and requires a specific verdict.
  * a control rewritten while keeping the same receivers and count. Same answer: the suite
    is the behavioural pin; this is the structural one.

Usage:
    python3 scripts/check_wit_arity_inventory.py --check      # the gate
    python3 scripts/check_wit_arity_inventory.py --list       # the facts as derived
"""
from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
CONTROL_FILE = REPO_ROOT / "packages" / "browser-glue" / "test" / "wit-arity.test.ts"

#: One entry per control, IN FILE ORDER: (mut_ids, assertion_receivers).
#:
#: HOW TO UPDATE: add or change a control, then regenerate this list with
#: `python3 scripts/check_wit_arity_inventory.py --list` and paste the result. A mismatch is
#: the point of the check, so the edit shows up in review.
CONTROLS: tuple[tuple[tuple[str, ...], tuple[str, ...]], ...] = (
    ((), ("equal", "match", "match", )),
    (("registry-reader-copied", ), ("match", "doesNotMatch", )),
    (("typescript-lexer-reintroduced", ), ("match", "match", "doesNotMatch", )),
    (("fixture-baseline-green", ), ("equal", "match", )),
    (("remove-event-listener-3-ary", ), ("equal", "match", )),
    (("default-parameter-counted-as-present", ), ("equal", "match", )),
    (("table-entry-dropped", ), ("equal", "match", )),
    (("allowance-deleted", ), ("equal", "match", "match", )),
    (("allowance-direction-inverted", ), ("equal", "match", )),
    (("allowance-stale-backfill", ), ("equal", "match", )),
    (("allowance-stale-unimplemented", ), ("equal", "match", )),
    (("allowance-stale-undeclared", ), ("equal", "match", )),
    (("compared-count-is-a-floor", ), ("equal", "match", )),
    (("allowance-count-unpinned", ), ("equal", "match", )),
    (("allowance-reason-placeholder", ), ("equal", "match", )),
    (("wit-block-comment-paren", ), ("equal", "equal", "match", )),
    (("wit-line-comment-comma", ), ("equal", "match", )),
    (("wit-angle-brackets-unbalanced", ), ("equal", "match", )),
    (("selftest-exists-and-passes", ), ("match", "equal", "match", )),
    (("counter-off-by-one", ), ("equal", "match", "match", )),
    (("wit-unparseable-guessed", ), ("equal", "match", )),
    (("func-set-disagreement", ), ("equal", "match", "match", )),
    (("duplicate-interface-first-wins", ), ("notEqual", "equal", "match", )),
    (("kebab-export-unresolved", ), ("equal", "match", "match", )),
    (("stale-allowance-wired-undeclared", ), ("equal", "match", )),
    (("selftest-skipped", ), ("equal", "match", )),
    (("runtime-source-read", ), ("equal", "deepEqual", "match", "equal", )),
    (("planted-source-read", ), ("equal", "match", )),
    (("list-compared-documentation", ), ("equal", "equal", "equal", )),
    (("column-0-brace-truncates-body", ), ("equal", "equal", "match", )),
    (("stripper-disabled", ), ("equal", "match", "match", "match", )),
    (("ops-gate-duplicate-first-wins", ), ("notEqual", "equal", "match", "equal", "match", "notEqual", "ok", "equal", "match", "doesNotMatch", )),
    (("column-0-brace-hides-unimplemented-op", ), ("equal", "match", "match", "match", )),
    (("audit-phase-relabelled", ), ("equal", "match", )),
    (("audit-phase-relabel-plus-read", ), ("equal", "match", "match", )),
    (("audit-phase-global-reintroduced", ), ("doesNotMatch", "match", "match", )),
    (("audit-same-phase-duplicate-read", ), ("equal", "match", )),
    (("audit-hook-double-counting", "audit-boundary-undocumented", ), ("equal", "equal", "doesNotMatch", "match", "match", )),
    (("audit-same-phase-duplicate-read-in-wiring", ), ("equal", "match", "match", )),)

#: How many assertion calls the file must contain in total, including the ones in helpers.
#: The per-control sequences below already pin the in-control ones; this covers the rest.
EXPECTED_TOTAL_ASSERTIONS = 111
#: Assertions outside any control (the `patch()` fixture helper). Pinned rather than
#: ignored: a narrowed helper assertion weakens every fixture at once.
EXPECTED_HELPER_ASSERTIONS = 2


class ShapeError(RuntimeError):
    """The control file stopped matching the layout this script pins."""


def derive(text: str) -> tuple[list[tuple[tuple[str, ...], tuple[str, ...]]], list[str]]:
    """(controls, problems) derived from the file text.

    A control is a line starting `test(` (column 0) through the next line that is exactly
    `});` (column 0). Inside it, `// MUT: <id>` lines carry ids and lines whose first token is
    `assert.<name>(` carry receivers. Everything else is ignored, which is what makes a
    comment that MENTIONS `assert.` invisible.
    """
    controls: list[tuple[tuple[str, ...], tuple[str, ...]]] = []
    problems: list[str] = []
    current: tuple[list[str], list[str]] | None = None
    for number, line in enumerate(text.split(chr(10)), start=1):
        if line.startswith("test("):
            if current is not None:
                problems.append(
                    f"line {number}: a control started while the previous one had no `}});`"
                )
            current = ([], [])
            continue
        if current is None:
            continue
        if line == "});":
            controls.append((tuple(current[0]), tuple(current[1])))
            current = None
            continue
        marker = re.match(r"^ *// MUT: ([a-z0-9][a-z0-9-]*)$", line)
        if marker:
            current[0].append(marker.group(1))
        call = re.match(r"^ *assert\.([A-Za-z]+)\(", line)
        if call:
            current[1].append(call.group(1))
    if current is not None:
        problems.append("the last control never closes with `});` on its own line")
    return controls, problems


def orphan_assertions(text: str) -> list[str]:
    """Assertion calls that sit OUTSIDE any control (they must all be helper calls)."""
    controls, _problems = derive(text)
    total = len(re.findall(r"(?m)^ *assert\.[A-Za-z]+\(", text))
    inside = sum(len(receivers) for _ids, receivers in controls)
    outside = total - inside
    if outside == EXPECTED_HELPER_ASSERTIONS:
        return []
    return [
        f"{outside} assertion call(s) sit outside every control, expected "
        f"{EXPECTED_HELPER_ASSERTIONS} (the fixture helper); a helper that gained or lost one "
        "weakens every control at once",
    ]


def inventory_problems() -> tuple[list[str], str]:
    text = CONTROL_FILE.read_text(encoding="utf-8", errors="replace")
    derived, shape_problems = derive(text)
    problems = list(shape_problems)
    if len(derived) != len(CONTROLS):
        problems.append(
            f"the control file has {len(derived)} controls and the manifest lists "
            f"{len(CONTROLS)}; a deleted or added control must be declared here"
        )
    # (a) the marker set: every id in the tree is in the manifest, and every manifest id is
    #     in the tree. Both directions, because each direction is a different defect: an
    #     undeclared marker is a control the manifest does not know, an unused manifest id is
    #     a PR table row that cannot be replayed.
    found_ids = sorted({ident for ids, _r in derived for ident in ids})
    manifest_ids = sorted({ident for ids, _r in CONTROLS for ident in ids})
    if found_ids != manifest_ids:
        missing = [i for i in found_ids if i not in manifest_ids]
        unused = [i for i in manifest_ids if i not in found_ids]
        problems.append(
            f"the MUT id set moved: in the file but not the manifest {missing or 'none'}; "
            f"in the manifest but not the file {unused or 'none'}"
        )
    # (b)+(c) per control: the receiver sequence must match, in order, and every control must
    #     assert at least once.
    for index, ((want_ids, want_calls), (got_ids, got_calls)) in enumerate(
        zip(CONTROLS, derived), start=1
    ):
        if not got_calls:
            problems.append(f"control {index} asserts nothing")
        if want_calls != got_calls:
            problems.append(
                f"control {index} ({want_ids or ('baseline',)}): expected assertions "
                f"{list(want_calls)}, found {list(got_calls)}"
            )
        if want_ids != got_ids:
            problems.append(
                f"control {index}: expected MUT ids {list(want_ids)}, found {list(got_ids)}"
            )
    total = len(re.findall(r"(?m)^ *assert\.[A-Za-z]+\(", text))
    if total != EXPECTED_TOTAL_ASSERTIONS:
        problems.append(
            f"the file has {total} assertion calls, expected {EXPECTED_TOTAL_ASSERTIONS}; "
            "helpers count here too, so a dropped assertion is visible even outside a control"
        )
    problems.extend(orphan_assertions(text))
    summary = (
        f"{len(derived)} controls, {len(manifest_ids)} MUT ids, {total} assertion calls, "
        "manifest and file agree"
    )
    return problems, summary


def list_derived() -> int:
    """Print the manifest rows exactly as they should be pasted above."""
    text = CONTROL_FILE.read_text(encoding="utf-8", errors="replace")
    derived, problems = derive(text)
    for ids, receivers in derived:
        rendered_ids = ", ".join(f'"{i}"' for i in ids)
        rendered_calls = ", ".join(f'"{r}"' for r in receivers)
        print(f"    (({rendered_ids}), ({rendered_calls})),")
    for problem in problems:
        print(f"# {problem}", file=sys.stderr)
    return 0 if not problems else 1


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--check", action="store_true", help="enforce the inventory")
    group.add_argument("--list", action="store_true", help="print the derived manifest rows")
    args = parser.parse_args()
    if args.list:
        return list_derived()
    try:
        problems, summary = inventory_problems()
    except ShapeError as error:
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
