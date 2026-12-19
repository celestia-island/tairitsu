#!/usr/bin/env python3
"""Arity gate: a wired op's host adapter must take exactly the parameters its WIT declares.

THE DEFECT THIS EXISTS FOR
==========================
jco calls an imported WIT function with EXACTLY the declared arity. 'event-target'
declares 'remove-event-listener: func(target: u64, listener-id: u64)' and the runtime
adapter was written with three parameters (target, eventType, listenerHandle). The
listener id therefore bound to eventType, the third parameter was undefined, the call
returned ok — and nothing was ever detached. The runtime fix shipped on its own; this gate
is what makes the class visible next time, because no other gate here looks at parameter
counts: check_wit_surface.py counts interfaces and check_wit_ops.py counts op names, so
'309 implemented ops' was green while three adapters disagreed with their WIT.

WHY THERE IS NO TYPESCRIPT LEXER IN THIS FILE
=============================================
An earlier attempt (PR #206, closed) read the adapter's parameter list out of the
TypeScript source and grew a hand-written lexer. Four review rounds each found another
shape it mis-read — a ')' inside a block comment, a comma inside a string, '=>' versus '}'
balancing, '<=' and '<<' in default values, '//' inside a regex — and every one of those
shapes is a way to MIS-COUNT, i.e. a way to read green over a real defect. So nothing here
parses TypeScript. The implementation side is measured, not read: the real modules are
IMPORTED, the real INTERFACES table from src/runtime/registry.ts is read, and every
exported function answers with Function.length.

WHAT Function.length MEANS HERE
===============================
'length' is the number of parameters BEFORE the first default or rest parameter, which is
the right notion for this contract: jco passes every declared argument positionally, so an
extra DECLARED parameter is the defect (it can only ever be undefined) and a trailing
omitted optional is legal (it is simply never passed).

THE CONSEQUENCE, stated plainly because it is a false positive and not a blind spot: an
adapter written as `(target = 0n, listenerId)` has Function.length 1, so a 2-parameter WIT
op reports as a mismatch and the gate goes RED. Defaulting a parameter is therefore not a
way to silence this gate — it is a way to trip it. That direction is deliberate (a wrong
RED is a conversation; a wrong GREEN is the class of defect this gate exists for), and the
only sanctioned ways past it are: do not default the parameter, or record the measurement
as an allowance with its direction, which the review then sees. A REST parameter behaves
the same way and for the same reason.

THE WIT SIDE IS THE ONLY THING PARSED, AND IT IS SMALL
======================================================
WIT has no strings, no regex literals and no arrow types, so its lexing is three rules:
skip line comments, skip block comments, and balance. Interface bodies are found by
balanced braces; each func head is balanced over parens and angle brackets, so
'list<option<u64>>' and 'tuple<u64, string>' are one parameter each; a comma outside both
(relative to the list being scanned) separates parameters.

WHAT ACTUALLY FAILS CLOSED, measured rather than assumed:
  * a brace inside a parameter list, an unmatched angle close, and a parameter list that
    never closes are each refused, named to the function, and pinned by a self-test shape;
  * a `func` followed by neither `(` nor `;` is refused by name (the newline-between shape
    used to be read as zero parameters - a fail-OPEN, now pinned by a shape and a refusal);
  * an UNTERMINATED block comment is the one that does NOT reach this layer: the shared
    strip_comments swallows the rest of the file, so a comment at the end of a file that
    does not eat an interface's closing brace is simply gone (no finding), while one in the
    middle leaves the interface unclosed and is reported by the `never closed` path. No
    control pins the bare case; this paragraph is where that is stated instead.

ALLOWANCES ARE DIRECTION-AWARE AND HAVE A STALE ARM
===================================================
packages/browser-glue/wit-arity-allow.tsv holds '<iface>.<op>' TAB relation TAB reason,
relation being 'impl-lt-wit' or 'impl-gt-wit'. Direction is the whole point: a difference
recorded in the OTHER direction is still a finding, because "the implementation takes one
more parameter than the WIT declares" is exactly the remove-event-listener shape and must
never be blanket-forgiven. A row whose counts now agree, whose op is no longer
implemented, whose WIT no longer declares the op, or whose interface is no longer wired is
a finding — like every other allowance list in this tree, this one can only shrink.

WHAT THIS GATE DOES NOT DO
==========================
* It does not check parameter NAMES or TYPES, only the count — the part jco binds
  positionally.
* It does not judge ops nobody implements: check_wit_ops.py owns "which ops exist and
  which are allowed to be missing", and this gate builds on the same wiring helper rather
  than keeping a second copy of it.
* Plain `--check` does not scan the second, published implementation under
  packages/npm/celestia-tairitsu-web-glue/: that is the runtime arm, and the control
  fixture under packages/browser-glue/test/ carries no mirror. `--mirror` adds the
  second arm (THE SECOND IMPLEMENTATION, below), and `just wit-arity-check` runs both.
* The mirror arm does not judge WHICH interfaces the mirror should publish: an
  interface the runtime wires and the mirror does not (`island-markdown`, host-only JS)
  is not a finding here. It compares what the mirror's INTERFACES tables do export.
* The read audit hooks io.open / builtins.open, which is where Path.read_text and
  Path.read_bytes land. A read through os.open + os.read would not be recorded, so "this
  gate reads no runtime source" is a claim about the open/read_text path that a
  parameter-list reader would use, not an unconditional claim about every syscall. No
  code here uses os.open, and --audit prints this boundary on every run.

THE SECOND IMPLEMENTATION: THE NPM MIRROR (`--mirror`)
========================================================
packages/npm/celestia-tairitsu-web-glue/src/glue-<domain>.ts each publish an INTERFACES
table keyed `@tairitsu-glue/<iface>` exactly like the runtime registry, and jco binds them
exactly the same way — which is how the mirror's `event-target.remove-event-listener` came
to be written with three parameters for the WIT's two (#251) while this gate stayed green.
With `--mirror` the gate measures that table the same way (node imports every glue-*.ts and
reads Function.length), compares it with the SAME composed WIT (read once, parsed once)
through the SAME comparison, and reads allowances from the mirror's OWN
wit-arity-allow.tsv through the SAME parser. There is no second copy of the WIT arities,
and the runtime's allowance list is not shared: its stale arm would reject every row for an
op only the mirror implements, and the other way round.

What the mirror arm has no counterpart for: the runtime's wiring cross-check (the registry
read as TEXT by check_wit_ops versus the registry IMPORTED by node). The mirror has no
registry; its wiring IS the measured table, so a mirror interface cannot leave the
comparison without its ops leaving the compared count — which is pinned exactly like the
runtime's. A key declared by two glue modules is refused by name instead of letting the
later import shadow the earlier one's arity.

Usage:
    python3 scripts/check_wit_arity.py --check     # the gate (runs --selftest first)
    python3 scripts/check_wit_arity.py --selftest  # the WIT parameter counter, on shapes
    python3 scripts/check_wit_arity.py --check --mirror   # both implementations
    python3 scripts/check_wit_arity.py --list            # every DECLARED op (675 today)
    python3 scripts/check_wit_arity.py --list-compared   # only the compared ops (the pin: 395)
    python3 scripts/check_wit_arity.py --list-compared --mirror   # the mirror's pin: 324
    python3 scripts/check_wit_arity.py --audit           # every file read, and its phase
"""

from __future__ import annotations

import argparse
import builtins
import io
import json
import os
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

# Reuse the wiring reader and the comment stripper instead of copying them: the two gates
# must agree about which interfaces are wired and what a comment is, or they will disagree
# about which ops exist. Nothing in that module is edited for this.
sys.path.insert(0, str(Path(__file__).resolve().parent))

import check_wit_ops  # noqa: E402  (path setup above must run first)

REPO_ROOT = Path(__file__).resolve().parent.parent
GLUE_PKG = REPO_ROOT / "packages" / "browser-glue"
REGISTRY = GLUE_PKG / "src" / "runtime" / "registry.ts"
ARITY_ALLOW = GLUE_PKG / "wit-arity-allow.tsv"
WIT_COMPOSED = REPO_ROOT / "packages" / "browser-worlds" / "wit" / "composed"
# The second, published implementation. It has no registry: each src/glue-<domain>.ts
# publishes its own INTERFACES table, and the published per-domain bundles are built from
# exactly those files, so they are what the gate measures.
MIRROR_PKG = REPO_ROOT / "packages" / "npm" / "celestia-tairitsu-web-glue"
MIRROR_SRC = MIRROR_PKG / "src"
MIRROR_ARITY_ALLOW = MIRROR_PKG / "wit-arity-allow.tsv"

# The node the suite already uses. Overridable so a lane with a pinned interpreter can say
# so instead of hoping; the default is what 'just browser-glue-test' relies on.
NODE = os.environ.get("TAIRITSU_NODE", "node")
NODE_TIMEOUT_SECONDS = 180

# Exact pins, not floors. A floor was the first version of this idea and it is the wrong
# shape: with the comparison count as a lower bound, a scan that silently stopped matching
# (a renamed export prefix, a registry entry the helper no longer traces) would compare ten
# ops and still read green. These are equalities, and the summary line prints both numbers
# so a change shows up in the diff of a run, not in a review memory.
#
# HOW TO UPDATE (a deliberate edit, never a blind bump):
#   1. EXPECTED_ARITY_COMPARED = `python3 scripts/check_wit_arity.py --list-compared | wc -l`
#      (395 today). NOT `--list`: that prints every declared op including the ~280 nobody
#      implements, and its count is not the number this pin holds.
#      EXPECTED_ARITY_ALLOWED  = `grep -cv '^#' packages/browser-glue/wit-arity-allow.tsv`.
#      The failing finding prints both numbers too, so a mismatch is self-describing;
#   2. account for EVERY digit of the difference in the PR body: a new op implemented, an
#      allowance added, an interface wired — or a scan that broke;
#   3. only then change the constant.
# 309 -> 310 when `island-markdown` was declared and wired: the interface has exactly
# one op (`render`), the adapter exports it, and the two counts move together — a
# declared op nobody implements would have moved `--list` (589 -> 590) without moving
# this pin, which is the distinction the two numbers exist to make.
# 310 -> 329 when the canvas host path was wired (issue #237): `html-canvas-element`
# declares 8 ops and exports 8 (6 call through, 2 are stubs), `canvas-rect` declares 3
# and exports 3, `canvas-fill-stroke-styles` declares 8 and exports 8 (four call
# through to the context, four are full-signature stubs that throw `not-implemented`).
# The stubs are full-signature ON PURPOSE: the ops gate counts an EXPORTED key as
# implemented, so they are NOT in `wit-op-allow.tsv` (it would call the row stale), and
# an arity allowance would claim a deliberate shortfall this code does not have. The
# known gap is pinned by `test/canvas-adapters.test.ts` instead. 8 + 3 + 8 = 19, and
# every digit of the difference is accounted for here. EXPECTED_ARITY_ALLOWED stays 3:
# no allowance was added.
# 329 -> 364 when the handwritten WebGL subset was wired (issue #216, the GLfloat->u64
# defect): `webgl` declares 35 ops and exports 35, every one a call-through to the
# context or a mint into the webgl handle table; no stubs, so nothing moved to
# `wit-op-allow.tsv`. 35 = 1 (get-context) + 5 (framebuffer) + 15 (shaders/programs)
# + 6 (buffers/attributes) + 7 (uniforms/drawing) + 1 (read-pixels). The eight
# generated `web-gl-*` interfaces stay unwired (they are the u64-shaped ones this
# interface replaces), so `--list` grew by exactly 35 as well: 609 -> 644.
# EXPECTED_ARITY_ALLOWED stays 3: no allowance was added.
# 364 -> 395 when the WebGL 2 half of `webgl` was wired (the midori renderer's
# surface: textures, vertex arrays, framebuffers, instanced draws). `webgl`
# declares 66 ops and exports 66, every one a call-through to the context or a
# mint into the webgl handle table; no stubs, so nothing moved to
# `wit-op-allow.tsv`. 31 = 7 (textures) + 3 (vertex arrays) + 3 (buffers) + 4
# (uniforms) + 6 (state) + 5 (framebuffers) + 2 (instanced draws) + 1 (limits:
# get-parameter).
# `--list` grew by exactly 31 as well: 644 -> 675. Names with a digit-then-
# a-letter follow the generator's own convention (`tex-image2-d`), so jco's
# camelCase is the DOM method name; `tex-image-2d` would have made `texImage2d`
# and thrown on every browser (the seam seat measured it).
# EXPECTED_ARITY_ALLOWED stays 3: no allowance was added.
# 395 -> 396 when `platform-helpers.fetch-promise-bytes` was wired: one declared
# op, exported by the runtime as `fetchPromiseBytes(url, options)` — 2 parameters
# against the WIT's 2, a call-through with no stub. `--list` grew by exactly 1 as
# well: 675 -> 676. EXPECTED_ARITY_ALLOWED stays 3: no allowance was added.
EXPECTED_ARITY_COMPARED = 396
EXPECTED_ARITY_ALLOWED = 3
# The mirror arm's pins, same shape and same rule (an EQUALITY, changed only with every
# digit accounted for). 324 against the runtime's 364, every op of the difference named:
#   * 56 ops the runtime compares and the mirror does not export: the 35 `webgl` ops (the
#     mirror publishes no WebGL glue; the runtime's 364 above includes them) plus the
#     canvas host path's full-signature stubs (canvas-fill-stroke-styles 7, canvas-rect 1,
#     html-canvas-element
#     7 — the mirror publishes those three interfaces with fewer ops and no stubs),
#     island-markdown.render (host-only JS, not mirrored), media-query-list
#     get/set-onchange, mutation-record get-added-nodes / get-removed-nodes,
#     wheel-event.get-momentum;
#   * 16 ops the mirror compares and the runtime does not export: document element-from-
#     point / exit-fullscreen / exec-command, element closest / get-client-width /
#     get-inner-html / request-fullscreen, html-input-element get-files / get-form /
#     get-labels / get-list / get-validity / set-files, html-option-element.get-form,
#     node.get-parent-node, window.get-scroll-y.
# Before `webgl` (#263) the runtime pin was 329 and the first list was 21: 329 - 21 + 16
# = 324. Today: 364 - 56 + 16 = 324 — the mirror pin did not move because the mirror
# publishes no webgl glue. The three allowances are the three adapters the mirror arm
# found disagreeing on the day it was wired (create-element, request-fullscreen: a trailing
# `options` the adapter omits; exec-command: a recorded defect — see the mirror's tsv).
# 324 -> 325 for the same reason as the runtime's 395 -> 396: the mirror exports
# `fetchPromiseBytes(url, options)` too, so the two arms moved together.
EXPECTED_MIRROR_ARITY_COMPARED = 325
EXPECTED_MIRROR_ARITY_ALLOWED = 3

# A reason shorter than this is a placeholder, and a placeholder is how an allowance list
# rots: it records that somebody knew, not what they knew.
MIN_ALLOWANCE_REASON = 20

RELATION_IMPL_LT = "impl-lt-wit"
RELATION_IMPL_GT = "impl-gt-wit"
RELATIONS = (RELATION_IMPL_LT, RELATION_IMPL_GT)

WIT_INTERFACE_RE = re.compile(r"^interface\s+([a-z0-9-]+)\s*\{", re.MULTILINE)
# Anchored at a line start with indentation: a func inside a 'type x = func(...)' alias (or
# a resource declaration) is not an interface func and must not be counted as one.
# A blind spot, stated rather than assumed away: a func head at COLUMN 0 (no indentation)
# is invisible to this pattern, and the ops gate line-anchored reader does not see it
# either - so declaration-disagreement cannot fire for that shape, because both readers
# miss the same func. What covers it is the pair of exact count pins (644 declared, 364
# compared): a func that silently leaves the world moves a number and reds. That is a
# backstop, not a detection of the shape.
WIT_FUNC_HEAD_RE = re.compile(r"^[ \t]+([a-z0-9][a-z0-9-]*)\s*:\s*func\b", re.MULTILINE)


class GateError(RuntimeError):
    """The gate could not run at all (missing registry, no node, a crash).

    Fail closed: an unarmed gate must never read as a green gate.
    """


class WitParseError(ValueError):
    """A WIT parameter list this file will not guess at."""

    def __init__(self, reason: str, line: int | None = None) -> None:
        super().__init__(reason if line is None else f"{reason} (line {line})")
        self.reason = reason
        self.line = line


# ---------------------------------------------------------------------------
# The WIT side: the only text this gate parses.
# ---------------------------------------------------------------------------


def _skip_comments(text: str, index: int) -> int:
    """Advance past whitespace and both comment forms; any other character stops it."""
    length = len(text)
    while index < length:
        char = text[index]
        if char in " \t\r\n":
            index += 1
            continue
        if char == "/" and text[index + 1 : index + 2] == "/":
            while index < length and text[index] != "\n":
                index += 1
            continue
        if char == "/" and text[index + 1 : index + 2] == "*":
            start = index
            index += 2
            while index < length and not (text[index] == "*" and text[index + 1 : index + 2] == "/"):
                index += 1
            if index >= length:
                raise WitParseError("unterminated block comment", text.count("\n", 0, start) + 1)
            index += 2
            continue
        return index
    return index


def strip_wit_comments(text: str) -> str:
    """Drop WIT comments, reusing the ops gate's one stripper rather than a second copy.

    This runs BEFORE anything is balanced, and that ordering is the whole point: a block
    comment holding a closing brace at column 0 (

        /*
        }
        */

    ) used to end an interface body early, so every func after it vanished from the parse
    while the gate still read green. The ops gate truncated at the same byte (its body
    reader looked for the first newline-brace), so the two parsers lost the SAME func and
    the cross-check between them could not notice. Stripping first removes the shape
    instead of teaching two scanners about it.

    strip_comments keeps every newline and never grows the text, so offsets and line
    numbers stay put. WIT has no string literals, so its quote handling never triggers.
    """
    return check_wit_ops.strip_comments(text)


def interface_bodies(text: str) -> dict[str, str]:
    """interface name -> its body, by balanced braces (raises on imbalance).

    EXPECTS COMMENT-STRIPPED TEXT (see strip_wit_comments): balancing raw WIT is what let
    a brace inside a comment truncate a body.

    A SECOND declaration of the same interface is an ERROR, not a first-wins overwrite.
    `setdefault` used to keep whichever block came first, so a later duplicate could
    restate an op with a different arity and both parsers would read the stale first
    block, agree with each other, and stay green. WIT forbids the duplicate; a tree that
    contains one has two possible readings and no way to pick.
    """
    bodies: dict[str, str] = {}
    lines: dict[str, int] = {}
    for match in WIT_INTERFACE_RE.finditer(text):
        name = match.group(1)
        start = match.end() - 1  # the opening brace
        line = text.count("\n", 0, start) + 1
        depth = 0
        index = start
        while index < len(text):
            if text[index] == "{":
                depth += 1
            elif text[index] == "}":
                depth -= 1
                if depth == 0:
                    break
            index += 1
        if depth != 0:
            raise WitParseError(f"interface {name!r} is never closed", line)
        if name in bodies:
            raise WitParseError(
                f"interface {name!r} is declared twice (first at line {lines[name]}, again "
                f"at line {line}) — a duplicate declaration has two readings and no way to "
                "pick one, so this gate refuses instead of keeping the first",
                line,
            )
        bodies[name] = text[start + 1 : index]
        lines[name] = line
    return bodies


def count_parameters(text: str, open_paren: int) -> int:
    """Count the parameters of the func whose list opens at open_paren, or refuse.

    Every refusal is a shape this file does not model. The alternative — a heuristic count
    — is what made the earlier attempt read green over real defects.
    """
    if text[open_paren] != "(":
        raise WitParseError("expected the parameter list to open with an opening paren")
    line = text.count("\n", 0, open_paren) + 1
    index = open_paren + 1
    parens = 0
    angles = 0
    count = 0
    has_content = False
    length = len(text)
    while index < length:
        char = text[index]
        if char == "/" and text[index + 1 : index + 2] in ("/", "*"):
            index = _skip_comments(text, index)
            continue
        if char == "(":
            parens += 1
            has_content = True
        elif char == ")":
            if parens == 0:
                if has_content:
                    count += 1
                return count
            parens -= 1
        elif char == "<":
            angles += 1
            has_content = True
        elif char == ">":
            angles -= 1
            if angles < 0:
                raise WitParseError("a type list closes that was never opened", line)
        elif char in "{}":
            raise WitParseError(
                f"a {char!r} inside a parameter list is not a WIT shape this gate models", line
            )
        elif char == "," and parens == 0 and angles == 0:
            if has_content:
                count += 1
            has_content = False
            index += 1
            continue
        elif not char.isspace():
            has_content = True
        index += 1
    raise WitParseError("the parameter list never closes", line)


def function_arities(iface: str, body: str) -> tuple[dict[str, int], list[str]]:
    """func name -> parameter count for one interface body, plus refusals.

    A refusal names the function, because "this gate cannot judge it" is a finding about the
    function, not about the gate's mood.
    """
    arities: dict[str, int] = {}
    problems: list[str] = []
    for match in WIT_FUNC_HEAD_RE.finditer(body):
        name = match.group(1)
        key = f"{iface}.{name}"
        cursor = match.end()
        # ANY whitespace, newlines included: 'func' and its '(' may sit on different lines,
        # and skipping only spaces and tabs read that as "no parameter list" and reported
        # ZERO parameters — a fail-OPEN on the one side of this gate that is supposed to
        # refuse rather than guess.
        while cursor < len(body) and body[cursor].isspace():
            cursor += 1
        # 'f: func;' declares a function with no parameters; WIT allows it, and a `;` is the
        # only shape that genuinely means zero. Anything else that is not '(' is refused.
        if cursor < len(body) and body[cursor] == ";":
            arities[name] = 0
            continue
        if cursor >= len(body) or body[cursor] != "(":
            problems.append(
                f"{key}: `func` is followed by {body[cursor:cursor + 20]!r}, which is neither "
                "a parameter list nor `;`; failing closed instead of reporting zero parameters"
            )
            continue
        try:
            arities[name] = count_parameters(body, cursor)
        except WitParseError as error:
            problems.append(
                f"{key}: the composed WIT parameter list could not be parsed ({error}); "
                "failing closed instead of guessing a count"
            )
    return arities, problems


@dataclass(frozen=True)
class World:
    """Every interface the composed world declares, and the funcs it declares for it."""

    arities: dict[str, dict[str, int]]
    problems: list[str]


def read_world() -> World:
    """Parse the composed WIT (single source; the mirror is gated by sync_wit.py)."""
    arities: dict[str, dict[str, int]] = {}
    problems: list[str] = []
    for path in sorted(WIT_COMPOSED.glob("*.wit")):
        text = strip_wit_comments(path.read_text(encoding="utf-8", errors="replace"))
        try:
            bodies = interface_bodies(text)
        except WitParseError as error:
            problems.append(f"{path.name}: {error}")
            continue
        for iface, body in bodies.items():
            declared, found = function_arities(iface, body)
            arities.setdefault(iface, declared)
            problems.extend(f"{path.name}: {problem}" for problem in found)
    return World(arities, problems)


# ---------------------------------------------------------------------------
# The audit: what this process READ, recorded rather than asserted about itself.
# ---------------------------------------------------------------------------

# The claim 'the implementation side is never read from source' is only worth something if
# it is MEASURED, so this gate records every file it OPENS FOR READING and `--check`
# rejects the run when a source file shows up in the wrong place. A TypeScript reader has
# exactly one way to exist — it opens the file — so wrapping the three ways Python opens
# files catches it, including a helper nobody remembered to grep for.
#
# (An earlier version of this guard grepped the source text for an identifier. That was
# worth nothing: the identifier was not in the shipped file, so the assertion was
# vacuously true, and a planted `Path.read_text()` on a runtime module still passed.)
#
# ONE source read is legitimate and is therefore declared rather than hidden:
# `check_wit_ops.wired_interfaces()` reads `registry.ts` to learn which interfaces are
# wired to which module. That file is a table of imports and carries no arity at all, so
# reading it cannot produce a count — and the guard below pins it as the ONLY source read,
# exactly once, and only while wiring is being resolved. Any other source read, or a
# second read of that one, is a finding.
READS: list[tuple[str, str]] = []
# Set only by a COMPLETED selftest run; `--check` requires it (see selftest()).
SELFTEST_TOKEN: tuple[int, int, int] | None = None
MEASURE_PHASE = "measure"
WIRING_PHASE = "wiring"
# The wiring table, and the only source file this gate is allowed to open.
DECLARED_SOURCE_READ = "registry.ts"
_SOURCE_SUFFIXES = (".ts", ".tsx", ".js", ".mjs", ".cjs")
_WRITE_MODES = frozenset("wax+")
# The one function whose job is resolving the wiring table. A read is allowed to touch
# source only while it is ON THE STACK; that is what makes the phase a measurement instead
# of a label somebody can relabel.
_WIRING_READER = "wired_interfaces"
# Whether the second arm runs. A command-line mode (--mirror), set once by main() and read
# by every entry point that measures; the mirror controls under scripts/tests/ drive it
# through the command line the way the justfile does. It is not a label a caller can attach
# to a read — that is what the PHASE ban below is about — it chooses WHICH tables are
# measured.
MIRROR = False


def _measured_phase() -> str:
    """Which phase this read is ACTUALLY happening in, read from the live call stack.

    A module-global phase that `_record` consults is self-reported: relabelling the
    measurement call site as WIRING makes every read during it legitimate, and nothing in
    the gate could tell the difference (measured on the previous revision — `--check` stayed
    green). So the phase is not consulted from a variable at all: a read is attributed to
    the wiring phase only when `check_wit_ops.wired_interfaces` is on the stack, which is
    the function whose entire job is turning the registry into a name-to-module map.

    Consequences, both deliberate:
      * relabelling anything changes no verdict, because there is no label to relabel;
      * a source read that is NOT inside that function is attributed to measurement no matter
        how the surrounding code is written — including a read of registry.ts itself.
    """
    frame = sys._getframe(1)
    while frame is not None:
        if (
            frame.f_code.co_name == _WIRING_READER
            and frame.f_globals.get("__name__") == check_wit_ops.__name__
        ):
            return WIRING_PHASE
        frame = frame.f_back
    return MEASURE_PHASE


def _record(path: object, mode: str) -> None:
    """Note a READ of `path`, ignoring pseudo-files and writes.

    The phase is taken from `_measured_phase()` and from NOWHERE ELSE. An earlier revision
    accepted it as an optional parameter: one call site did not pass one, so it looked inert,
    but it was the same hole as the module global it replaced — a caller could label a read
    by writing an argument. There is no parameter to write, so the label cannot be chosen.
    """
    if any(flag in mode for flag in _WRITE_MODES) and "r" not in mode:
        return  # a write is not a read; the probe file is written, never trusted
    try:
        text = os.fspath(path)  # type: ignore[arg-type]
    except TypeError:
        return
    if not isinstance(text, str) or not text:
        return
    if text.startswith("<") or text == "/dev/null":
        return
    try:
        resolved = os.path.abspath(text)
    except (OSError, ValueError):
        return
    # Appended UNCONDITIONALLY: the count of reads is part of the claim ('exactly once'), so
    # collapsing duplicates would hide a second read of the same file in the same phase.
    READS.append((resolved, _measured_phase()))


def _install_read_audit() -> None:
    """Wrap the three ways Python opens a file so reads are recorded, not assumed.

    The wrappers are thin pass-throughs: nothing about the read changes, so this cannot
    affect a verdict — it only makes the claim falsifiable.
    """
    # ONE hook, on the primitive everything funnels through. Measured: `builtins.open is
    # io.open`, and `Path.read_text` / `Path.read_bytes` both delegate to it — so hooking all
    # four recorded a single logical read TWICE (the count is part of the claim here: 'exactly
    # once'), and the duplicate looked like a second read. Hooking the primitive keeps one
    # record per open, which is what the occurrences are counted for.
    real_io_open = io.open

    def io_open_hook(file, mode="r", *args, **kwargs):
        if isinstance(mode, str):
            _record(file, mode)
        return real_io_open(file, mode, *args, **kwargs)

    builtins.open = io_open_hook
    io.open = io_open_hook


def source_reads() -> list[str]:
    """Source reads this gate is NOT allowed to make — the measurement, not an assertion.

    A source read is legitimate in exactly one place: resolving the wiring table (which
    maps interfaces to modules and carries no arity). A read of the declared wiring table
    is allowed ONCE and only in the wiring phase; everything else — a runtime module, a
    second read of the wiring table, the same file read while measuring — is a finding.
    """
    problems: list[str] = []
    # Occurrences, not distinct (path, phase) pairs: `_record` appends one entry per READ, so
    # a second read of the wiring table inside the SAME phase is visible. Deduplicating by
    # the pair would have hidden exactly that (an earlier version did), which would make the
    # 'exactly once' wording below a promise the code does not keep.
    seen_declared = 0
    for path, phase in READS:
        if not path.lower().endswith(_SOURCE_SUFFIXES):
            continue
        if os.path.basename(path) == DECLARED_SOURCE_READ:
            seen_declared += 1
            if phase != WIRING_PHASE or seen_declared > 1:
                problems.append(
                    f"{path} was read in phase {phase!r} (occurrence {seen_declared}); the wiring "
                    "table may be read exactly once, while resolving the wiring"
                )
            continue
        problems.append(f"{path} was read in phase {phase!r}")
    return problems


def read_report() -> list[str]:
    """Every recorded read, rendered for `--audit` (path<TAB>phase)."""
    return [f"{path}\t{phase}" for path, phase in READS]



# ---------------------------------------------------------------------------
# The implementation side: measured, never read. Node does the measuring.
# ---------------------------------------------------------------------------

# The probe is written to a temp directory and run by the gate, so no probe file lives in
# the tree — a stale copy could drift from the gate that uses it, and a fixture only has to
# copy the tree the gate reads.
#
# One probe, two tables. `spec.registry` measures the runtime through its registry module;
# `spec.mirrorSrc` measures the published mirror, which has no registry: every
# src/glue-<domain>.ts publishes its own INTERFACES table, so each is imported and the
# tables are merged. Both arms go through the same Function.length line below — there is
# no second way for an arity to enter this gate.
PROBE_SOURCE = r"""
import { register } from "node:module";
import { readFileSync, readdirSync } from "node:fs";
import { pathToFileURL } from "node:url";
import { join } from "node:path";

const spec = JSON.parse(readFileSync(process.argv[2], "utf8"));

// The runtime sources use bundler-style extensionless relative imports; the test suite
// teaches node the same trick (test/ts-resolve-hook.ts). Registered from a data: URL so
// this probe needs nothing beside it.
const hook = `
export async function resolve(specifier, context, nextResolve) {
  const relative = specifier.startsWith("./") || specifier.startsWith("../");
  const hasExtension = specifier.lastIndexOf(".") > specifier.lastIndexOf("/");
  if (relative && !hasExtension) {
    try {
      return await nextResolve(specifier + ".ts", context);
    } catch {
      // fall through to the default resolution / error
    }
  }
  return await nextResolve(specifier, context);
}
`;
register("data:text/javascript," + encodeURIComponent(hook), pathToFileURL(spec.root + "/").href);

function measure(table) {
  const entries = {};
  for (const [name, value] of Object.entries(table)) {
    entries[name] = typeof value === "function" ? value.length : null;
  }
  return entries;
}

if (spec.registry) {
  const registryModule = await import(spec.registry);
  const table = registryModule.INTERFACES;
  if (!table) throw new Error("the registry module exported no INTERFACES table");
  const out = {};
  for (const key of Object.keys(table)) out[key] = measure(table[key]);
  console.log(JSON.stringify({ ok: true, interfaces: out }));
} else {
  const files = readdirSync(spec.mirrorSrc)
    .filter((file) => file.startsWith("glue-") && file.endsWith(".ts"))
    .sort();
  const out = {};
  const sources = {};
  const duplicates = [];
  for (const file of files) {
    const mod = await import(pathToFileURL(join(spec.mirrorSrc, file)).href);
    const table = mod.INTERFACES;
    if (!table || typeof table !== "object") continue; // a stub domain publishes nothing to compare
    for (const key of Object.keys(table)) {
      if (key in out) {
        duplicates.push({ key, first: sources[key], again: file });
        continue; // the FIRST import stands; python reports the duplicate by name
      }
      out[key] = measure(table[key]);
      sources[key] = file;
    }
  }
  console.log(JSON.stringify({ ok: true, files, duplicates, interfaces: out, sources }));
}
"""


def run_probe(spec: dict[str, str], subject: str) -> dict:
    """Run the probe with `spec` and return its JSON payload, or raise GateError.

    `subject` names the implementation being measured in every refusal ('the runtime
    introspection', 'the mirror introspection'). Raises GateError when node cannot run: a
    gate that cannot measure must not report a verdict, and rc 1 is the only honest answer
    left.
    """
    with tempfile.TemporaryDirectory(prefix="tairitsu-wit-arity-") as scratch:
        probe = Path(scratch) / "probe.mjs"
        probe.write_text(PROBE_SOURCE, encoding="utf-8")
        spec_path = Path(scratch) / "spec.json"
        spec_path.write_text(
            json.dumps({"root": str(REPO_ROOT), **spec}), encoding="utf-8"
        )
        try:
            completed = subprocess.run(
                [NODE, "--experimental-strip-types", "--no-warnings", str(probe), str(spec_path)],
                cwd=str(REPO_ROOT),
                capture_output=True,
                text=True,
                timeout=NODE_TIMEOUT_SECONDS,
            )
        except FileNotFoundError as error:
            raise GateError(
                f"could not run {NODE!r} ({error}); the implementation side is measured by "
                "importing the modules, so this gate cannot run without node"
            ) from error
        except subprocess.TimeoutExpired as error:
            raise GateError(
                f"the {subject} introspection did not finish within {NODE_TIMEOUT_SECONDS}s"
            ) from error
    if completed.returncode != 0:
        raise GateError(
            f"the {subject} introspection failed "
            f"(node rc={completed.returncode}):\n{completed.stderr.strip()[:4000]}"
        )
    try:
        payload = json.loads(completed.stdout)
    except json.JSONDecodeError as error:
        raise GateError(
            f"the {subject} introspection printed no usable JSON: {completed.stdout[:400]!r}"
        ) from error
    interfaces = payload.get("interfaces")
    if not payload.get("ok") or not isinstance(interfaces, dict) or not interfaces:
        raise GateError(f"the {subject} introspection found no INTERFACES entries")
    return payload


def implementation_arities(registry: Path) -> dict[str, dict[str, int | None]]:
    """tairitsu-glue specifier -> export name -> Function.length, from the real registry table."""
    if not registry.is_file():
        raise GateError(f"the runtime registry {registry} does not exist; cannot introspect it")
    return run_probe({"registry": str(registry)}, "runtime")["interfaces"]


def mirror_implementation_arities() -> dict:
    """The mirror's merged INTERFACES tables, as the probe measured them.

    Returns the probe payload: `interfaces` (specifier -> export -> Function.length),
    `sources` (specifier -> the glue file that published it) and `duplicates` (a key two
    files declare). The mirror has no registry, so there is nothing to cross-check the
    imported tables against: this IS the mirror's wiring. A module that fails to import is a
    GateError (fail closed); a module that publishes no INTERFACES table is a stub domain
    with nothing to compare — not a finding, exactly like an op the runtime never implemented.
    """
    if not MIRROR_SRC.is_dir():
        raise GateError(
            f"the mirror source directory {MIRROR_SRC} does not exist; cannot introspect it"
        )
    payload = run_probe({"mirrorSrc": str(MIRROR_SRC)}, "mirror")
    duplicates = payload.get("duplicates")
    sources = payload.get("sources")
    if (
        not isinstance(duplicates, list)
        or not isinstance(sources, dict)
        or set(sources) != set(payload["interfaces"])
    ):
        raise GateError(
            "the mirror introspection did not say which glue file each interface came from"
        )
    return payload


# ---------------------------------------------------------------------------
# Allowances: direction-aware, and stale rows are findings.
# ---------------------------------------------------------------------------


def arity_allowances(path: Path) -> dict[str, tuple[str, str]]:
    """iface.op -> (relation, reason), from one implementation's wit-arity-allow.tsv.

    Strict on purpose: a missing column, an unknown relation or a placeholder reason is an
    error, not a default. An allowance nobody can read is not a record. The same reader
    serves both arms; only the file differs (the runtime's list, the mirror's own).
    """
    entries: dict[str, tuple[str, str]] = {}
    if not path.exists():
        raise GateError(f"{path} does not exist; the allowance list is the record of method")
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        parts = raw.split("\t")
        if len(parts) < 3:
            raise GateError(
                f"arity allowance line must be <iface>.<op> TAB relation TAB reason: {raw!r}"
            )
        key = parts[0].strip()
        relation = parts[1].strip()
        reason = "\t".join(parts[2:]).strip()
        if "." not in key:
            raise GateError(f"arity allowance key must be <iface>.<op>: {raw!r}")
        if relation not in RELATIONS:
            raise GateError(
                f"arity allowance relation must be one of {', '.join(RELATIONS)}: {raw!r}"
            )
        if len(reason) < MIN_ALLOWANCE_REASON:
            raise GateError(
                f"arity allowance reason is shorter than {MIN_ALLOWANCE_REASON} characters, "
                f"which makes it a placeholder rather than a record: {raw!r}"
            )
        if key in entries:
            raise GateError(f"duplicate arity allowance for {key}")
        entries[key] = (relation, reason)
    return entries


# ---------------------------------------------------------------------------
# The gate.
# ---------------------------------------------------------------------------


@dataclass(frozen=True)
class Finding:
    kind: str
    key: str
    detail: str

    def __str__(self) -> str:
        if self.kind == "arity-mismatch":
            return f"{self.key}: {self.detail}"
        if self.kind == "duplicate-table-key":
            return f"{self.key}: {self.detail}"
        if self.kind == "impl-not-a-function":
            # The noun (runtime / mirror) is chosen where the finding is raised, by the arm.
            return f"{self.key}: {self.detail}"
        if self.kind == "wit-unparseable":
            return self.detail
        if self.kind == "table-mismatch":
            return self.detail
        if self.kind == "stale-allowance":
            return f"stale allowance: {self.key} is allowed but {self.detail}"
        if self.kind == "count-pin":
            return self.detail
        if self.kind == "source-read":
            return f"source-read: {self.detail}"
        if self.kind == "export-unresolved":
            return f"{self.key}: {self.detail}"
        return f"{self.kind}: {self.key} ({self.detail})"


def _describe(wit_count: int, impl_length: int, relation: str, label: str) -> str:
    difference = abs(wit_count - impl_length)
    if relation == RELATION_IMPL_GT:
        return (
            f"the composed WIT declares {wit_count} parameter(s) and the {label} "
            f"implementation takes {impl_length}: jco passes all {wit_count} positionally, so "
            f"the adapter's last {difference} parameter(s) are always undefined"
        )
    return (
        f"the composed WIT declares {wit_count} parameter(s) and the {label} implementation "
        f"takes {impl_length}: jco passes all {wit_count} positionally, so the adapter drops "
        f"the last {difference} declared argument(s)"
    )


@dataclass(frozen=True)
class Summary:
    interfaces: int
    declared: int
    compared: int
    unimplemented: int
    allowances: int
    in_force: int
    wiring_failed: bool = False


def _resolve_export(export_name: str, op: str, exports: dict[str, int | None]) -> str | None:
    """Which key of the measured table answers for this op, or None when none does.

    The camelCase spelling is the one jco emits and the one the emitter ships, so it wins.
    The WIT kebab spelling is the only other documented one (a legal computed ESM key); it
    is returned so the caller can report a NAMED finding instead of letting the op
    silently leave the comparison.
    """
    if export_name in exports:
        return export_name
    if op in exports:
        return op
    return None


@dataclass(frozen=True)
class Arm:
    """One implementation of the composed world, measured the same way as the other.

    The words are not decoration. Every finding a reviewer reads names the implementation
    it is about, and the control suite under packages/browser-glue/test/ pins the runtime
    arm's wording — so the runtime's values here reproduce it byte for byte, and the
    mirror's differ from them by exactly one noun.
    """

    label: str  # the implementation a finding is about: 'runtime' or 'mirror'
    wiring: str  # what "wires" an interface for this arm
    pin_subject: str  # the compared-count pin's subject
    allowance_subject: str  # the allowance-count pin's subject
    expected_compared: int
    expected_allowed: int


RUNTIME_ARM = Arm(
    "runtime",
    "the registry",
    "the arity arm",
    "arity allowances",
    EXPECTED_ARITY_COMPARED,
    EXPECTED_ARITY_ALLOWED,
)
MIRROR_ARM = Arm(
    "mirror",
    "the mirror's INTERFACES tables",
    "the mirror arity arm",
    "mirror arity allowances",
    EXPECTED_MIRROR_ARITY_COMPARED,
    EXPECTED_MIRROR_ARITY_ALLOWED,
)

# A mirror table key that is not a tairitsu-glue specifier names no interface of the world,
# so none of its ops could ever be compared. The runtime's keys are checked by the ops gate
# against its own pattern; this is the mirror's equivalent, and a miss is a NAMED finding.
MIRROR_KEY_RE = re.compile(r"^@tairitsu-glue/([a-z0-9-]+)$")


def compare_arm(
    world: World,
    arm: Arm,
    wired: dict[str, str],
    implementations: dict[str, dict[str, int | None]],
    allowances: dict[str, tuple[str, str]],
) -> tuple[list[Finding], Summary]:
    """Compare one implementation's table with the composed world, and judge its allowances.

    Both arms run this SAME loop over the SAME parsed world; only the table, the allowance
    list and the pins differ. `wired` maps interface -> what wires it (a registry module for
    the runtime, the glue file for the mirror), and an interface in it that the measured
    table does not carry is a finding rather than a silent skip.
    """
    results: list[Finding] = []
    compared = 0
    unimplemented = 0
    declared_total = 0
    mismatched: set[str] = set()
    implemented: set[str] = set()
    in_force: set[str] = set()

    for iface in sorted(wired):
        specifier = f"@tairitsu-glue/{iface}"
        exports = implementations.get(specifier)
        if exports is None:
            results.append(
                Finding(
                    "table-mismatch",
                    iface,
                    f"{arm.wiring} wires {iface!r} but the imported INTERFACES table has no "
                    f"{specifier!r} entry — the introspection and the wiring disagree",
                )
            )
            continue
        declared = world.arities.get(iface)
        if declared is None:
            # Wired but declared by no interface (observers). That is a name gap the
            # surface/ops gates own; counting it here would duplicate their finding.
            continue
        # The op NAMES come from the ops gate (`declared_funcs`), because two answers to
        # "which funcs does this interface declare" would let an op drop out of the
        # comparison without either gate noticing. The COUNTS below are this file's own
        # parse, so a disagreement about which funcs exist is reported here instead of
        # silently shrinking the set.
        op_names = list(check_wit_ops.declared_funcs(iface))
        if set(op_names) != set(declared):
            only_declared = sorted(set(declared) - set(op_names))
            only_ops_gate = sorted(set(op_names) - set(declared))
            results.append(
                Finding(
                    "declaration-disagreement",
                    iface,
                    f"this gate and check_wit_ops.py disagree about the funcs of {iface!r}: "
                    f"this file parsed {only_declared or 'none'} that the ops gate does not "
                    f"report, and the ops gate reports {only_ops_gate or 'none'} that this file "
                    "did not parse — the arity comparison would silently cover a different set",
                )
            )
            continue
        declared_total += len(op_names)
        for op in sorted(op_names):
            key = f"{iface}.{op}"
            export_name = check_wit_ops.camel(op)
            # The probe answers with the table's own keys. jco's emitted name is the
            # camelCase of the WIT kebab name, but ESM also allows an adapter to be
            # exported under the kebab spelling (`export const ["remove-event-listener"]`,
            # a legal computed key). A lookup that only tried the camel spelling would
            # let such an op DROP OUT of the comparison with nothing naming it: the only
            # red would be the total register moving, and the pin's documented escape
            # hatch would then re-green the gate on an op it never compared. So a miss is
            # resolved explicitly, and a hit under the other documented spelling is a
            # NAMED finding.
            resolved = _resolve_export(export_name, op, exports)
            if resolved is None:
                unimplemented += 1
                continue
            if resolved != export_name:
                results.append(
                    Finding(
                        "export-unresolved",
                        key,
                        f"declared by the WIT and reachable in the {arm.label} table, but the "
                        f"arity arm cannot compare it: it looked for {export_name!r} (jco's "
                        f"camelCase) and found only {resolved!r}, so this op would vanish "
                        "from the comparison without this finding",
                    )
                )
                continue
            length = exports[export_name]
            if length is None:
                results.append(
                    Finding(
                        "impl-not-a-function",
                        key,
                        f"the {arm.label} table's {export_name!r} is not a function, so it has "
                        "no arity — an op that cannot be called is not an implementation",
                    )
                )
                continue
            implemented.add(key)
            compared += 1
            wit_count = declared[op]
            if length == wit_count:
                continue
            mismatched.add(key)
            relation = RELATION_IMPL_GT if length > wit_count else RELATION_IMPL_LT
            allowance = allowances.get(key)
            if allowance is None:
                results.append(
                    Finding("arity-mismatch", key, _describe(wit_count, length, relation, arm.label))
                )
                continue
            allowed_relation, _reason = allowance
            if allowed_relation != relation:
                results.append(
                    Finding(
                        "arity-mismatch",
                        key,
                        _describe(wit_count, length, relation, arm.label)
                        + f", but the allowance on this op covers {allowed_relation} only",
                    )
                )
                continue
            in_force.add(key)

    for key in sorted(allowances):
        iface, _, op = key.partition(".")
        label = f"arity-allow:{key}"
        if iface not in wired:
            results.append(
                Finding(
                    "stale-allowance",
                    label,
                    f"the interface is not wired by {arm.wiring} any more",
                )
            )
            continue
        declared = world.arities.get(iface)
        if declared is None:
            # Wired, but the composed WIT declares no such interface. An allowance here
            # describes an op of an interface that does not exist, so it is stale by
            # construction: it can never be in force, and leaving it would let the list
            # carry a row nothing can ever satisfy. (The interface's own absence is a
            # separate finding owned by the surface/ops gates; this one is about the row.)
            results.append(
                Finding(
                    "stale-allowance",
                    label,
                    f"the interface {iface!r} is wired but the composed WIT declares it "
                    "nowhere, so this allowance can never apply to a real op",
                )
            )
            continue
        if op not in declared:
            results.append(
                Finding(
                    "stale-allowance",
                    label,
                    "the composed WIT declares no such func any more — drop the line",
                )
            )
            continue
        if key not in implemented:
            results.append(
                Finding(
                    "stale-allowance",
                    label,
                    f"the {arm.label} does not implement it any more — an allowance can only "
                    "describe a measurement that exists",
                )
            )
            continue
        if key not in mismatched:
            results.append(
                Finding(
                    "stale-allowance",
                    label,
                    "the counts agree now (the implementation takes exactly what the WIT "
                    "declares) — drop the line",
                )
            )

    # Exact pins: a scan that silently stopped matching would compare ten ops and still
    # read green. Both numbers are printed so a change shows up in the diff of a run.
    if compared != arm.expected_compared:
        results.append(
            Finding(
                "count-pin",
                "compared",
                f"{arm.pin_subject} compared {compared} implemented ops, expected "
                f"{arm.expected_compared} — the comparison stopped covering what it used to "
                "(or the world grew). Update the pin in this file only with a reason in the PR",
            )
        )
    if len(allowances) != arm.expected_allowed:
        results.append(
            Finding(
                "count-pin",
                "allowances",
                f"{len(allowances)} {arm.allowance_subject} are on file, expected "
                f"{arm.expected_allowed} — the list can only shrink, so a changed size is a deliberate edit",
            )
        )

    return results, Summary(
        interfaces=len(wired),
        declared=declared_total,
        compared=compared,
        unimplemented=unimplemented,
        allowances=len(allowances),
        in_force=len(in_force),
    )


def findings() -> tuple[list[Finding], list[Summary]]:
    """Every finding across the arms that run, and one Summary per arm (the runtime first).

    The world is read and parsed ONCE here and handed to each arm: the two implementations
    are compared against the same arities or not at all. A tree whose WIT could not be read
    in full, or whose wiring was refused, stops here before either arm measures — and the
    count pins of neither arm fire for a comparison that never ran.
    """
    # The one source read this gate allows is the wiring table, resolved by
    # check_wit_ops.wired_interfaces(). Its phase is MEASURED: `_record` walks the live call
    # stack and attributes a read to the wiring phase only when that function is on it, so
    # no variable here can relabel a read. A second read, or a read of anything else, is a
    # finding regardless of how the surrounding code is written.
    results: list[Finding] = []
    # The WIT is read FIRST: its findings are richer than the wiring reader's (it names a
    # duplicate interface with BOTH line numbers), and a wiring refusal must not hide them.
    world = read_world()
    for problem in world.problems:
        results.append(Finding("wit-unparseable", "world", problem))

    # A world this gate could not read in full is not a world it can compare: a partially
    # parsed WIT makes every number below describe a different tree, and the wiring reader
    # (which re-parses the same files) would exit on the same shape. Report the parse
    # findings and stop, rather than measure a tree that is already known to be unreadable.
    if world.problems:
        return results, [
            Summary(
                interfaces=0,
                declared=0,
                compared=0,
                unimplemented=0,
                allowances=len(arity_allowances(ARITY_ALLOW)),
                in_force=0,
                wiring_failed=True,
            )
        ]

    # The reused wiring reader exits rather than guess on a shape it refuses (it now
    # refuses a duplicate interface instead of taking the first). That is a finding, not a
    # crash: losing the process to a SystemExit would hide every other reading below.
    try:
        wired = check_wit_ops.wired_interfaces()
    except SystemExit as error:
        results.append(Finding("wit-unparseable", "wiring", str(error)))
        # Nothing below can be judged without the wiring, and the count pins must NOT fire
        # here: they would report a comparison that never ran as a coverage regression.
        return results, [
            Summary(
                interfaces=0,
                declared=0,
                compared=0,
                unimplemented=0,
                allowances=len(arity_allowances(ARITY_ALLOW)),
                in_force=0,
                wiring_failed=True,
            )
        ]
    implementations = implementation_arities(REGISTRY)
    allowances = arity_allowances(ARITY_ALLOW)
    arm_results, runtime_summary = compare_arm(
        world, RUNTIME_ARM, wired, implementations, allowances
    )
    results.extend(arm_results)
    summaries = [runtime_summary]
    if not MIRROR:
        return results, summaries

    # The second arm, over the world parsed above and through the same comparison. Its
    # allowance list is the mirror's own: the runtime's stale arm would reject every row
    # for an op only the mirror implements, and the other way round.
    mirror = mirror_implementation_arities()
    for duplicate in mirror["duplicates"]:
        results.append(
            Finding(
                "duplicate-table-key",
                duplicate["key"],
                f"declared by both {duplicate['first']} and {duplicate['again']} in the "
                "mirror; the later import would shadow the earlier one's arity, so this gate "
                "refuses instead of picking one",
            )
        )
    mirror_wired: dict[str, str] = {}
    for key, source in mirror["sources"].items():
        match = MIRROR_KEY_RE.match(key)
        if match is None:
            results.append(
                Finding(
                    "table-key",
                    key,
                    f"published by the mirror's {source} but not a @tairitsu-glue/<interface> "
                    "specifier, so none of its ops can be compared with the world",
                )
            )
            continue
        mirror_wired[match.group(1)] = source
    mirror_allowances = arity_allowances(MIRROR_ARITY_ALLOW)
    arm_results, mirror_summary = compare_arm(
        world, MIRROR_ARM, mirror_wired, mirror["interfaces"], mirror_allowances
    )
    results.extend(arm_results)
    summaries.append(mirror_summary)
    return results, summaries


# ---------------------------------------------------------------------------
# The counter's own oracle: the WIT parameter counter, pinned on captured shapes.
# ---------------------------------------------------------------------------

# Shapes that pin the BODY reader, not just the counter: every func listed here must be
# found. This is the class that hid an op from two parsers at once — a column-0 block
# comment holding a closing brace truncated the interface body, so every func after it
# vanished while the gate read green. A counter-only assertion cannot see that (the params
# of the funcs it DOES find are still right), which is exactly why it is a separate list.
SELFTEST_BODIES: tuple[tuple[str, str, tuple[str, ...]], ...] = (
    ("a column-0 comment holding a closing brace",
     "    before: func(a: u64);\n/*\n}\n*/\n    after: func(a: u64, b: u64);",
     ("before", "after")),
    ("a column-0 line comment",
     "    before: func(a: u64);\n// a comment\n    after: func(b: u64);",
     ("before", "after")),
    ("a nested record before a func",
     "    record entry {\n        id: u64,\n    }\n    after: func(a: u64);",
     ("after",)),
    ("an indented comment holding a closing brace",
     "    before: func(a: u64);\n    /*\n    }\n    */\n    after: func(b: u64);",
     ("before", "after")),
)


def _selftest_interface(body: str) -> str:
    """A one-interface document, comment-stripped — exactly what the gate parses.

    Stripping here rather than inside the loop is deliberate: the shapes must travel the
    same route a real `.wit` file travels, or the self-test cannot pin the stripper.
    """
    return strip_wit_comments("interface selftest {\n" + body + "\n}\n")


# (label, body of the interface, expected parameter count). The body is the text BETWEEN the
# interface's braces, so the same interface_bodies -> function_arities path the gate uses is
# exercised here, not a private shortcut.
SELFTEST_SHAPES: tuple[tuple[str, str, int], ...] = (
    ("a two-parameter signature", "    f: func(a: u64, b: string);", 2),
    ("a nested generic type", "    f: func(rect: list<option<u64>>, flag: bool);", 2),
    (
        "a block comment holding a closing paren",
        "    f: func(target: u64, /* ) */ listener-id: u64);",
        2,
    ),
    (
        "a line comment holding a comma",
        "    f: func(target: u64, // x, y\n        listener-id: u64);",
        2,
    ),
    (
        "a list spread over lines with a trailing comma",
        "    f: func(\n        a: u64,\n        b: string,\n    );",
        2,
    ),
    ("a record-typed parameter", "    f: func(entry: mutation-entry, other: u64);", 2),
    (
        "a parameter list on the next line",
        "    f: func(\n        a: u64,\n        b: string\n    );",
        2,
    ),
    ("a bare func, which is the ONLY zero-parameter shape", "    f: func;", 0),
    ("a bare func with no parameter list", "    f: func;", 0),
    ("a generic type holding a comma", "    f: func(pair: tuple<u64, string>, flag: bool);", 2),
    ("an option of a record", "    f: func(options: option<mutation-entry>);", 1),
    ("a block comment holding a comma", "    f: func(/* a, b */ only: u64);", 1),
    ("a result type after the list", "    f: func(a: u64) -> result<string, string>;", 1),
    (
        "three params, one per line, no trailing comma",
        "    f: func(\n        a: u64,\n        b: u64,\n        c: u64\n    );",
        3,
    ),
    # The shape that hid an op from TWO parsers at once: a block comment at column 0
    # holding a closing brace. Comments are stripped before anything is balanced, so the
    # func AFTER the comment is still found and still counted. `f` is the first one.
    ("a column-0 comment holding a closing brace",
     "    f: func(a: u64, b: u64);\n/*\n}\n*/\n    after: func(a: u64);",
     2),
)

# Shapes the counter must REFUSE rather than count. Each is a guess in disguise, and every
# one of them is a way the earlier TypeScript lexer read green over a real defect.
SELFTEST_REFUSALS: tuple[tuple[str, str], ...] = (
    ("an unterminated block comment", "    f: func(a: u64, /* oops ), b: u64);"),
    ("a brace inside a parameter list", "    f: func(a: u64, b: record { x: u64 });"),
    ("an unmatched type close", "    f: func(a: u64 >, b: u64);"),
    ("a parameter list that never closes", "    f: func(a: u64, b: u64;"),
    ("a func followed by neither a list nor a semicolon", "    f: func oops;"),
)


def selftest() -> int:
    """Run the WIT parameter counter over captured shapes; reads no repo file.

    The counter is the only arithmetic this gate does, so a systematic off-by-one that moved
    both sides together would turn every mismatch into an agreement. The shapes below are
    measured behaviour, not wishes: if one flips, this gate's verdicts are no longer
    trustworthy and --check says so before it measures anything.
    """
    failures: list[str] = []

    # The shapes go through the SAME path the gate takes — comment stripping included.
    # Routing them around `strip_wit_comments` would have let the column-0 brace shape
    # "pass" on a raw text slice while the real reader still truncated on it.
    for label, body, expected in SELFTEST_SHAPES:
        try:
            bodies = interface_bodies(_selftest_interface(body))
            arities, problems = function_arities("selftest", bodies.get("selftest", ""))
        except WitParseError as error:
            failures.append(f"{label}: refused ({error}), wanted a count of {expected}")
            continue
        if problems:
            failures.append(f"{label}: reported {problems!r}, wanted a count of {expected}")
            continue
        actual = arities.get("f")
        if actual != expected:
            failures.append(f"{label}: got {actual!r}, wanted {expected!r}")

    # The body reader: every func must survive, or the gate cannot compare it at all.
    for label, body, expected_names in SELFTEST_BODIES:
        try:
            bodies = interface_bodies(_selftest_interface(body))
            arities, problems = function_arities("selftest", bodies.get("selftest", ""))
        except WitParseError as error:
            failures.append(f"{label}: refused ({error}), wanted the funcs {expected_names}")
            continue
        if problems:
            failures.append(f"{label}: reported {problems!r}, wanted the funcs {expected_names}")
            continue
        actual_names = tuple(sorted(arities))
        wanted_names = tuple(sorted(expected_names))
        if actual_names != wanted_names:
            failures.append(
                f"{label}: the body reader found {actual_names}, wanted {wanted_names} — a"
                " func after a comment or a nested type disappeared from the parse"
            )

    for label, body in SELFTEST_REFUSALS:
        try:
            bodies = interface_bodies(_selftest_interface(body))
            _arities, problems = function_arities("selftest", bodies.get("selftest", ""))
        except WitParseError:
            continue
        if not problems:
            failures.append(f"{label}: counted instead of failing closed")

    if failures:
        print(
            f"selftest FAILED ({len(failures)} of the captured shapes disagree):",
            file=sys.stderr,
        )
        for failure in failures:
            print(f"  - {failure}", file=sys.stderr)
        return 1
    print(
        "selftest ok: the WIT parameter counter still produces every captured verdict "
        f"({len(SELFTEST_SHAPES)} shapes, {len(SELFTEST_BODIES)} body shapes, "
        f"{len(SELFTEST_REFUSALS)} refusals)"
    )
    # The token: --check does not trust that it called selftest(), it requires the evidence
    # that a run actually produced. Deleting the call, short-circuiting it (`and False`),
    # or stubbing the body all leave the token at None, so the gate goes red instead of
    # measuring a tree with an unverified counter. The suite exercised exactly that hole:
    # with the self-test skipped the gate still read green and only the suite noticed,
    # which made `just wit-arity-check` weaker than its docstring claimed.
    global SELFTEST_TOKEN
    SELFTEST_TOKEN = (len(SELFTEST_SHAPES), len(SELFTEST_BODIES), len(SELFTEST_REFUSALS))
    return 0


# ---------------------------------------------------------------------------
# Entry points.
# ---------------------------------------------------------------------------


def list_pairs(only_compared: bool = False) -> int:
    """Every iface.op the gate examines, with both counts — for diffing a run.

    `only_compared=True` is the pin's number: the ops the arity arm actually compared.
    Without the flag the unimplemented ops are listed too, which is useful for diffing
    the world but is NOT the number EXPECTED_ARITY_COMPARED holds — that distinction is
    why this flag exists (the how-to-update note used to point at the full listing,
    which yields 644 rather than 364). With --mirror the listing is the mirror arm's, and
    the pin it yields is EXPECTED_MIRROR_ARITY_COMPARED.
    """
    world = read_world()
    if MIRROR:
        mirror = mirror_implementation_arities()
        implementations = mirror["interfaces"]
        wired = {
            MIRROR_KEY_RE.match(key).group(1): source
            for key, source in mirror["sources"].items()
            if MIRROR_KEY_RE.match(key) is not None
        }
        allowances = arity_allowances(MIRROR_ARITY_ALLOW)
    else:
        wired = check_wit_ops.wired_interfaces()
        implementations = implementation_arities(REGISTRY)
        allowances = arity_allowances(ARITY_ALLOW)
    for iface in sorted(wired):
        declared = world.arities.get(iface)
        if declared is None:
            continue
        exports = implementations.get(f"@tairitsu-glue/{iface}", {})
        for op in sorted(declared):
            export_name = check_wit_ops.camel(op)
            if export_name not in exports:
                if not only_compared:
                    print(f"{iface}\t{op}\t-\t{declared[op]}\tunimplemented")
                continue
            length = exports[export_name]
            if length == declared[op]:
                verdict = "ok"
            elif f"{iface}.{op}" in allowances:
                verdict = "allow-" + allowances[f"{iface}.{op}"][0]
            elif length is None:
                verdict = "not-a-function"
            else:
                verdict = "mismatch"
            print(f"{iface}\t{op}\t{length}\t{declared[op]}\t{verdict}")
    return 0


def audit() -> int:
    """Print every file this gate read, and fail if any of them is source.

    The measured form of "the implementation side is never read from source": a caller
    can diff this list, and the suite asserts the source part is empty on a real run.
    """
    _install_read_audit()
    try:
        findings()
    except GateError as error:
        print(f"WIT arity gate failed: {error}", file=sys.stderr)
        return 1
    for path, phase in sorted(READS):
        print(f"{os.path.relpath(path, REPO_ROOT)}\t{phase}")
    # to STDOUT: this command prints an inventory, so its output has to stand alone.
    print(
        "boundary: the audit hooks io.open/builtins.open (the primitives Path.read_text and "
        "Path.read_bytes both use). A read through os.open + os.read would NOT be recorded; "
        "no code here does that, and the threat this guards against (reading a module's "
        "parameter list as text) goes through open/read_text."
    )
    read = source_reads()
    if read:
        print("source-read: this gate read source files it must not read:", file=sys.stderr)
        for problem in read:
            print(f"  - {problem}", file=sys.stderr)
        return 1
    distinct = len({path for path, _phase in READS})
    print(
        f"reads {len(READS)} ({distinct} distinct files); the only source read is the wiring "
        "table, and it is read once"
    )
    return 0


def check() -> int:
    _install_read_audit()

    # The self-test runs FIRST: a counter that cannot tell 1 from 2 makes every finding
    # below meaningless, and the cheapest way to keep it honest is to require it to agree
    # with its captured shapes before it measures the tree.
    if selftest() != 0:
        print(
            "WIT arity gate failed: the parameter counter no longer matches its shapes",
            file=sys.stderr,
        )
        return 1
    # The self-test must have RUN, not merely returned 0: the token is produced only by a
    # completed run, so a skipped or stubbed call is red here rather than only in the suite.
    if SELFTEST_TOKEN is None:
        print(
            "WIT arity gate failed: the self-test did not run, so the parameter counter is "
            "unverified and no verdict below it is worth anything",
            file=sys.stderr,
        )
        return 1

    try:
        results, summaries = findings()
    except GateError as error:
        print(f"WIT arity gate failed: {error}", file=sys.stderr)
        return 1

    # The mechanism guard, measured not asserted: if this process read a source file, the
    # implementation side is not being measured any more and every number above is suspect.
    read = source_reads()
    if read:
        results = list(results) + [
            Finding(
                "source-read",
                "runtime-source",
                "this gate READ source it must not read. The implementation side is measured "
                "by node importing the modules and reading Function.length, so any runtime "
                "source read is a second, unmeasured path for an arity to enter: "
                + " | ".join(read),
            )
        ]

    if results:
        print("WIT arity gate failed:", file=sys.stderr)
        for finding in results:
            print(f"  - {finding}", file=sys.stderr)
        return 1

    summary = summaries[0]
    print(
        f"WIT arity OK: {summary.interfaces} wired interfaces, "
        f"{summary.declared} declared ops ({summary.compared} compared with the runtime table, "
        f"{summary.unimplemented} not implemented), "
        f"{summary.allowances} arity allowances ({summary.in_force}/{summary.allowances} in "
        "force), 0 unparseable WIT parameter lists"
    )
    if len(summaries) > 1:
        # The mirror arm ran and was green too; it reports its own counts, because its
        # coverage is not the runtime's (the mirror does not publish every interface).
        mirror_summary = summaries[1]
        print(
            f"WIT arity OK (mirror): {mirror_summary.interfaces} table interfaces, "
            f"{mirror_summary.declared} declared ops ({mirror_summary.compared} compared with "
            f"the mirror tables, {mirror_summary.unimplemented} not implemented), "
            f"{mirror_summary.allowances} mirror arity allowances "
            f"({mirror_summary.in_force}/{mirror_summary.allowances} in force), 0 unparseable "
            "WIT parameter lists"
        )
    return 0


def main() -> int:
    global MIRROR
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--check", action="store_true", help="enforce (runs the self-test first)")
    group.add_argument("--selftest", action="store_true", help="pin the WIT parameter counter")
    group.add_argument("--list", action="store_true", help="print every declared op")
    group.add_argument(
        "--list-compared",
        action="store_true",
        help="print only the ops the arity arm actually compared (the pin's number)",
    )
    group.add_argument(
        "--audit",
        action="store_true",
        help="print every file this gate read; the source-read claim, measured",
    )
    parser.add_argument(
        "--mirror",
        action="store_true",
        help=(
            "also measure the published npm mirror "
            "(packages/npm/celestia-tairitsu-web-glue) against the same composed WIT; "
            "just wit-arity-check runs --check with it"
        ),
    )
    args = parser.parse_args()
    MIRROR = args.mirror

    if args.selftest:
        return selftest()
    if args.list:
        return list_pairs(only_compared=False)
    if args.list_compared:
        return list_pairs(only_compared=True)
    if args.audit:
        return audit()
    return check()


if __name__ == "__main__":
    sys.exit(main())
