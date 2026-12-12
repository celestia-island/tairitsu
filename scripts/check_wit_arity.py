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
'length' is the number of parameters before the first default or rest parameter, which is
the right notion for this contract: jco passes every declared argument positionally, so an
extra DECLARED parameter is the defect (it can only ever be undefined) and a trailing
omitted optional is legal (it is simply never passed). A default or rest parameter is
therefore invisible to 'length' — the one place where 'length' differs from the source
text — and the difference runs in the safe direction: it cannot invent an arity the guest
does not pass.

THE WIT SIDE IS THE ONLY THING PARSED, AND IT IS SMALL
======================================================
WIT has no strings, no regex literals and no arrow types, so its lexing is three rules:
skip line comments, skip block comments, and balance. Interface bodies are found by
balanced braces; each func head is balanced over parens and angle brackets, so
'list<option<u64>>' and 'tuple<u64, string>' are one parameter each; a comma outside both
(relative to the list being scanned) separates parameters. Anything this does not model — an
unterminated comment, a brace inside a parameter list, an unmatched angle close, a missing
closing paren — is a FINDING naming the function: fail closed, never guess a count.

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
* It does not scan the second, published implementation under
  packages/npm/celestia-tairitsu-web-glue/ (tracked in #219). That is a known uncovered
  surface, stated in the PR body rather than assumed away.

Usage:
    python3 scripts/check_wit_arity.py --check     # the gate (runs --selftest first)
    python3 scripts/check_wit_arity.py --selftest  # the WIT parameter counter, on shapes
    python3 scripts/check_wit_arity.py --list      # every compared pair, for diffing
"""

from __future__ import annotations

import argparse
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
#   1. run 'python3 scripts/check_wit_arity.py --list | wc -l' for the pair count and the
#      row count of packages/browser-glue/wit-arity-allow.tsv (both are also printed by the
#      failing finding itself);
#   2. account for EVERY digit of the difference in the PR body: a new op implemented, an
#      allowance added, an interface wired — or a scan that broke;
#   3. only then change the constant.
EXPECTED_ARITY_COMPARED = 309
EXPECTED_ARITY_ALLOWED = 3

# A reason shorter than this is a placeholder, and a placeholder is how an allowance list
# rots: it records that somebody knew, not what they knew.
MIN_ALLOWANCE_REASON = 20

RELATION_IMPL_LT = "impl-lt-wit"
RELATION_IMPL_GT = "impl-gt-wit"
RELATIONS = (RELATION_IMPL_LT, RELATION_IMPL_GT)

WIT_INTERFACE_RE = re.compile(r"^interface\s+([a-z0-9-]+)\s*\{", re.MULTILINE)
# Anchored at a line start with indentation: a func inside a 'type x = func(...)' alias (or
# a resource declaration) is not an interface func and must not be counted as one.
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


def interface_bodies(text: str) -> dict[str, str]:
    """interface name -> its body, by balanced braces (raises on imbalance)."""
    bodies: dict[str, str] = {}
    for match in WIT_INTERFACE_RE.finditer(text):
        start = match.end() - 1  # the opening brace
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
            raise WitParseError(
                f"interface {match.group(1)!r} is never closed",
                text.count("\n", 0, start) + 1,
            )
        bodies.setdefault(match.group(1), text[start + 1 : index])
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
        while cursor < len(body) and body[cursor] in " \t":
            cursor += 1
        # 'f: func;' declares a function with no parameters; WIT allows it.
        if cursor >= len(body) or body[cursor] != "(":
            arities[name] = 0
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
        text = path.read_text(encoding="utf-8", errors="replace")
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
# The implementation side: measured, never read. Node does the measuring.
# ---------------------------------------------------------------------------

# The probe is written to a temp directory and run by the gate, so no probe file lives in
# the tree — a stale copy could drift from the gate that uses it, and a fixture only has to
# copy the tree the gate reads.
PROBE_SOURCE = r"""
import { register } from "node:module";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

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

const registryModule = await import(spec.registry);
const table = registryModule.INTERFACES;
if (!table) throw new Error("the registry module exported no INTERFACES table");
const out = {};
for (const key of Object.keys(table)) {
  const entries = {};
  for (const [name, value] of Object.entries(table[key])) {
    entries[name] = typeof value === "function" ? value.length : null;
  }
  out[key] = entries;
}
console.log(JSON.stringify({ ok: true, interfaces: out }));
"""


def implementation_arities(registry: Path) -> dict[str, dict[str, int | None]]:
    """tairitsu-glue specifier -> export name -> Function.length, from the real table.

    Raises GateError when node cannot run: a gate that cannot measure must not report a
    verdict, and rc 1 is the only honest answer left.
    """
    if not registry.is_file():
        raise GateError(f"the runtime registry {registry} does not exist; cannot introspect it")
    with tempfile.TemporaryDirectory(prefix="tairitsu-wit-arity-") as scratch:
        probe = Path(scratch) / "probe.mjs"
        probe.write_text(PROBE_SOURCE, encoding="utf-8")
        spec_path = Path(scratch) / "spec.json"
        spec_path.write_text(
            json.dumps({"root": str(REPO_ROOT), "registry": str(registry)}), encoding="utf-8"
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
                "importing the runtime modules, so this gate cannot run without node"
            ) from error
        except subprocess.TimeoutExpired as error:
            raise GateError(
                f"the runtime introspection did not finish within {NODE_TIMEOUT_SECONDS}s"
            ) from error
    if completed.returncode != 0:
        raise GateError(
            "the runtime introspection failed "
            f"(node rc={completed.returncode}):\n{completed.stderr.strip()[:4000]}"
        )
    try:
        payload = json.loads(completed.stdout)
    except json.JSONDecodeError as error:
        raise GateError(
            f"the runtime introspection printed no usable JSON: {completed.stdout[:400]!r}"
        ) from error
    interfaces = payload.get("interfaces")
    if not payload.get("ok") or not isinstance(interfaces, dict) or not interfaces:
        raise GateError("the runtime introspection found no INTERFACES entries")
    return interfaces


# ---------------------------------------------------------------------------
# Allowances: direction-aware, and stale rows are findings.
# ---------------------------------------------------------------------------


def arity_allowances() -> dict[str, tuple[str, str]]:
    """iface.op -> (relation, reason), from wit-arity-allow.tsv.

    Strict on purpose: a missing column, an unknown relation or a placeholder reason is an
    error, not a default. An allowance nobody can read is not a record.
    """
    entries: dict[str, tuple[str, str]] = {}
    if not ARITY_ALLOW.exists():
        raise GateError(f"{ARITY_ALLOW} does not exist; the allowance list is the record of method")
    for raw in ARITY_ALLOW.read_text(encoding="utf-8").splitlines():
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
        if self.kind == "impl-not-a-function":
            return (
                f"{self.key}: the runtime table's {self.detail!r} is not a function, so it has "
                "no arity — an op that cannot be called is not an implementation"
            )
        if self.kind == "wit-unparseable":
            return self.detail
        if self.kind == "table-mismatch":
            return self.detail
        if self.kind == "stale-allowance":
            return f"stale allowance: {self.key} is allowed but {self.detail}"
        if self.kind == "count-pin":
            return self.detail
        return f"{self.kind}: {self.key} ({self.detail})"


def _describe(wit_count: int, impl_length: int, relation: str) -> str:
    difference = abs(wit_count - impl_length)
    if relation == RELATION_IMPL_GT:
        return (
            f"the composed WIT declares {wit_count} parameter(s) and the runtime "
            f"implementation takes {impl_length}: jco passes all {wit_count} positionally, so "
            f"the adapter's last {difference} parameter(s) are always undefined"
        )
    return (
        f"the composed WIT declares {wit_count} parameter(s) and the runtime implementation "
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


def findings() -> tuple[list[Finding], Summary]:
    wired = check_wit_ops.wired_interfaces()
    implementations = implementation_arities(REGISTRY)
    world = read_world()
    allowances = arity_allowances()

    results: list[Finding] = []
    for problem in world.problems:
        results.append(Finding("wit-unparseable", "world", problem))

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
                    f"the registry wires {iface!r} but the imported INTERFACES table has no "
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
            if export_name not in exports:
                unimplemented += 1
                continue
            length = exports[export_name]
            if length is None:
                results.append(Finding("impl-not-a-function", key, export_name))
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
                    Finding("arity-mismatch", key, _describe(wit_count, length, relation))
                )
                continue
            allowed_relation, _reason = allowance
            if allowed_relation != relation:
                results.append(
                    Finding(
                        "arity-mismatch",
                        key,
                        _describe(wit_count, length, relation)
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
                    "the interface is not wired by the registry any more",
                )
            )
            continue
        declared = world.arities.get(iface)
        if declared is None:
            # Wired, undeclared interface: the surface/ops gates own the name gap, so an
            # allowance here cannot be judged — and cannot silently pass either, because the
            # interface's absence is already red elsewhere.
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
                    "the runtime does not implement it any more — an allowance can only "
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

    if compared != EXPECTED_ARITY_COMPARED:
        results.append(
            Finding(
                "count-pin",
                "compared",
                f"the arity arm compared {compared} implemented ops, expected "
                f"{EXPECTED_ARITY_COMPARED} — the comparison stopped covering what it used to "
                "(or the world grew). Update the pin in this file only with a reason in the PR",
            )
        )
    if len(allowances) != EXPECTED_ARITY_ALLOWED:
        results.append(
            Finding(
                "count-pin",
                "allowances",
                f"{len(allowances)} arity allowances are on file, expected "
                f"{EXPECTED_ARITY_ALLOWED} — the list can only shrink, so a changed size is a deliberate edit",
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


# ---------------------------------------------------------------------------
# The counter's own oracle: the WIT parameter counter, pinned on captured shapes.
# ---------------------------------------------------------------------------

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
    ("an empty parameter list", "    f: func();", 0),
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
)

# Shapes the counter must REFUSE rather than count. Each is a guess in disguise, and every
# one of them is a way the earlier TypeScript lexer read green over a real defect.
SELFTEST_REFUSALS: tuple[tuple[str, str], ...] = (
    ("an unterminated block comment", "    f: func(a: u64, /* oops ), b: u64);"),
    ("a brace inside a parameter list", "    f: func(a: u64, b: record { x: u64 });"),
    ("an unmatched type close", "    f: func(a: u64 >, b: u64);"),
    ("a parameter list that never closes", "    f: func(a: u64, b: u64;"),
)


def selftest() -> int:
    """Run the WIT parameter counter over captured shapes; reads no repo file.

    The counter is the only arithmetic this gate does, so a systematic off-by-one that moved
    both sides together would turn every mismatch into an agreement. The shapes below are
    measured behaviour, not wishes: if one flips, this gate's verdicts are no longer
    trustworthy and --check says so before it measures anything.
    """
    failures: list[str] = []

    for label, body, expected in SELFTEST_SHAPES:
        try:
            bodies = interface_bodies("interface selftest {\n" + body + "\n}\n")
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

    for label, body in SELFTEST_REFUSALS:
        try:
            bodies = interface_bodies("interface selftest {\n" + body + "\n}\n")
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
        f"({len(SELFTEST_SHAPES)} shapes, {len(SELFTEST_REFUSALS)} refusals)"
    )
    return 0


# ---------------------------------------------------------------------------
# Entry points.
# ---------------------------------------------------------------------------


def list_pairs() -> int:
    """Every iface.op the gate examines, with both counts — for diffing a run."""
    wired = check_wit_ops.wired_interfaces()
    implementations = implementation_arities(REGISTRY)
    world = read_world()
    allowances = arity_allowances()
    for iface in sorted(wired):
        declared = world.arities.get(iface)
        if declared is None:
            continue
        exports = implementations.get(f"@tairitsu-glue/{iface}", {})
        for op in sorted(declared):
            export_name = check_wit_ops.camel(op)
            if export_name not in exports:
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


def check() -> int:
    # The self-test runs FIRST: a counter that cannot tell 1 from 2 makes every finding
    # below meaningless, and the cheapest way to keep it honest is to require it to agree
    # with its captured shapes before it measures the tree.
    if selftest() != 0:
        print(
            "WIT arity gate failed: the parameter counter no longer matches its shapes",
            file=sys.stderr,
        )
        return 1

    try:
        results, summary = findings()
    except GateError as error:
        print(f"WIT arity gate failed: {error}", file=sys.stderr)
        return 1

    if results:
        print("WIT arity gate failed:", file=sys.stderr)
        for finding in results:
            print(f"  - {finding}", file=sys.stderr)
        return 1

    print(
        f"WIT arity OK: {summary.interfaces} wired interfaces, "
        f"{summary.declared} declared ops ({summary.compared} compared with the runtime table, "
        f"{summary.unimplemented} not implemented), "
        f"{summary.allowances} arity allowances ({summary.in_force}/{summary.allowances} in "
        "force), 0 unparseable WIT parameter lists"
    )
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--check", action="store_true", help="enforce (runs the self-test first)")
    group.add_argument("--selftest", action="store_true", help="pin the WIT parameter counter")
    group.add_argument("--list", action="store_true", help="print every compared pair")
    args = parser.parse_args()

    if args.selftest:
        return selftest()
    if args.list:
        return list_pairs()
    return check()


if __name__ == "__main__":
    sys.exit(main())
