#!/usr/bin/env python3
"""Sync the composed WIT tree from `browser-worlds` into its publishing copies.

`packages/browser-worlds/wit/composed/` is the single source of truth: it is what
`generate_browser_wit.py` emits (and `just wit-gen` now chains this script, so a
regeneration cannot leave the copies behind) and the tree the `browser-worlds`
crate embeds.
`tairitsu-web` and `tairitsu-ssr` must ship the same tree inside their own crates
(crates.io `include` lists it), so they carry **byte-identical copies** — never a
hand-edited fork. Drift between the three used to be invisible until a host
interface silently went missing at instantiation time; `--check` turns that into
a red gate.

Usage:
    python3 scripts/sync_wit.py            # rewrite the copies from the source
    python3 scripts/sync_wit.py --check    # compare only; exit 1 on any drift
"""
from __future__ import annotations

import argparse
import filecmp
import re
import shutil
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent

SOURCE = REPO_ROOT / "packages" / "browser-worlds" / "wit" / "composed"
COPY_ROOTS = ("web", "ssr")

# The hand-edited origin the generator reads. Its interface blocks must stay
# byte-identical to the extraction inside `composed/_handwritten.wit` — the
# generator performs pure string manipulation over this tree, so `--check`
# can replay the extraction offline and red a drifted origin (#245).
HANDWRITTEN_DIR = REPO_ROOT / "packages" / "browser-worlds" / "wit" / "handwritten"
COMPOSED_HANDWRITTEN = SOURCE / "_handwritten.wit"
GENERATOR_SCRIPT = REPO_ROOT / "scripts" / "generate_browser_wit.py"

# Remedy classes for the handwritten-origin gate: the CLI prints the command
# that can actually fix what its section reported.
REMEDY_WIT_GEN = "wit-gen"
REMEDY_RESTORE_ORIGIN = "restore-origin"
REMEDY_FIX_GENERATOR = "fix-generator"
REMEDY_EDIT_ORIGIN = "edit-origin"

# A floor, not a target: it stops an emptied or half-copied source tree from
# being propagated over the copies in write mode.
MIN_SOURCE_FILES = 25

# `packages/ssr/build.rs` parses the MONOLITHIC file (not the composed tree) to
# emit its host stubs, and silently degrades to "no stubs" when the file is
# missing — so that copy is part of the single-source contract too.
MONOLITHIC_SOURCE = REPO_ROOT / "packages" / "browser-worlds" / "wit" / "browser-full.wit"
MONOLITHIC_DEST = REPO_ROOT / "packages" / "ssr" / "wit" / "browser-full.wit"


def copies() -> list[Path]:
    return [REPO_ROOT / "packages" / name / "wit" / "composed" for name in COPY_ROOTS]


def _relative_files(root: Path) -> set[Path]:
    return {path.relative_to(root) for path in root.rglob("*") if path.is_file()}


INTERFACE_RE = re.compile(r"^interface ([a-z0-9-]+)", re.MULTILINE)
WORLD_START_RE = re.compile(r"^world ([a-z0-9-]+) \{", re.MULTILINE)
WORLD_MEMBER_RE = re.compile(r"^\s+(import|export) ([a-z0-9-]+)\s*;", re.MULTILINE)


def _world_membership(text: str) -> tuple[set[str], set[str]]:
    """(imported, exported) interface names of the last world block in `text`."""
    match = None
    for match in WORLD_START_RE.finditer(text):
        pass
    if match is None:
        return set(), set()
    # Strip comments BEFORE scanning braces: a `}` inside a line comment would
    # otherwise close the block early and silently drop members.
    tail = text[match.end():]
    tail = "\n".join(line.split("//", 1)[0] for line in tail.splitlines())
    depth = 1
    body_chars: list[str] = []
    for ch in tail:
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                break
        body_chars.append(ch)
    body = "".join(body_chars)
    imports = {name for kind, name in WORLD_MEMBER_RE.findall(body) if kind == "import"}
    exports = {name for kind, name in WORLD_MEMBER_RE.findall(body) if kind == "export"}
    return imports, exports


def _interface_names(text: str) -> set[str]:
    return set(INTERFACE_RE.findall(text))


def monolithic_parity() -> list[str]:
    """Compare the monolithic world with the composed tree at the levels we can check.

    Scope, stated so the guard is not read as stronger than it is: this compares
    the declared interface NAMES and each world's import/export membership. It
    does not compare function signatures — a function-level diff between the two
    descriptions is a known gap (see the PR body), and only a full regeneration
    against the generator's inputs would close it.

    ssr parses the monolithic file to emit host stubs but binds `wit/composed`
    for its types, so the parts compared here are exactly the ones whose
    disagreement turns stubs and bindings into two different worlds.
    """
    # A missing monolithic source is reported by monolithic_drift(); staying
    # silent here avoids printing the same line twice.
    if not MONOLITHIC_SOURCE.is_file():
        return []

    monolithic = _interface_names(MONOLITHIC_SOURCE.read_text(encoding="utf-8", errors="replace"))
    composed: set[str] = set()
    for path in SOURCE.glob("*.wit"):
        if path.name == "browser-full.wit":
            continue
        composed |= _interface_names(path.read_text(encoding="utf-8", errors="replace"))

    only_monolithic = sorted(monolithic - composed)
    only_composed = sorted(composed - monolithic)
    problems: list[str] = []
    if only_monolithic:
        problems.append(f"declared only in the monolithic world: {', '.join(only_monolithic)}")
    if only_composed:
        problems.append(f"declared only in the composed tree: {', '.join(only_composed)}")

    # Same interface set is not enough: a world that imports what the other one
    # exports describes a different host obligation (the guest owns the callback
    # in one, the host must provide it in the other).
    m_imports, m_exports = _world_membership(
        MONOLITHIC_SOURCE.read_text(encoding="utf-8", errors="replace")
    )
    composed_world = SOURCE / "browser-full.wit"
    if not composed_world.is_file():
        problems.append(f"missing single source: {_rel(composed_world)}")
        return problems
    c_imports, c_exports = _world_membership(
        composed_world.read_text(encoding="utf-8", errors="replace")
    )
    for label, mono, comp in (("import", m_imports, c_imports), ("export", m_exports, c_exports)):
        if mono - comp:
            problems.append(
                f"{label}ed only by the monolithic world: {', '.join(sorted(mono - comp))}"
            )
        if comp - mono:
            problems.append(
                f"{label}ed only by the composed world: {', '.join(sorted(comp - mono))}"
            )
    return problems


def _load_generator():
    """Import the generator module (its top level is stdlib-only, safe offline)."""
    import importlib.util

    script = GENERATOR_SCRIPT
    spec = importlib.util.spec_from_file_location("tairitsu_generate_browser_wit", script)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load generator module: {script}")
    module = importlib.util.module_from_spec(spec)
    # Dataclass field resolution looks the module up in sys.modules; an
    # unregistered module makes `@dataclass` itself raise on import.
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def _rel(path: Path) -> str:
    """Display path relative to the repo root; tests pass tmp trees outside it."""
    try:
        return str(path.relative_to(REPO_ROOT))
    except ValueError:
        return str(path)

# MUT:wit-handwritten-origin-pin — replaying the extraction catches a
# drifted origin and reds `--check`; before it, an origin edit stayed
# green while the same edit to any derived copy did not.
def handwritten_drift() -> tuple[list[str], str | None]:
    """Re-derive composed/_handwritten.wit from the handwritten origin.

    MUT:wit-handwritten-origin-pin — replaying the generator's extraction
    catches a drifted origin and reds `--check`; the extraction is pure
    string manipulation over the handwritten tree, so the replay runs
    through the generator's own assembly helper without the WebIDL cache.
    Before this check the only link between the origin and the composed
    copies was a full regeneration, which never runs in CI (#245).

    Returns ``(problems, remedy)``. ``remedy`` names the command class that
    can actually fix what was reported (``REMEDY_*``): an origin that is
    missing, empty of files or empty of interface blocks cannot be rebuilt
    by the generator (it skips writing an interface-free copy), so it calls
    for version control; a missing, unloadable or API-broken generator has
    to be fixed before any regeneration can run; duplicate interface names
    in the origin have to be edited there; everything else is the ordinary
    ``just wit-gen`` regeneration. Diagnosis is bidirectional per named
    interface block: a stale composed copy (the origin added an interface),
    an origin block missing from the composed copy, a diverging block body
    and duplicate interface names all get their own message; only a pure
    header or block-ordering difference falls to the ordering fallback.
    Unreadable (non-UTF-8) files and generator API errors are named
    problems, never tracebacks.
    """
    if not HANDWRITTEN_DIR.is_dir():
        return [f"missing handwritten origin: {_rel(HANDWRITTEN_DIR)}"], REMEDY_RESTORE_ORIGIN
    origin_files = sorted(HANDWRITTEN_DIR.glob("*.wit"))
    if not origin_files:
        return [
            f"handwritten origin has no *.wit files: {_rel(HANDWRITTEN_DIR)}"
        ], REMEDY_RESTORE_ORIGIN
    if not GENERATOR_SCRIPT.is_file():
        return [
            f"missing generator script: {_rel(GENERATOR_SCRIPT)} "
            "(cannot re-derive the composed copy)"
        ], REMEDY_FIX_GENERATOR
    try:
        gen = _load_generator()
    except Exception as exc:  # named problem, never a traceback
        return [
            f"cannot load the generator module {_rel(GENERATOR_SCRIPT)}: "
            f"{type(exc).__name__}: {exc}"
        ], REMEDY_FIX_GENERATOR

    origin_texts: list[tuple[str, str]] = []
    for wit_file in origin_files:
        try:
            origin_texts.append((_rel(wit_file), wit_file.read_text(encoding="utf-8")))
        except (OSError, UnicodeDecodeError) as exc:
            return [
                f"cannot read handwritten origin file {_rel(wit_file)}: "
                f"{type(exc).__name__}: {exc}"
            ], REMEDY_RESTORE_ORIGIN

    try:
        origin: dict[str, tuple[str, str]] = {}
        origin_blocks: list[str] = []
        origin_dupes: list[str] = []
        origin_occurrence: dict[str, int] = {}
        for file_label, text in origin_texts:
            for block in gen._extract_interfaces_from_wit(text):
                origin_blocks.append(block)
                names = gen._extract_interface_names([block])
                if not names:
                    continue
                name = names[0]
                if name in origin:
                    occurrence = origin_occurrence.get(name, 1) + 1
                    origin_occurrence[name] = occurrence
                    origin_dupes.append(
                        f"duplicate interface {name} in the handwritten origin "
                        f"(occurrence {occurrence}): {origin[name][1]} and {file_label}"
                    )
                    continue
                origin[name] = (block, file_label)
    except (AttributeError, TypeError) as exc:
        # AttributeError: the API is missing outright; TypeError: it exists
        # but its signature changed — both are generator-side breakage, and
        # neither may escape as a traceback.
        return [
            f"generator module API is missing or broken: {type(exc).__name__}: {exc}"
        ], REMEDY_FIX_GENERATOR

    # An origin with .wit files but no interface blocks is as unrecoverable as
    # an empty one: the generator skips writing _handwritten.wit when there
    # are no blocks, so "just wit-gen" would loop back to the same drift.
    if not origin_blocks:
        return [
            f"handwritten origin has no interface blocks: {_rel(HANDWRITTEN_DIR)}"
        ], REMEDY_RESTORE_ORIGIN

    if not COMPOSED_HANDWRITTEN.is_file():
        return [f"missing composed copy: {_rel(COMPOSED_HANDWRITTEN)}"], REMEDY_WIT_GEN
    try:
        # COMPOSED_HANDWRITTEN is a FILE (not a directory): extract straight
        # from its text — globbing a file path yields nothing and would make
        # every origin block look "missing".
        actual = COMPOSED_HANDWRITTEN.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as exc:
        return [
            f"cannot read composed copy {_rel(COMPOSED_HANDWRITTEN)}: "
            f"{type(exc).__name__}: {exc}"
        ], REMEDY_WIT_GEN
    try:
        composed: dict[str, tuple[str, str]] = {}
        composed_dupes: list[str] = []
        composed_occurrence: dict[str, int] = {}
        for block in gen._extract_interfaces_from_wit(actual):
            names = gen._extract_interface_names([block])
            if not names:
                continue
            name = names[0]
            if name in composed:
                occurrence = composed_occurrence.get(name, 1) + 1
                composed_occurrence[name] = occurrence
                composed_dupes.append(
                    f"duplicate interface {name} in {_rel(COMPOSED_HANDWRITTEN)} "
                    f"(occurrence {occurrence})"
                )
                continue
            composed[name] = (block, _rel(COMPOSED_HANDWRITTEN))
        expected = gen.composed_handwritten_content(origin_blocks)
    except (AttributeError, TypeError) as exc:
        return [
            f"generator module API is missing or broken: {type(exc).__name__}: {exc}"
        ], REMEDY_FIX_GENERATOR

    problems: list[str] = list(origin_dupes) + list(composed_dupes)
    if actual != expected:
        for name, (block, file_label) in origin.items():
            if name not in composed:
                problems.append(
                    f"origin block missing from the composed copy: {file_label}"
                    f" (interface {name})"
                )
            elif composed[name][0] != block:
                problems.append(
                    f"composed copy diverges from the handwritten origin: {file_label}"
                    f" (interface {name})"
                )
        for name in composed:
            if name not in origin:
                problems.append(
                    "composed block has no handwritten origin (origin deleted it, or "
                    f"the copy was hand-edited): interface {name}"
                )
        if not problems:
            problems.append(
                "composed/_handwritten.wit drifts from the origin in header or block ordering only"
            )
    if not problems:
        return [], None
    if origin_dupes:
        return problems, REMEDY_EDIT_ORIGIN
    return problems, REMEDY_WIT_GEN


def monolithic_drift() -> list[str]:
    if not MONOLITHIC_SOURCE.is_file():
        return [f"missing single source: {_rel(MONOLITHIC_SOURCE)}"]
    if not MONOLITHIC_DEST.is_file():
        return [f"missing copy: {_rel(MONOLITHIC_DEST)}"]
    if not filecmp.cmp(MONOLITHIC_SOURCE, MONOLITHIC_DEST, shallow=False):
        return [f"differs: {_rel(MONOLITHIC_DEST)}"]
    return []


def drift(source: Path, dest: Path) -> list[str]:
    """Every path that is missing, extra, or byte-different between the two trees."""
    problems: list[str] = []
    source_files = _relative_files(source)
    dest_files = _relative_files(dest)
    dest_label = _rel(dest)

    for rel in sorted(source_files - dest_files):
        problems.append(f"missing in {dest_label}: {rel}")
    for rel in sorted(dest_files - source_files):
        problems.append(f"extra in {dest_label}: {rel}")
    for rel in sorted(source_files & dest_files):
        if not filecmp.cmp(source / rel, dest / rel, shallow=False):
            problems.append(f"differs: {dest_label}/{rel}")
    return problems


def sync_one(source: Path, dest: Path) -> int:
    """Stage next to the target, then swap — a failure never leaves a half tree."""
    staging = dest.with_name(dest.name + ".sync-tmp")
    if staging.exists():
        shutil.rmtree(staging)
    shutil.copytree(source, staging)
    if dest.exists():
        shutil.rmtree(dest)
    staging.rename(dest)
    return len(_relative_files(dest))


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--check",
        action="store_true",
        help="compare only; exit 1 when any copy drifts from the single source",
    )
    args = parser.parse_args()

    if not SOURCE.is_dir():
        print(f"error: single source missing: {_rel(SOURCE)}", file=sys.stderr)
        return 2

    if args.check:
        # Both drift sections are evaluated and reported in one run — a check
        # that stopped at the copies would hide an origin drift behind them
        # and cost a second pass to discover.
        copy_problems: list[str] = []
        for dest in copies():
            if not dest.is_dir():
                copy_problems.append(f"missing copy tree: {_rel(dest)}")
                continue
            copy_problems.extend(drift(SOURCE, dest))
        copy_problems.extend(monolithic_drift())
        copy_problems.extend(monolithic_parity())
        handwritten, remedy = handwritten_drift()
        if copy_problems:
            print("composed WIT drift detected (single source = "
                  f"{_rel(SOURCE)}):", file=sys.stderr)
            for problem in copy_problems:
                print(f"  - {problem}", file=sys.stderr)
            print("run `python3 scripts/sync_wit.py` to regenerate the copies", file=sys.stderr)
        if handwritten:
            print("handwritten origin drift detected (composed/_handwritten.wit no "
                  "longer matches wit/handwritten/*.wit):", file=sys.stderr)
            for problem in handwritten:
                print(f"  - {problem}", file=sys.stderr)
            if remedy == REMEDY_FIX_GENERATOR:
                print("fix scripts/generate_browser_wit.py first — it is missing, "
                      "cannot load, or lacks an API this check calls; restore it "
                      "from version control (`git checkout HEAD -- "
                      "scripts/generate_browser_wit.py`) if needed", file=sys.stderr)
            elif remedy == REMEDY_RESTORE_ORIGIN:
                # The generator refuses to run without any origin interface,
                # so regeneration cannot recreate the origin — only version
                # control can.
                print("the handwritten origin is missing or empty — restore it from "
                      "version control (git checkout HEAD -- "
                      "packages/browser-worlds/wit/handwritten); `just wit-gen` "
                      "cannot recreate it", file=sys.stderr)
            elif remedy == REMEDY_EDIT_ORIGIN:
                print("edit the handwritten origin to remove the duplicate interface "
                      "name(s), then run `just wit-gen`", file=sys.stderr)
            else:
                print("run `just wit-gen` to regenerate the composed tree", file=sys.stderr)
        if copy_problems or handwritten:
            return 1
        print(f"composed WIT in sync ({len(copies())} copies checked, handwritten origin pinned)")
        return 0

    source_files = _relative_files(SOURCE)
    if len(source_files) < MIN_SOURCE_FILES:
        print(
            f"error: single source has only {len(source_files)} files "
            f"(< {MIN_SOURCE_FILES}) — refusing to overwrite the copies",
            file=sys.stderr,
        )
        return 1

    for dest in copies():
        count = sync_one(SOURCE, dest)
        print(f"synced {count} WIT files -> {_rel(dest)}")
    shutil.copyfile(MONOLITHIC_SOURCE, MONOLITHIC_DEST)
    print(f"synced monolithic world -> {_rel(MONOLITHIC_DEST)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
