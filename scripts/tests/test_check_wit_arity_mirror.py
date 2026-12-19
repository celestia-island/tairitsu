#!/usr/bin/env python3
"""The mirror arm of the WIT arity gate: `scripts/check_wit_arity.py --check --mirror`.

Why this file exists
--------------------
packages/npm/celestia-tairitsu-web-glue is the second, published implementation of the same
composed WIT. Its `src/glue-<domain>.ts` files publish INTERFACES tables keyed exactly like
the runtime registry's, jco binds them exactly the same way, and the gate used to scan only
the runtime — so the mirror's `event-target.remove-event-listener` was written with three
parameters for the WIT's two (#251, #253) while the gate stayed green. The runtime arm's
controls live in packages/browser-glue/test/wit-arity.test.ts and build a fixture with no
mirror in it, so the mirror arm's controls live here, build the mirror too, and drive the
gate through the command line exactly as `just wit-arity-check` does.

Every MUT id names the mutation its test pins; the ids match the table in the PR body.

Run with: python3 -m pytest scripts/tests/test_check_wit_arity_mirror.py -q
"""

from __future__ import annotations

import re
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

REPO = Path(__file__).resolve().parents[2]
GATE = REPO / "scripts" / "check_wit_arity.py"
OPS_GATE = REPO / "scripts" / "check_wit_ops.py"
JUSTFILE = REPO / "justfile"
GLUE = REPO / "packages" / "browser-glue"
MIRROR = REPO / "packages" / "npm" / "celestia-tairitsu-web-glue"

# The runtime arm's summary, pinned by its own suite; the mirror arm's summary, pinned here.
# 31/609/329 -> 32/644/364 when the handwritten WebGL subset was wired (#263),
# -> 675/395 when its WebGL 2 half joined (#268), -> 676/396 when
# `fetch-promise-bytes` joined (#271):
# one interface, 35 ops, every one a call-through — the same delta the runtime's own
# `test/wit-arity.test.ts` pins.
RUNTIME_OK = re.compile(r"WIT arity OK: 32 wired interfaces, 676 declared ops \(396 compared\b")
MIRROR_OK = re.compile(
    r"WIT arity OK \(mirror\): 30 table interfaces, 609 declared ops "
    r"\(325 compared with the mirror tables, 284 not implemented\), "
    r"3 mirror arity allowances \(3/3 in force\)"
)


# ---------------------------------------------------------------------------
# The fixture: the tree both gates read, mirror included, copied to a tmp dir.
# ---------------------------------------------------------------------------


def _copy(source: Path, target: Path) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, target)


@pytest.fixture
def tree(tmp_path: Path) -> Path:
    """A throwaway copy of everything the gate reads, with the mirror in it.

    Same shape as the runtime suite's fixture (the two scripts, the runtime source the
    registry imports, the emitter the ops gate reads, both composed WIT copies the ops
    gate cross-checks byte-for-byte, and every allowance file), plus the mirror's `src/`
    and its own allowance list. Copying proves every path resolves through the fixture and
    that no path is hard-coded to the real checkout.
    """
    root = tmp_path / "tairitsu"
    _copy(GATE, root / "scripts" / "check_wit_arity.py")
    _copy(OPS_GATE, root / "scripts" / "check_wit_ops.py")
    shutil.copytree(GLUE / "src" / "runtime", root / "packages" / "browser-glue" / "src" / "runtime")
    _copy(
        GLUE / "scripts" / "emit-glue-esm.ts",
        root / "packages" / "browser-glue" / "scripts" / "emit-glue-esm.ts",
    )
    for name in (
        "wit-arity-allow.tsv",
        "wit-op-allow.tsv",
        "wit-interface-allow.tsv",
        "wit-callback-allow.tsv",
    ):
        _copy(GLUE / name, root / "packages" / "browser-glue" / name)
    for package in ("browser-worlds", "web"):
        composed = REPO / "packages" / package / "wit" / "composed"
        for wit in composed.glob("*.wit"):
            _copy(wit, root / "packages" / package / "wit" / "composed" / wit.name)
    shutil.copytree(MIRROR / "src", root / "packages" / "npm" / "celestia-tairitsu-web-glue" / "src")
    _copy(
        MIRROR / "wit-arity-allow.tsv",
        root / "packages" / "npm" / "celestia-tairitsu-web-glue" / "wit-arity-allow.tsv",
    )
    return root


def run_gate(root: Path, *flags: str) -> subprocess.CompletedProcess[str]:
    """Run the fixture's copy of the gate the way `just wit-arity-check` does."""
    return subprocess.run(
        [sys.executable, str(root / "scripts" / "check_wit_arity.py"), *flags],
        cwd=root,
        capture_output=True,
        text=True,
        timeout=600,
    )


def output(completed: subprocess.CompletedProcess[str]) -> str:
    return completed.stdout + completed.stderr


def mirror_file(root: Path, name: str) -> Path:
    return root / "packages" / "npm" / "celestia-tairitsu-web-glue" / name


def patch(path: Path, needle: str, replacement: str) -> None:
    """Replace one occurrence of `needle`, asserting the fixture actually found it."""
    source = path.read_text(encoding="utf-8")
    assert needle in source, f"the fixture must find the edit target in {path}"
    path.write_text(source.replace(needle, replacement, 1), encoding="utf-8")


def restore(path: Path, original: Path) -> None:
    """Put a fixture file back byte-for-byte from the worktree copy (not from a git tree)."""
    shutil.copyfile(original, path)


# ---------------------------------------------------------------------------
# The gate's own contract, on the tree as it stands.
# ---------------------------------------------------------------------------


def test_mirror_arm_is_green_on_the_tree_and_says_what_it_compared() -> None:
    # The baseline every red control below is read against: an unmutated tree with both
    # arms must be rc 0, and the mirror's summary line is the artifact a reviewer reads.
    # MUT: mirror-baseline-green -- any control below that goes red on an unmutated tree
    completed = subprocess.run(
        [sys.executable, str(GATE), "--check", "--mirror"],
        cwd=REPO,
        capture_output=True,
        text=True,
        timeout=600,
    )
    assert completed.returncode == 0, output(completed)
    assert MIRROR_OK.search(output(completed)), output(completed)
    assert RUNTIME_OK.search(output(completed)), output(completed)


def test_plain_check_does_not_run_the_mirror_arm(tree: Path) -> None:
    # `--mirror` is what turns the second arm on, and the justfile recipe is the only
    # place that passes it: a broken mirror must leave plain `--check` green and must
    # never print a mirror summary, while `--check --mirror` on the same tree goes red.
    # MUT: mirror-flag-is-load-bearing -- dropping the flag from the recipe (or making
    # `--check` scan the mirror unconditionally) turns this red
    patch(
        mirror_file(tree, "src/glue-events.ts"),
        "  removeEventListener(target: bigint, listenerId: bigint): void {",
        "  removeEventListener(target: bigint, eventType: string, listenerHandle: bigint): void {",
    )
    plain = run_gate(tree, "--check")
    assert plain.returncode == 0, output(plain)
    assert "(mirror)" not in output(plain), output(plain)
    both = run_gate(tree, "--check", "--mirror")
    assert both.returncode == 1, output(both)


def test_the_justfile_recipe_passes_the_mirror_flag() -> None:
    # The recipe `just ci` runs is the only caller that turns the mirror arm on; this
    # reads the recipe block and requires `--mirror` on the gate's line.
    # MUT: justfile-mirror-flag-dropped -- removing `--mirror` from the wit-arity-check
    # recipe turns this red
    text = JUSTFILE.read_text(encoding="utf-8")
    match = re.search(r"^wit-arity-check:\n((?:[ \t]+.*\n?)+)", text, re.MULTILINE)
    assert match, "the justfile must carry a wit-arity-check recipe"
    body = match.group(1)
    gate_lines = [line for line in body.splitlines() if "check_wit_arity.py" in line]
    assert len(gate_lines) == 1, body
    assert re.search(r"check_wit_arity\.py --check\b.*--mirror", gate_lines[0]), gate_lines[0]


# ---------------------------------------------------------------------------
# The mirror's count: the real incident, restaged in the mirror.
# ---------------------------------------------------------------------------


def test_mirror_remove_event_listener_with_three_parameters_is_red(tree: Path) -> None:
    # The negative control for the whole arm: write the mirror's adapter the way #251
    # found it (three parameters for the WIT's two) and require the gate to name the op
    # AND the direction, naming the MIRROR implementation. Then restore and require
    # green again, so the red above is not a broken fixture.
    # MUT: mirror-remove-event-listener-3-ary -- a gate that skips the mirror table, or
    # that reads the parameter list instead of Function.length, leaves this red-free
    baseline = run_gate(tree, "--check", "--mirror")
    assert baseline.returncode == 0, output(baseline)
    target = mirror_file(tree, "src/glue-events.ts")
    patch(
        target,
        "  removeEventListener(target: bigint, listenerId: bigint): void {",
        "  removeEventListener(target: bigint, eventType: string, listenerHandle: bigint): void {",
    )
    broken = run_gate(tree, "--check", "--mirror")
    assert broken.returncode == 1, output(broken)
    assert re.search(
        r"event-target\.remove-event-listener: the composed WIT declares 2 parameter\(s\) "
        r"and the mirror implementation takes 3: jco passes all 2 positionally, so the "
        r"adapter's last 1 parameter\(s\) are always undefined",
        output(broken),
    ), output(broken)
    restore(target, MIRROR / "src" / "glue-events.ts")
    restored = run_gate(tree, "--check", "--mirror")
    assert restored.returncode == 0, output(restored)


def test_mirror_compared_count_is_an_equality(tree: Path) -> None:
    # The mirror's coverage pin. A scan that silently stopped matching would compare fewer
    # ops and read green; the pin is an exact count, so a wrong expected value is red.
    # MUT: mirror-compared-count-is-a-floor -- turning the pin into `>=` (or deleting it)
    # leaves this red-free
    gate = tree / "scripts" / "check_wit_arity.py"
    patch(gate, "EXPECTED_MIRROR_ARITY_COMPARED = 325", "EXPECTED_MIRROR_ARITY_COMPARED = 324")
    completed = run_gate(tree, "--check", "--mirror")
    assert completed.returncode == 1, output(completed)
    assert re.search(
        r"the mirror arity arm compared 325 implemented ops, expected 324", output(completed)
    ), output(completed)


def test_mirror_interface_declared_by_two_glue_files_is_red(tree: Path) -> None:
    # The mirror has no registry to cross-check its tables against, so a key two glue
    # modules publish is the one way a later import could shadow an earlier one's arity.
    # The gate must refuse it by name instead of keeping either.
    # MUT: mirror-duplicate-interface-key -- a probe that lets the later import overwrite
    # the earlier one leaves this red-free
    patch(
        mirror_file(tree, "src/glue-events.ts"),
        '  "@tairitsu-glue/mouse-event": mouseEvent_exports,',
        '  "@tairitsu-glue/element": mouseEvent_exports,',
    )
    completed = run_gate(tree, "--check", "--mirror")
    assert completed.returncode == 1, output(completed)
    assert re.search(
        r"@tairitsu-glue/element: declared by both glue-dom\.ts and glue-events\.ts in the "
        r"mirror; the later import would shadow the earlier one's arity, so this gate "
        r"refuses instead of picking one",
        output(completed),
    ), output(completed)


def test_runtime_export_that_is_not_a_function_names_the_runtime(tree: Path) -> None:
    # The other half of the arm noun: the finding takes its noun from the arm, so the
    # RUNTIME table must say "the runtime table's". Hardcoding either arm's noun turns
    # one of the two controls red (review S2-1 on #261).
    # MUT: runtime-not-a-function-noun -- hardcoding the mirror's noun in the finding
    # turns this red while the mirror-side control stays green
    patch(
        tree / "packages" / "browser-glue" / "src" / "runtime" / "document.ts",
        "  getBody() {\n    return globalThis.__storeElement(document.body);\n  },",
        "  getBody: 42,",
    )
    completed = run_gate(tree, "--check")
    assert completed.returncode == 1, output(completed)
    assert re.search(
        r"document\.get-body: the runtime table's 'getBody' is not a function, so it has no "
        r"arity — an op that cannot be called is not an implementation",
        output(completed),
    ), output(completed)
    assert "the mirror table's" not in output(completed), output(completed)


def test_mirror_export_that_is_not_a_function_names_the_mirror(tree: Path) -> None:
    # An op whose table entry is not a function has no arity to compare, and the finding
    # must name the MIRROR's table: the first revision printed the runtime's noun for
    # both arms (review S2-1 on #261).
    # MUT: mirror-not-a-function-noun -- hardcoding the runtime's noun in the finding
    # turns this red
    patch(
        mirror_file(tree, "src/glue-dom.ts"),
        "  getBody() {\n    return globalThis.__storeElement(document.body);\n  },",
        "  getBody: 42,",
    )
    completed = run_gate(tree, "--check", "--mirror")
    assert completed.returncode == 1, output(completed)
    assert re.search(
        r"document\.get-body: the mirror table's 'getBody' is not a function, so it has no "
        r"arity — an op that cannot be called is not an implementation",
        output(completed),
    ), output(completed)
    assert "the runtime table's" not in output(completed), output(completed)


def test_mirror_key_that_is_not_a_glue_specifier_is_red(tree: Path) -> None:
    # The mirror has no registry reader validating its keys, so the one way an interface
    # can leave the comparison without moving the compared count is a key spelled wrong
    # (a missing `@`, a wrong scope): none of its ops is ever looked up and the pin holds
    # at 324 because they were never counted. The gate must name the key, and this is the
    # only finding that sees the shape — the control asserts BOTH count pins stayed silent.
    # MUT: mirror-table-key-finding-dropped -- deleting the `table-key` finding (or
    # skipping the key silently) leaves this red-free
    patch(
        mirror_file(tree, "src/glue-events.ts"),
        '  "@tairitsu-glue/event": event_exports,',
        '  "@tairitsu-glue/event": event_exports,\n  "tairitsu-glue/event": event_exports,',
    )
    completed = run_gate(tree, "--check", "--mirror")
    assert completed.returncode == 1, output(completed)
    assert re.search(
        r"table-key: tairitsu-glue/event \(published by the mirror's glue-events\.ts but not a "
        r"@tairitsu-glue/<interface> specifier, so none of its ops can be compared with the "
        r"world\)",
        output(completed),
    ), output(completed)
    # The count pins speak through these two phrases; either firing (whatever its numbers
    # are) is what "the pin stayed silent" means here. A literal "expected 324" would not
    # go red for a pin whose expected value was edited (review S3-2 on #261).
    assert "implemented ops, expected" not in output(completed), output(completed)
    assert "are on file, expected" not in output(completed), output(completed)


def test_list_mirror_prints_the_mirror_allowance_relations(tree: Path) -> None:
    # `--list --mirror` is how a reviewer diffs a run, so its allowance column must come
    # from the MIRROR's list: with the runtime's list read instead, the two rows for ops only
    # the mirror implements (exec-command, request-fullscreen) print `mismatch` and the
    # command still exits 0 (review S3-1 on #261).
    # MUT: mirror-list-reads-runtime-allowances -- reading ARITY_ALLOW in the mirror branch
    # of list_pairs turns this red
    completed = run_gate(tree, "--list", "--mirror")
    assert completed.returncode == 0, output(completed)
    rows = [line.split("\t") for line in completed.stdout.splitlines() if "\t" in line]
    assert all(len(row) == 5 for row in rows), output(completed)
    allowed = {f"{row[0]}.{row[1]}": row[4] for row in rows if row[4].startswith("allow-")}
    assert allowed == {
        "document.create-element": "allow-impl-lt-wit",
        "document.exec-command": "allow-impl-lt-wit",
        "element.request-fullscreen": "allow-impl-lt-wit",
    }, output(completed)
    assert not [row for row in rows if row[4] == "mismatch"], output(completed)


def test_mirror_arm_fails_closed_when_the_mirror_is_missing(tree: Path) -> None:
    # A mirror the gate cannot import is not a mirror with zero disagreements. With the
    # source directory gone, `--check --mirror` must refuse (rc 1) and say why, rather
    # than compare nothing and print OK.
    # MUT: mirror-missing-scan-reads-green -- treating a missing mirror as an empty table
    # leaves this red-free
    shutil.rmtree(mirror_file(tree, "src"))
    completed = run_gate(tree, "--check", "--mirror")
    assert completed.returncode == 1, output(completed)
    assert re.search(r"the mirror source directory .* does not exist", output(completed)), output(completed)
    assert "WIT arity OK (mirror)" not in output(completed), output(completed)


# ---------------------------------------------------------------------------
# The mirror's allowances: direction-aware, and the ratchet can only shrink.
# ---------------------------------------------------------------------------


def test_mirror_allowance_for_an_op_that_agrees_is_stale_and_red(tree: Path) -> None:
    # The ratchet. An allowance row for an op whose counts agree describes a measurement
    # that does not exist, so adding one is red — which is what makes the three rows on
    # file a record of three real disagreements rather than a way to pre-forgive drift.
    # MUT: mirror-allowance-stale-backfill -- a stale arm that skips the mirror's list
    # leaves this red-free
    allow = mirror_file(tree, "wit-arity-allow.tsv")
    allow.write_text(
        allow.read_text(encoding="utf-8")
        + "event-target.add-event-listener\timpl-lt-wit\ta backfilled row for an op whose counts agree\n",
        encoding="utf-8",
    )
    completed = run_gate(tree, "--check", "--mirror")
    assert completed.returncode == 1, output(completed)
    assert re.search(
        r"stale allowance: arity-allow:event-target\.add-event-listener is allowed but the "
        r"counts agree now",
        output(completed),
    ), output(completed)
    assert re.search(r"4 mirror arity allowances are on file, expected 3", output(completed)), output(completed)


def test_mirror_allowance_pointing_the_wrong_way_is_red(tree: Path) -> None:
    # Direction is the whole point of a row: `document.create-element` takes FEWER
    # parameters than the WIT declares, so a row saying it takes more must not cover it.
    # MUT: mirror-allowance-direction-inverted -- a comparison that ignores the row's
    # relation leaves this red-free
    patch(
        mirror_file(tree, "wit-arity-allow.tsv"),
        "document.create-element\timpl-lt-wit\t",
        "document.create-element\timpl-gt-wit\t",
    )
    completed = run_gate(tree, "--check", "--mirror")
    assert completed.returncode == 1, output(completed)
    assert re.search(
        r"document\.create-element: the composed WIT declares 2 parameter\(s\) and the mirror "
        r"implementation takes 1: jco passes all 2 positionally, so the adapter drops the last 1 "
        r"declared argument\(s\), but the allowance on this op covers impl-gt-wit only",
        output(completed),
    ), output(completed)


# ---------------------------------------------------------------------------
# The mechanism: the mirror arm imports the glue modules and reads Function.length, not text.
# ---------------------------------------------------------------------------


def test_mirror_arm_reads_no_mirror_source(tree: Path) -> None:
    # The runtime arm's rule, extended: the implementation side is measured by node
    # importing the modules and reading Function.length, so a glue module read as TEXT
    # is a second, unmeasured path for an arity to enter. `--audit --mirror` on the
    # unmutated fixture must list exactly one source read (the runtime's wiring table),
    # and a planted read of a glue module must turn `--check --mirror` red by name.
    # MUT: mirror-planted-source-read -- an audit that only covers the runtime arm leaves
    # the planted read green
    audit = run_gate(tree, "--audit", "--mirror")
    assert audit.returncode == 0, output(audit)
    source_reads = [
        line for line in audit.stdout.splitlines() if re.search(r"\.(ts|tsx|js|mjs|cjs)\t", line)
    ]
    assert [line.split("\t")[0] for line in source_reads] == [
        "packages/browser-glue/src/runtime/registry.ts"
    ], output(audit)
    gate = tree / "scripts" / "check_wit_arity.py"
    patch(
        gate,
        "    mirror = mirror_implementation_arities()",
        '    _planted = (MIRROR_SRC / "glue-events.ts").read_text(encoding="utf-8")\n'
        "    del _planted\n"
        "    mirror = mirror_implementation_arities()",
    )
    completed = run_gate(tree, "--check", "--mirror")
    assert completed.returncode == 1, output(completed)
    assert re.search(r"source-read:.*glue-events\.ts was read in phase 'measure'", output(completed)), output(completed)

