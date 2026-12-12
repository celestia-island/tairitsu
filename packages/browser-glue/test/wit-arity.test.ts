/**
 * The WIT arity gate (scripts/check_wit_arity.py), driven against fixtures so it is
 * pinned to be able to FAIL.
 *
 * Why this file exists
 * --------------------
 * jco calls an imported WIT function with exactly the declared arity, so an adapter with
 * one extra parameter binds the guest's arguments to the wrong names and leaves its own
 * last parameter undefined. That is the real incident behind this gate:
 * "event-target.remove-event-listener" declares "(target, listener-id)" and the adapter
 * was written with three parameters, so the listener id bound to "eventType", the third
 * parameter was undefined, the call returned ok — and nothing was ever detached.
 *
 * An earlier attempt (PR #206, closed) tried to read the adapter's parameter list out of
 * the TypeScript source and grew a hand-written lexer; four review rounds each found
 * another shape it mis-read. This gate measures the implementation instead: it imports
 * the real runtime modules under node --experimental-strip-types and reads
 * Function.length off the real INTERFACES table. Only the WIT is parsed, and WIT has no
 * strings, no regex literals and no arrow types.
 *
 * The tests below are two kinds: an implementation-side control for every failure mode
 * the gate reports (a wrong count, a missing allowance, a wrong direction, a stale row, a
 * broken pin), and a WIT-side control that puts a closing paren inside a block comment and
 * requires the count to stay correct — the shape that made the earlier attempt miscount.
 *
 * MUT: ids name the mutation each test pins; they match the table in the PR body.
 *
 * Run with: npm run test
 */

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const PKG = join(HERE, "..");
const REPO = join(PKG, "..", "..");
const GATE = join(REPO, "scripts", "check_wit_arity.py");
const OPS_GATE = join(REPO, "scripts", "check_wit_ops.py");
const RUNTIME_DIR = join(PKG, "src", "runtime");
const WIT_DIR = join(REPO, "packages", "browser-worlds", "wit", "composed");
const ALLOW = join(PKG, "wit-arity-allow.tsv");

/** Run a python script and return its exit code plus everything it printed. */
function runPython(args, options = {}) {
  try {
    const out = execFileSync("python3", args, {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
      ...options,
    });
    return { rc: 0, out };
  } catch (error) {
    return { rc: error.status, out: String(error.stdout || "") + String(error.stderr || "") };
  }
}

/**
 * Run the gate against a throwaway copy of the tree with one edit applied.
 *
 * The fixture carries exactly what the gate reads: the two scripts (the arity gate imports
 * the ops gate for its registry reader — copying it proves that reuse resolves through the
 * fixture and that no path is hard-coded to the real checkout), the whole runtime source
 * tree (the introspection imports the registry, which imports every module), the composed
 * WIT and the allowance file. The composed WIT MIRROR is not needed: this gate reads the
 * single source, and mirror byte-equality is check_wit_ops.py's finding.
 */
function runGateAgainst(mutate) {
  const root = mkdtempSync(join(tmpdir(), "tairitsu-arity-gate-"));
  try {
    const copy = (from, to) => {
      mkdirSync(dirname(to), { recursive: true });
      writeFileSync(to, readFileSync(from));
    };
    copy(GATE, join(root, "scripts", "check_wit_arity.py"));
    copy(OPS_GATE, join(root, "scripts", "check_wit_ops.py"));
    cpSync(RUNTIME_DIR, join(root, "packages", "browser-glue", "src", "runtime"), {
      recursive: true,
    });
    const witCopy = join(root, "packages", "browser-worlds", "wit", "composed");
    mkdirSync(witCopy, { recursive: true });
    for (const file of readdirSync(WIT_DIR)) {
      if (file.endsWith(".wit")) copy(join(WIT_DIR, file), join(witCopy, file));
    }
    copy(ALLOW, join(root, "packages", "browser-glue", "wit-arity-allow.tsv"));

    mutate(root);
    return runPython([join(root, "scripts", "check_wit_arity.py"), "--check"], { cwd: root });
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

/** Replace one occurrence of a needle, asserting the fixture actually found it. */
function patch(path, needle, replacement) {
  const source = readFileSync(path, "utf8");
  assert.ok(source.includes(needle), "the fixture must find the edit target in " + path);
  const next = source.replace(needle, replacement);
  assert.notEqual(next, source, "the mutation must actually change " + path);
  writeFileSync(path, next);
}

const fixture = (root, ...rest) => join(root, "packages", ...rest);
const runtimeFile = (root, name) => fixture(root, "browser-glue", "src", "runtime", name);
const allowFile = (root) => fixture(root, "browser-glue", "wit-arity-allow.tsv");
const witFile = (root, name) => fixture(root, "browser-worlds", "wit", "composed", name);
const gateFile = (root) => join(root, "scripts", "check_wit_arity.py");

// ---------------------------------------------------------------------------
// The gate's own contract, on the tree as it stands.
// ---------------------------------------------------------------------------

test("check_wit_arity.py: green on the tree as it stands, and it says what it compared", () => {
  const { rc, out } = runPython([GATE, "--check"], { cwd: REPO });
  assert.equal(rc, 0, "the gate must be green on master; got: " + out);
  // The self-test runs at the START of --check: a counter that cannot tell 1 from 2 makes
  // every verdict below meaningless, so a green run has to show that it ran.
  assert.match(out, /selftest ok: the WIT parameter counter still produces every captured verdict/);
  assert.match(
    out,
    /WIT arity OK: 27 wired interfaces, 589 declared ops \(309 compared with the runtime table, 280 not implemented\), 3 arity allowances \(3\/3 in force\), 0 unparseable WIT parameter lists/,
    "the summary line is the artifact a reviewer reads; got: " + out,
  );
});

test("check_wit_arity.py: the gate reuses the ops gate's registry reader (no second copy)", () => {
  // The wiring question ("which interfaces are wired, and to which module") has exactly one
  // answer in this tree. A copy here would drift, and the two gates would then disagree
  // about which ops exist while both reading green.
  // MUT: registry-reader-copied
  const source = readFileSync(GATE, "utf8");
  assert.match(source, /^import check_wit_ops/m, "the gate must import the ops gate for its reader");
  assert.doesNotMatch(
    source,
    /REGISTRY_KEY_RE|def wired_interfaces|def module_exports/,
    "a copied reader is a second source of truth; import the one in check_wit_ops.py",
  );
});

test("check_wit_arity.py: the implementation side is measured, never read from source", () => {
  // The whole point of this design: no TypeScript lexing. The gate must reach the runtime
  // through node and Function.length, and must not read a runtime module's text at all.
  // MUT: typescript-lexer-reintroduced
  const source = readFileSync(GATE, "utf8");
  assert.match(source, /-experimental-strip-types/, "the introspection must run node's type stripper");
  assert.match(source, /value\.length/, "the arity must come from Function.length");
  assert.doesNotMatch(
    source,
    /RUNTIME_DIR/,
    "reading the runtime directory means parsing TypeScript, the approach this gate replaces",
  );
});

// ---------------------------------------------------------------------------
// The baseline: a mutation test that starts from a red fixture proves nothing.
// ---------------------------------------------------------------------------

test("check_wit_arity.py: the fixture is GREEN before any mutation (no vacuous pass)", () => {
  // Every mutation test below asserts rc === 1. That assertion is worthless unless the
  // same fixture is rc === 0 with NO mutation applied — otherwise a missing file, a broken
  // introspection or a stale allowance makes the gate red for an unrelated reason and all
  // the tests below pass while proving nothing.
  // MUT: fixture-baseline-green
  const baseline = runGateAgainst(() => {});
  assert.equal(baseline.rc, 0, "the unmutated fixture must pass; got: " + baseline.out);
  assert.match(baseline.out, /WIT arity OK: 27 wired interfaces/);
});

// ---------------------------------------------------------------------------
// Implementation side: the count itself.
// ---------------------------------------------------------------------------

test("check_wit_arity.py: a 3-ary removeEventListener turns the gate RED (the real incident)", () => {
  // The negative control for this whole change: restore the exact defect #220 fixed and
  // require the gate to name it. If this passes, the gate is decoration.
  // MUT: remove-event-listener-3-ary
  const { rc, out } = runGateAgainst((root) => {
    patch(
      runtimeFile(root, "eventTarget.ts"),
      "removeEventListener(target: bigint, listenerId: bigint): void {",
      "removeEventListener(target: bigint, eventType: string, listenerHandle: bigint): void {",
    );
  });
  assert.equal(rc, 1, "an adapter with one parameter too many must fail the gate");
  assert.match(
    out,
    /event-target\.remove-event-listener: the composed WIT declares 2 parameter\(s\) and the runtime implementation takes 3: jco passes all 2 positionally, so the adapter's last 1 parameter\(s\) are always undefined/,
    "the gate must name the op AND the direction; got: " + out,
  );
});

test("check_wit_arity.py: Function.length, not source text, decides (a default parameter)", () => {
  // The one place where Function.length and the source text differ, pinned so the choice
  // is visible: a defaulted parameter stops the count, which is the safe direction — a
  // parameter the guest never passes is never described as present.
  // MUT: default-parameter-counted-as-present
  const { rc, out } = runGateAgainst((root) => {
    // Two declared parameters, both defaulted: Function.length is 0, the WIT declares 2,
    // so the gate reports the missing-argument direction rather than reading green.
    patch(
      runtimeFile(root, "eventTarget.ts"),
      "removeEventListener(target: bigint, listenerId: bigint): void {",
      "removeEventListener(target: bigint = 0n, listenerId: bigint = 0n): void {",
    );
  });
  assert.equal(rc, 1, "a defaulted parameter must change the measured arity");
  assert.match(
    out,
    /event-target\.remove-event-listener: the composed WIT declares 2 parameter\(s\) and the runtime implementation takes 0/,
    "the count must come from Function.length; got: " + out,
  );
});

test("check_wit_arity.py: an interface dropped from the table is RED, not silently skipped", () => {
  // The wiring and the introspection have to agree. Dropping a registration takes its ops
  // out of the comparison entirely — the exact shape that would let a scan shrink quietly.
  // MUT: table-entry-dropped
  const { rc, out } = runGateAgainst((root) => {
    patch(
      runtimeFile(root, "registry.ts"),
      '  "@tairitsu-glue/event-target": eventTarget_exports,\n',
      "",
    );
  });
  assert.equal(rc, 1, "dropping a wired interface must fail the gate");
  assert.match(
    out,
    /the arity arm compared \d+ implemented ops, expected 309/,
    "a smaller comparison must trip the exact pin; got: " + out,
  );
});

// ---------------------------------------------------------------------------
// Allowances: direction-aware, and stale rows are findings.
// ---------------------------------------------------------------------------

test("check_wit_arity.py: deleting a load-bearing allowance turns the gate RED", () => {
  // An allowance is a recorded measurement, not decoration. Remove the document row and the
  // mismatch it covers must be reported again.
  // MUT: allowance-deleted
  const { rc, out } = runGateAgainst((root) => {
    const path = allowFile(root);
    const lines = readFileSync(path, "utf8")
      .split("\n")
      .filter((line) => !line.startsWith("document.create-element\t"));
    writeFileSync(path, lines.join("\n"));
  });
  assert.equal(rc, 1, "removing a needed allowance must fail the gate");
  assert.match(
    out,
    /document\.create-element: the composed WIT declares 2 parameter\(s\) and the runtime implementation takes 1/,
    "the gate must report the uncovered mismatch; got: " + out,
  );
  assert.match(out, /3 arity allowances are on file, expected 3|2 arity allowances are on file/, "got: " + out);
});

test("check_wit_arity.py: an allowance pointing the WRONG WAY turns the gate RED", () => {
  // Direction is the whole point. "The implementation takes one more than the WIT declares"
  // is exactly the remove-event-listener shape, so a blanket "this op is allowed to differ"
  // would forgive the defect this gate exists for.
  // MUT: allowance-direction-inverted
  const { rc, out } = runGateAgainst((root) => {
    patch(
      allowFile(root),
      "document.create-element\timpl-lt-wit",
      "document.create-element\timpl-gt-wit",
    );
  });
  assert.equal(rc, 1, "an allowance in the wrong direction must fail the gate");
  assert.match(
    out,
    /document\.create-element: the composed WIT declares 2 parameter\(s\) and the runtime implementation takes 1: jco passes all 2 positionally, so the adapter drops the last 1 declared argument\(s\), but the allowance on this op covers impl-gt-wit only/,
    "the finding must say which direction the allowance covers; got: " + out,
  );
});

test("check_wit_arity.py: an allowance that has gone STALE turns the gate RED", () => {
  // Fixing the implementation must force the line out of the file; otherwise the list
  // accumulates rows nobody has re-read, which is how an allowance file becomes a lie.
  // MUT: allowance-stale-backfill
  const { rc, out } = runGateAgainst((root) => {
    patch(
      runtimeFile(root, "document.ts"),
      "createElement(localName: string) {",
      "createElement(localName: string, options: string | undefined) {",
    );
  });
  assert.equal(rc, 1, "an allowance whose counts now agree must fail the gate");
  assert.match(
    out,
    /stale allowance: arity-allow:document\.create-element is allowed but the counts agree now/,
    "the STALE arm must be the branch that fires; got: " + out,
  );
});

test("check_wit_arity.py: an allowance for an unimplemented op turns the gate RED", () => {
  // An allowance can only describe a measurement that exists. If the op stops being
  // exported, the row has nothing left to say and must not sit there looking authoritative.
  // MUT: allowance-stale-unimplemented
  const { rc, out } = runGateAgainst((root) => {
    patch(
      runtimeFile(root, "document.ts"),
      "  createElement(localName: string) {",
      "  createElementRenamed(localName: string) {",
    );
  });
  assert.equal(rc, 1, "an allowance for an op nobody exports must fail the gate");
  assert.match(
    out,
    /stale allowance: arity-allow:document\.create-element is allowed but the runtime does not implement it any more/,
    "the unimplemented branch must be the one that fires; got: " + out,
  );
});

test("check_wit_arity.py: an allowance for a func the WIT no longer declares turns the gate RED", () => {
  // MUT: allowance-stale-undeclared
  const { rc, out } = runGateAgainst((root) => {
    patch(
      witFile(root, "_handwritten.wit"),
      "    remove-event-listener: func(target: u64, listener-id: u64) -> result<_, string>;",
      "    remove-event-listener-renamed: func(target: u64, listener-id: u64) -> result<_, string>;",
    );
    writeFileSync(
      allowFile(root),
      readFileSync(allowFile(root), "utf8") +
        "event-target.remove-event-listener\timpl-gt-wit\tan allowance for a func the WIT no longer declares, which must be reported\n",
    );
  });
  assert.equal(rc, 1, "an allowance for a dropped declaration must fail the gate");
  assert.match(
    out,
    /stale allowance: arity-allow:event-target\.remove-event-listener is allowed but the composed WIT declares no such func any more/,
    "the undeclared branch must be the one that fires; got: " + out,
  );
});

// ---------------------------------------------------------------------------
// The pins: a scan that stops matching has to be as loud as a defect.
// ---------------------------------------------------------------------------

test("check_wit_arity.py: the compared-op count is an EQUALITY, not a floor", () => {
  // A floor was the first version of this idea and it is the wrong shape: with a lower
  // bound, a scan that silently stopped matching would compare a handful of ops and still
  // read green. This proves the pin is an equality by moving it in the one direction a
  // floor cannot see — the gate must complain about a SMALLER comparison.
  // MUT: compared-count-is-a-floor
  const { rc, out } = runGateAgainst((root) => {
    patch(
      gateFile(root),
      "EXPECTED_ARITY_COMPARED = 309",
      "EXPECTED_ARITY_COMPARED = 308",
    );
  });
  assert.equal(rc, 1, "a wrong expected count must fail the gate");
  assert.match(
    out,
    /the arity arm compared 309 implemented ops, expected 308/,
    "the pin must name both numbers; got: " + out,
  );
});

test("check_wit_arity.py: the allowance count is pinned too", () => {
  // The allowance list can only shrink; a growing list is how this gate rots. The pin makes
  // every added row a deliberate edit in review rather than a quiet append.
  // MUT: allowance-count-unpinned
  const { rc, out } = runGateAgainst((root) => {
    writeFileSync(
      allowFile(root),
      readFileSync(allowFile(root), "utf8") +
        "window.match-media\timpl-gt-wit\ta fourth row that exists only to prove the count pin names it\n",
    );
  });
  assert.equal(rc, 1, "a fourth allowance must trip the count pin");
  assert.match(
    out,
    /4 arity allowances are on file, expected 3/,
    "the pin must name both numbers; got: " + out,
  );
});

test("check_wit_arity.py: an allowance reason is a record, not a placeholder", () => {
  // A one-character reason records that somebody knew something, not what they knew.
  // MUT: allowance-reason-placeholder
  const { rc, out } = runGateAgainst((root) => {
    const path = allowFile(root);
    const lines = readFileSync(path, "utf8")
      .split("\n")
      .map((line) => (line.startsWith("document.create-element\t") ? "document.create-element\timpl-lt-wit\tTODO" : line));
    writeFileSync(path, lines.join("\n"));
  });
  assert.equal(rc, 1, "a placeholder reason must fail the gate");
  assert.match(
    out,
    /arity allowance reason is shorter than 20 characters/,
    "the gate must reject the placeholder by name; got: " + out,
  );
});

// ---------------------------------------------------------------------------
// The WIT side: the shapes the earlier attempt miscounted.
// ---------------------------------------------------------------------------

test("check_wit_arity.py: a closing paren inside a block comment is not counted", () => {
  // The shape that broke the TypeScript lexer in PR #206, moved to the side that IS parsed.
  // The gate must read this as the 2-parameter func it is.
  // MUT: wit-block-comment-paren
  const baseline = runGateAgainst(() => {});
  assert.equal(baseline.rc, 0, "the baseline must be green: " + baseline.out);
  const { rc, out } = runGateAgainst((root) => {
    patch(
      witFile(root, "_handwritten.wit"),
      "    remove-event-listener: func(target: u64, listener-id: u64) -> result<_, string>;",
      "    remove-event-listener: func(target: u64, /* ) */ listener-id: u64) -> result<_, string>;",
    );
  });
  assert.equal(rc, 0, "a comment inside a parameter list must not change the count; got: " + out);
  assert.match(out, /WIT arity OK/, "the gate must still be green: " + out);
});

test("check_wit_arity.py: a comma inside a line comment is not a separator", () => {
  // The other half of the same family: a comment holding a comma once made a 2-parameter
  // func read as 3.
  // MUT: wit-line-comment-comma
  const { rc, out } = runGateAgainst((root) => {
    patch(
      witFile(root, "_handwritten.wit"),
      "    remove-event-listener: func(target: u64, listener-id: u64) -> result<_, string>;",
      "    remove-event-listener: func(target: u64, // x, y\n        listener-id: u64) -> result<_, string>;",
    );
  });
  assert.equal(rc, 0, "a comment holding a comma must not add a parameter; got: " + out);
  assert.match(out, /WIT arity OK/, "the gate must still be green: " + out);
});

test("check_wit_arity.py: a nested generic type is ONE parameter", () => {
  // list<option<u64>> and friends: if the angle brackets are not balanced, the comma
  // inside a generic type reads as a parameter separator and every count grows.
  // MUT: wit-angle-brackets-unbalanced
  const { rc, out } = runGateAgainst((root) => {
    patch(
      witFile(root, "_handwritten.wit"),
      "    remove-event-listener: func(target: u64, listener-id: u64) -> result<_, string>;",
      "    remove-event-listener: func(target: list<option<u64>>, listener-id: tuple<u64, u64>) -> result<_, string>;",
    );
  });
  assert.equal(rc, 0, "generic types must count as one parameter each; got: " + out);
  assert.match(out, /WIT arity OK/, "the gate must still be green: " + out);
});

// ---------------------------------------------------------------------------
// The counter's own oracle.
// ---------------------------------------------------------------------------

test("check_wit_arity.py: --selftest pins the counter, and --check runs it first", () => {
  // A systematic off-by-one moves BOTH sides together and turns every mismatch into an
  // agreement. The self-test is what makes that impossible, so it must exist, pass, and be
  // part of --check rather than a lane somebody remembers to run.
  // MUT: selftest-skipped
  const source = readFileSync(GATE, "utf8");
  assert.match(source, /def check\(\)[\s\S]*?if selftest\(\) != 0:/, "the gate must self-test before it measures");
  const { rc, out } = runPython([GATE, "--selftest"], { cwd: REPO });
  assert.equal(rc, 0, "the self-test must pass on master; got: " + out);
  assert.match(out, /selftest ok: the WIT parameter counter still produces every captured verdict \(13 shapes, 4 refusals\)/);
});

test("check_wit_arity.py: a broken counter turns --check RED before it measures the tree", () => {
  // The counter is the only arithmetic here, so the negative control is to break it. A
  // systematic +1 on every count must be caught by the captured shapes, not absorbed.
  // MUT: counter-off-by-one
  const { rc, out } = runGateAgainst((root) => {
    patch(
      gateFile(root),
      "                if has_content:\n                    count += 1\n                return count",
      "                if has_content:\n                    count += 1\n                return count + 1",
    );
  });
  assert.equal(rc, 1, "a systematically wrong counter must fail the gate");
  assert.match(out, /selftest FAILED/, "the self-test must be what catches it; got: " + out);
  assert.match(out, /the parameter counter no longer matches its shapes/, "got: " + out);
});

test("check_wit_arity.py: an unparseable parameter list fails CLOSED and names the func", () => {
  // Failure mode this pins: a shape the counter does not model must be a finding about the
  // function, never a silently-guessed count. The brace below is a shape the counter
  // refuses on purpose.
  // MUT: wit-unparseable-guessed
  const { rc, out } = runGateAgainst((root) => {
    patch(
      witFile(root, "_handwritten.wit"),
      "    remove-event-listener: func(target: u64, listener-id: u64) -> result<_, string>;",
      "    remove-event-listener: func(target: u64, listener-id: record { a: u64 }) -> result<_, string>;",
    );
  });
  assert.equal(rc, 1, "an unmodelled shape must fail closed, not count");
  assert.match(
    out,
    /event-target\.remove-event-listener: the composed WIT parameter list could not be parsed/,
    "the finding must name the function it could not judge; got: " + out,
  );
});
test("check_wit_arity.py: a func-set disagreement with the ops gate is RED, not a silent shrink", () => {
  // This gate counts parameters; it does not get to decide WHICH funcs exist. That answer
  // has one home (check_wit_ops.py), and if the two parsers disagree the arity comparison
  // would cover a different set than the op gate reports — the quiet shrink this whole
  // file is about. The fixture's ops-gate copy is mutated so its func scan loses one name.
  // MUT: func-set-disagreement
  const { rc, out } = runGateAgainst((root) => {
    patch(
      join(root, "scripts", "check_wit_ops.py"),
      'WIT_FUNC_RE = re.compile(r"^\\s+([a-z0-9][a-z0-9-]*)\\s*:\\s*func\\s*\\(", re.MULTILINE)',
      'WIT_FUNC_RE = re.compile(r"^\\s+([a-z0-9][a-z0-9-]*(?<!-default))\\s*:\\s*func\\s*\\(", re.MULTILINE)',
    );
  });
  assert.equal(rc, 1, "a func the two parsers disagree about must fail the gate");
  assert.match(
    out,
    /declaration-disagreement: event-target \(this gate and check_wit_ops\.py disagree about the funcs of 'event-target'/,
    "the finding must name the interface and both sides; got: " + out,
  );
  assert.match(out, /this file parsed \['prevent-default'\]/, "got: " + out);
});
