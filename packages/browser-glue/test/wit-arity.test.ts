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
 * Every MUT id names the mutation its test pins, and the ids match the table in the PR body.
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
const WIT_MIRROR_DIR = join(REPO, "packages", "web", "wit", "composed");
const EMITTER = join(PKG, "scripts", "emit-glue-esm.ts");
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
 * Build the throwaway fixture tree the gate is run against, then hand it to `body`.
 *
 * The fixture carries exactly what BOTH gates read: the two scripts (the arity gate imports
 * the ops gate for its registry reader — copying it proves that reuse resolves through the
 * fixture and that no path is hard-coded to the real checkout), the whole runtime source
 * tree (the introspection imports the registry, which imports every module), the composed
 * WIT in both copies (the ops gate cross-checks the mirror byte-for-byte, so a one-copy
 * fixture would trip that check instead of the mutation), and every allowance file.
 *
 * Running the OPS gate through the same fixture is what makes the `check_wit_ops.py`
 * boundary change this PR carries testable: without it, the only thing pinning that
 * file's new interface-body reader would be the arity gate's `declaration-disagreement`,
 * which fires for a different reason.
 */
function withFixture(body) {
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
    copy(EMITTER, join(root, "packages", "browser-glue", "scripts", "emit-glue-esm.ts"));
    // Both composed copies: the ops gate reads declarations from the single source and
    // cross-checks the mirror byte-for-byte.
    for (const [source, relative] of [
      [WIT_DIR, ["browser-worlds", "wit", "composed"]],
      [WIT_MIRROR_DIR, ["web", "wit", "composed"]],
    ]) {
      const target = join(root, "packages", ...relative);
      mkdirSync(target, { recursive: true });
      for (const file of readdirSync(source)) {
        if (file.endsWith(".wit")) copy(join(source, file), join(target, file));
      }
    }
    for (const file of [
      "wit-arity-allow.tsv",
      "wit-op-allow.tsv",
      "wit-interface-allow.tsv",
      "wit-callback-allow.tsv",
    ]) {
      copy(join(PKG, file), join(root, "packages", "browser-glue", file));
    }

    return body(root);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

/** Run the ARITY gate against a fixture with one edit applied. */
function runGateAgainst(mutate) {
  return withFixture((root) => {
    mutate(root);
    return runPython([join(root, "scripts", "check_wit_arity.py"), "--check"], { cwd: root });
  });
}

/** Run the OPS gate against a fixture with one edit applied. */
function runOpsGateAgainst(mutate) {
  return withFixture((root) => {
    mutate(root);
    return runPython([join(root, "scripts", "check_wit_ops.py"), "--check"], { cwd: root });
  });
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

/**
 * Patch a composed WIT file in BOTH copies the ops gate reads.
 *
 * The ops gate cross-checks the mirror byte-for-byte, so editing only the single source
 * would make it red for DRIFT — a different finding from the one the test is about. Both
 * copies move together here so the only thing the assertion can observe is the behaviour
 * under test.
 */
function patchBothWitCopies(root, name, needle, replacement) {
  for (const dir of ["browser-worlds", "web"]) {
    patch(join(root, "packages", dir, "wit", "composed", name), needle, replacement);
  }
}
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
  // agreement. The self-test is what makes that impossible, so it must exist and pass.
  // (That --check RUNS it, and refuses to measure when it did not, is the next test.)
  // MUT: selftest-exists-and-passes
  const source = readFileSync(GATE, "utf8");
  assert.match(source, /def check\(\)[\s\S]*?if selftest\(\) != 0:/, "the gate must self-test before it measures");
  const { rc, out } = runPython([GATE, "--selftest"], { cwd: REPO });
  assert.equal(rc, 0, "the self-test must pass on master; got: " + out);
  assert.match(out, /selftest ok: the WIT parameter counter still produces every captured verdict \(14 shapes, 4 body shapes, 4 refusals\)/);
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

// ---------------------------------------------------------------------------
// The parsers' fail-closed arms: shapes that used to read GREEN.
// ---------------------------------------------------------------------------

test("check_wit_arity.py: a DUPLICATE interface block is RED, never first-wins", () => {
  // The blind spot: both parsers kept the first block and silently dropped the second, so a
  // duplicate restating an op with a different arity agreed with itself everywhere and the
  // gate read green on a stale table. WIT forbids the duplicate; a duplicate has two
  // readings and no way to pick one, so the gate refuses instead of choosing.
  // MUT: duplicate-interface-first-wins
  const { rc, out } = runGateAgainst((root) => {
    const path = witFile(root, "_handwritten.wit");
    const source = readFileSync(path, "utf8");
    const start = source.indexOf("interface event-target {");
    assert.notEqual(start, -1, "the fixture must find the event-target block");
    const end = source.indexOf("\n}", start) + 2;
    const duplicate = source.slice(start, end).replace(
      "remove-event-listener: func(target: u64, listener-id: u64) -> result<_, string>;",
      "remove-event-listener: func(target: u64, listener-id: u64, use-capture: bool) -> result<_, string>;",
    );
    writeFileSync(path, source + "\n" + duplicate + "\n");
  });
  assert.equal(rc, 1, "a duplicate interface must fail the gate");
  assert.match(
    out,
    /interface 'event-target' is declared twice \(first at line \d+, again at line \d+\)/,
    "the finding must name the interface AND both lines; got: " + out,
  );
});

test("check_wit_arity.py: an adapter exported under the KEBAB name is RED and NAMED", () => {
  // A legal ESM computed key is a name the camelCase lookup cannot reach. The op used to
  // drop out of the comparison with only the total register moving, and the pin's
  // documented escape hatch would then re-green the gate on an op it never compared.
  // MUT: kebab-export-unresolved
  const { rc, out } = runGateAgainst((root) => {
    patch(
      runtimeFile(root, "eventTarget.ts"),
      "  removeEventListener(target: bigint, listenerId: bigint): void {",
      '  ["remove-event-listener"](target: bigint, listenerId: bigint): void {',
    );
  });
  assert.equal(rc, 1, "an export under the kebab name must fail the gate");
  assert.match(
    out,
    /event-target\.remove-event-listener: declared by the WIT and reachable in the runtime table, but the arity arm cannot compare it/,
    "the finding must name the op; got: " + out,
  );
  assert.match(out, /found only 'remove-event-listener'/, "got: " + out);
});

test("check_wit_arity.py: an allowance on a wired-but-undeclared interface is STALE", () => {
  // This arm used to skip, so a row pointing at an interface the WIT does not declare could
  // sit there forever, never in force and never reported.
  // MUT: stale-allowance-wired-undeclared
  const { rc, out } = runGateAgainst((root) => {
    writeFileSync(
      allowFile(root),
      readFileSync(allowFile(root), "utf8") +
        "observers.get-bounding-client-rect\timpl-gt-wit\ta row for a wired interface the composed WIT declares nowhere, so it must be stale\n",
    );
  });
  assert.equal(rc, 1, "an allowance on an undeclared interface must be stale");
  assert.match(
    out,
    /stale allowance: arity-allow:observers\.get-bounding-client-rect is allowed but the interface 'observers' is wired but the composed WIT declares it nowhere/,
    "the wired-but-undeclared arm must fire; got: " + out,
  );
});

test("check_wit_arity.py: --check is RED when the self-test did not run", () => {
  // The gate no longer trusts that it called selftest(): it requires the token a completed
  // run produces. Skipping or stubbing the call is red at the GATE, not only in the suite.
  // MUT: selftest-skipped
  const { rc, out } = runGateAgainst((root) => {
    patch(gateFile(root), "    if selftest() != 0:", "    if False and selftest() != 0:");
  });
  assert.equal(rc, 1, "a skipped self-test must fail the gate itself");
  assert.match(out, /the self-test did not run, so the parameter counter is unverified/, "got: " + out);
});

test("check_wit_arity.py: the gate READS no runtime source, measured not asserted", () => {
  // The old guard grepped for an identifier that was not in the file, so it was vacuously
  // true and a planted reader still passed. This drives --audit, which records what the
  // process actually opened, and requires every source read to be the one declared wiring
  // table.
  // MUT: runtime-source-read
  const audit = runPython([GATE, "--audit"], { cwd: REPO });
  assert.equal(audit.rc, 0, "--audit must pass on the tree as it stands; got: " + audit.out);
  const lines = audit.out.split("\n").filter((line) => line.includes("\t"));
  const sourceReads = lines.filter((line) => /\.(ts|tsx|js|mjs|cjs)\t/.test(line));
  assert.deepEqual(
    sourceReads.map((line) => line.split("\t")[0]),
    ["packages/browser-glue/src/runtime/registry.ts"],
    "the ONLY source read allowed is the wiring table; got: " + audit.out,
  );
  assert.match(sourceReads[0], /wiring$/, "the wiring table is read only while resolving wiring; got: " + sourceReads[0]);
  // Every other recorded read must be WIT or a data file — never source. This is the
  // claim the old identifier grep could not make.
  assert.equal(sourceReads.length, 1, "exactly one source read is allowed; got: " + audit.out);
});

test("check_wit_arity.py: a PLANTED source read turns --check RED", () => {
  // The negative control the old grep could not pass: a real read, executed during the
  // measurement phase, must be a finding rather than invisible.
  // MUT: planted-source-read
  const { rc, out } = runGateAgainst((root) => {
    patch(
      gateFile(root),
      "    implementations = implementation_arities(REGISTRY)",
      '    _planted = (GLUE_PKG / "src" / "runtime" / "document.ts").read_text(encoding="utf-8")\n    del _planted\n    implementations = implementation_arities(REGISTRY)',
    );
  });
  assert.equal(rc, 1, "a planted runtime source read must fail the gate");
  assert.match(
    out,
    /source-read:.*document\.ts was read in phase 'measure'/,
    "the audit must name the file and the phase; got: " + out,
  );
});

test("check_wit_arity.py: --list-compared prints the pin's number, not every declared op", () => {
  // The how-to-update note pointed at --list, which prints the unimplemented ops too and
  // therefore yields 589, not the 309 the pin holds. Following the documented instruction
  // would have set the pin wrong on the first edit.
  // MUT: list-compared-documentation
  const compared = runPython([GATE, "--list-compared"], { cwd: REPO });
  assert.equal(compared.rc, 0, "got: " + compared.out);
  const count = compared.out.trim().split("\n").length;
  assert.equal(count, 309, "--list-compared must print exactly EXPECTED_ARITY_COMPARED rows; got: " + count);
  const full = runPython([GATE, "--list"], { cwd: REPO });
  assert.equal(
    full.out.trim().split("\n").length,
    589,
    "the full listing is the larger number; got: " + full.out.slice(0, 200),
  );
});

test("check_wit_arity.py: a column-0 brace comment keeps the func after it in the world", () => {
  // The S2-1 shape end to end: a block comment at column 0 holding a closing brace, placed
  // before a func. Both parsers used to truncate at that brace and lose everything after it.
  // The declared count must grow, which is what proves the body reader kept going.
  // MUT: column-0-brace-truncates-body
  const baseline = runPython([GATE, "--list"], { cwd: REPO });
  assert.equal(baseline.rc, 0, "the baseline listing must run: " + baseline.out);
  const before = baseline.out.trim().split("\n").length;
  assert.equal(before, 589, "the baseline count is the pin; got: " + before);
  const { out } = runGateAgainst((root) => {
    patch(
      witFile(root, "_handwritten.wit"),
      "    remove-event-listener: func(target: u64, listener-id: u64) -> result<_, string>;",
      "/*\n}\n*/\n    after-the-comment: func(a: u64, b: u64);\n    remove-event-listener: func(target: u64, listener-id: u64) -> result<_, string>;",
    );
  });
  assert.match(out, /590 declared ops/, "the func after the comment must be counted; got: " + out);
});

test("check_wit_arity.py: disabling the comment stripper turns --check RED via its own shapes", () => {
  // The stripper is load-bearing: with it removed, a column-0 block comment holding a closing
  // brace truncates an interface body and the func after it disappears. The self-test carries
  // two shapes for exactly that, so breaking the stripper must be caught by the GATE's own
  // oracle rather than by a downstream count moving.
  // MUT: stripper-disabled
  const { rc, out } = runGateAgainst((root) => {
    patch(
      gateFile(root),
      "    return check_wit_ops.strip_comments(text)",
      "    return text  # MUTATED: comments are no longer stripped",
    );
  });
  assert.equal(rc, 1, "a disabled stripper must fail the gate");
  assert.match(
    out,
    /selftest FAILED \(2 of the captured shapes disagree\):/,
    "the self-test must be what catches it; got: " + out,
  );
  assert.match(
    out,
    /a column-0 comment holding a closing brace: the body reader found \('before',\), wanted \('after', 'before'\)/,
    "the named shape must be the column-0 brace case; got: " + out,
  );
  assert.match(out, /the parameter counter no longer matches its shapes/, "got: " + out);
});

test("check_wit_ops.py: its OWN reader refuses a duplicate block, and the refusal is the pin", () => {
  // This PR changed check_wit_ops.py, so that FILE needs its own control. The arity test
  // above asserts the arity gate's message; this one drives the ops gate directly and then
  // reverts ONLY the duplicate check, to prove the assertion is pinned to that branch rather
  // than to any nearby refusal. The second arm restores first-wins and requires rc 0: the
  // same duplicate reads GREEN once the refusal is gone, which is what pins the branch.
  // MUT: ops-gate-duplicate-first-wins
  const duplicate = (root) => {
    // BOTH composed copies: the ops gate cross-checks the mirror byte-for-byte, so a
    // single-source edit would make it red for DRIFT — a different finding from the one
    // this test is about, and one that would mask the behaviour under test.
    for (const dir of ["browser-worlds", "web"]) {
      const path = join(root, "packages", dir, "wit", "composed", "_handwritten.wit");
      const source = readFileSync(path, "utf8");
      const start = source.indexOf("interface event-target {");
      assert.notEqual(start, -1, "the fixture must find the event-target block");
      const end = source.indexOf("\n}", start) + 2;
      writeFileSync(path, source + "\n" + source.slice(start, end) + "\n");
    }
  };
  const baseline = runOpsGateAgainst(() => {});
  assert.equal(baseline.rc, 0, "the unmutated fixture must pass the ops gate; got: " + baseline.out);
  assert.match(baseline.out, /WIT host surface ops OK/);

  const { rc, out } = runOpsGateAgainst(duplicate);
  assert.equal(rc, 1, "the ops gate must refuse a duplicate interface");
  assert.match(
    out,
    /_handwritten\.wit:\d+: interface 'event-target' is declared twice; a duplicate declaration has two readings and no way to pick one/,
    "the OPS gate's own message (file:line) must be the one that fires; got: " + out,
  );

  // The discriminating half is below.
  const withoutDuplicateRefusal = (root) => {
    duplicate(root);
    const path = join(root, "scripts", "check_wit_ops.py");
    const source = readFileSync(path, "utf8");
    const guard = "            if name in declarations:";
    const after = "            declarations[name] = WIT_FUNC_RE.findall(body)";
    const guardAt = source.indexOf(guard);
    const assignAt = source.indexOf(after, guardAt);
    assert.notEqual(guardAt, -1, "the fixture must find the duplicate guard");
    assert.ok(assignAt > guardAt, "the fixture must find the line after the guard");
    // Replace the WHOLE branch (guard + raise) and leave the assignment below it. Two
    // reasons this is done by index instead of by matching the message text: the f-string
    // contains braces that are not template placeholders (a literal needle would break the
    // day it became a template string), and a PARTIAL replacement leaves "raise SystemExit("
    // unclosed — which made an earlier version of this control die with a SyntaxError and
    // then "pass" because any hard failure also omits "declared twice".
    writeFileSync(
      path,
      source.slice(0, guardAt) + "            if False: pass" + String.fromCharCode(10) + source.slice(assignAt),
    );
  };
  const reverted = runOpsGateAgainst(withoutDuplicateRefusal);
  // rc === 0, not merely "the message is absent": the claim is that removing the refusal
  // makes the gate GREEN on the same duplicate. A crash also omits the message.
  assert.equal(
    reverted.rc,
    0,
    "without the refusal the ops gate must read GREEN on the same duplicate; a non-zero " +
      "rc here means the fixture died instead of exercising first-wins. got: " + reverted.out,
  );
  assert.match(reverted.out, /WIT host surface ops OK/, "got: " + reverted.out);
  assert.doesNotMatch(reverted.out, /declared twice/, "got: " + reverted.out);
});

test("column-0 brace comment hiding an UNIMPLEMENTED op: ops gate RED and names it, arity count holds", () => {
  // The highest-value control in this file: the S2-1 shape end to end, on the two gates.
  //
  // Before the boundary fix, a block comment at column 0 holding a closing brace truncated an
  // interface body, so every func after it vanished from BOTH parsers, they agreed with each
  // other, and four gates read green while a declared op was uncompared. This drives the
  // shape with an op nobody implements (the case the declared-count pin cannot see, because
  // an unimplemented op is normally not compared at all):
  //   * the OPS gate must go RED and name the op — that is the new boundary earning its keep;
  //   * the ARITY gate's declared count must NOT drop — the op is still parsed, just not
  //     compared, which is the correct classification.
  // MUT: column-0-brace-hides-unimplemented-op
  const inject = (root) => {
    // A func with no implementation and no allowance: an honest, previously-visible finding.
    patch(
      witFile(root, "_handwritten.wit"),
      "    remove-event-listener: func(target: u64, listener-id: u64) -> result<_, string>;",
      "/*\n}\n*/\n    hidden-by-a-comment: func(a: u64, b: u64);\n    remove-event-listener: func(target: u64, listener-id: u64) -> result<_, string>;",
    );
  };

  const ops = runOpsGateAgainst(inject);
  assert.equal(ops.rc, 1, "the ops gate must go RED on an op it can no longer see; got: " + ops.out);
  assert.match(
    ops.out,
    /event-target\.hidden-by-a-comment: declared by WIT for a wired interface, the runtime does not export/,
    "the ops gate must NAME the hidden op, which is what proves the body reader kept going; got: " + ops.out,
  );

  const arity = runGateAgainst(inject);
  assert.match(
    arity.out,
    /590 declared ops/,
    "the arity gate must still PARSE the func after the comment (589 + 1); a 589 here means " +
      "the body truncated and the op was silently dropped; got: " + arity.out,
  );
  assert.match(arity.out, /281 not implemented/, "got: " + arity.out);
});

test("check_wit_arity.py: the audit phase is MEASURED from the call stack, not relabelable", () => {
  // The previous revision attributed a read to a phase by consulting a module global. That is
  // self-reported: setting the measurement point's phase to WIRING made every read during it
  // legitimate and nothing in the gate could tell the difference (measured: --check stayed
  // green). The phase now comes from the LIVE call stack, so there is no label to set.
  //
  // MUT: audit-phase-relabelled
  // Relabelling the measurement point must change NOTHING: with no global phase to consult,
  // writing the wiring phase into a variable is inert.
  const relabel = (root) => {
    patch(
      gateFile(root),
      "    implementations = implementation_arities(REGISTRY)",
      "    _relabelled = WIRING_PHASE  # a variable nobody consults\n    implementations = implementation_arities(REGISTRY)",
    );
  };
  const inert = runGateAgainst(relabel);
  assert.equal(
    inert.rc,
    0,
    "relabelling must be INERT now; got: " + inert.out,
  );
  assert.match(inert.out, /WIT arity OK/);
});

test("check_wit_arity.py: a read at the measurement point is attributed to MEASURE, not wiring", () => {
  // The attack the guard has to stop: a real read at the measurement point. Even with a
  // relabel attempt beside it, the read is attributed to MEASURE because the wiring reader is
  // not on the call stack.
  // MUT: audit-phase-relabel-plus-read
  const relabelPlusRead = (root) => {
    patch(
      gateFile(root),
      "    implementations = implementation_arities(REGISTRY)",
      '    _relabelled = WIRING_PHASE\n' +
        '    _planted = (GLUE_PKG / "src" / "runtime" / "registry.ts").read_text(encoding="utf-8")\n' +
        "    del _planted\n" +
        "    implementations = implementation_arities(REGISTRY)",
    );
  };
  const caught = runGateAgainst(relabelPlusRead);
  assert.equal(caught.rc, 1, "a real read at the measurement point must fail the gate");
  assert.match(
    caught.out,
    /registry\.ts was read in phase 'measure'/,
    "the read must be attributed to MEASURE, not to the relabelled wiring phase; got: " + caught.out,
  );
  assert.match(
    caught.out,
    /occurrence 2/,
    "a second read of the wiring table is its own finding; got: " + caught.out,
  );
});

test("check_wit_arity.py: no module-global phase exists for the audit to consult", () => {
  // The structural half: the reason relabelling is inert is that there is no global. This
  // asserts the shape, so a future edit cannot quietly reintroduce one.
  // MUT: audit-phase-global-reintroduced
  const source = readFileSync(GATE, "utf8");
  assert.doesNotMatch(
    source,
    /^PHASE\s*=/m,
    "a module-global PHASE is a self-reported label; the phase must come from _measured_phase()",
  );
  assert.match(source, /def _measured_phase\(\) -> str:/, "the measured-phase function must exist");
  assert.match(
    source,
    /frame\.f_code\.co_name == _WIRING_READER/,
    "the measurement must look at the call stack, not at a variable",
  );
});

test("check_wit_arity.py: a SECOND read of the wiring table is caught (occurrences, not a set)", () => {
  // The audit counted distinct (path, phase) pairs, so a second read of registry.ts in the
  // SAME wiring phase was invisible — the "exactly once" wording was a promise the code did
  // not keep. Reads are now appended per occurrence and the count is part of the claim.
  // MUT: audit-same-phase-duplicate-read
  const { rc, out } = runGateAgainst((root) => {
    patch(
      gateFile(root),
      "    implementations = implementation_arities(REGISTRY)",
      '    _second = (GLUE_PKG / "src" / "runtime" / "registry.ts").read_text(encoding="utf-8")\n' +
        "    del _second\n" +
        "    implementations = implementation_arities(REGISTRY)",
    );
  });
  assert.equal(rc, 1, "a second read of the wiring table must fail the gate");
  assert.match(
    out,
    /registry\.ts was read in phase 'measure' \(occurrence 2\)/,
    "the second read must be counted, not collapsed; got: " + out,
  );
});

test("check_wit_arity.py: the audit records ONE entry per read (no hook double-counting)", () => {
  // The audit hooked builtins.open, io.open, Path.read_text and Path.read_bytes. Measured:
  // builtins.open IS io.open, and Path.read_text delegates to io.open — so every read was
  // recorded TWICE and the occurrence count doubled, which made "exactly once" unreadable.
  // MUT: audit-hook-double-counting
  const audit = runPython([GATE, "--audit"], { cwd: REPO });
  assert.equal(audit.rc, 0, "--audit must pass; got: " + audit.out);
  // The file list, the boundary note and the summary all go to stdout: --audit prints an
  // inventory, so its output has to stand alone.
  const registryLines = audit.out.split("\n").filter((line) => line.includes("registry.ts"));
  assert.equal(
    registryLines.length,
    1,
    "the wiring table must appear exactly ONCE in the audit, or a hook is double-counting; got: " + audit.out,
  );
  const source = readFileSync(GATE, "utf8");
  assert.doesNotMatch(
    source,
    /Path\.read_text = read_text_hook/,
    "one hook on the primitive is enough; also wrapping Path.read_text double-counts",
  );

  // The audit must state what it does NOT see: os.open + os.read is outside the hook, so
  // "reads no runtime source" is a claim about the open/read_text path, not every syscall.
  // MUT: audit-boundary-undocumented
  assert.match(
    audit.out,
    /A read through os\.open \+ os\.read would NOT be recorded/,
    "the audit must print its own boundary instead of implying universality; got: " + audit.out,
  );
  assert.match(
    audit.out,
    /reads \d+ \(\d+ distinct files\)/,
    "the summary must distinguish reads from distinct files; got: " + audit.out,
  );
});

// ---------------------------------------------------------------------------
// The inventory: one MUT id per id, and the list is pinned.
// ---------------------------------------------------------------------------

/**
 * Every `// MUT:` id in this file.
 *
 * The PR body's mutation table is written from this list, so an id that exists only in
 * the table (or only here) is a documentation defect a reviewer cannot replay. An
 * earlier revision claimed full coverage while THREE ids existed only in the prose; the
 * fix is this pin plus the assertion below, not a promise in a description.
 */
const MUT_IDS_IN_TREE = [
  "allowance-count-unpinned",
  "allowance-deleted",
  "allowance-direction-inverted",
  "allowance-reason-placeholder",
  "allowance-stale-backfill",
  "allowance-stale-undeclared",
  "allowance-stale-unimplemented",
  "audit-boundary-undocumented",
  "audit-hook-double-counting",
  "audit-phase-global-reintroduced",
  "audit-phase-relabel-plus-read",
  "audit-phase-relabelled",
  "audit-reads-deduped-by-pair",
  "audit-same-phase-duplicate-read",
  "audit-same-phase-duplicate-read-in-wiring",
  "column-0-brace-hides-unimplemented-op",
  "column-0-brace-truncates-body",
  "compared-count-is-a-floor",
  "control-count-unpinned",
  "counter-off-by-one",
  "default-parameter-counted-as-present",
  "duplicate-interface-first-wins",
  "fixture-baseline-green",
  "func-set-disagreement",
  "kebab-export-unresolved",
  "list-compared-documentation",
  "mut-inventory-exact",
  "ops-gate-duplicate-first-wins",
  "planted-source-read",
  "registry-reader-copied",
  "remove-event-listener-3-ary",
  "runtime-source-read",
  "selftest-exists-and-passes",
  "selftest-skipped",
  "stale-allowance-wired-undeclared",
  "stripper-disabled",
  "table-entry-dropped",
  "typescript-lexer-reintroduced",
  "vacuous-assertion",
  "wit-angle-brackets-unbalanced",
  "wit-block-comment-paren",
  "wit-line-comment-comma",
  "wit-unparseable-guessed",
];

test("the MUT inventory is exact: one marker per id, and the pinned set matches", () => {
  // The mechanical reconciliation the review asked for. It fails three ways, each with a
  // different message: a DUPLICATE marker, an id missing from the file, or an id in the
  // file the pin does not know (which is what a stale PR table looks like from here).
  // MUT: mut-inventory-exact
  assert.equal(
    new Set(MUT_IDS_IN_TREE).size,
    MUT_IDS_IN_TREE.length,
    "the pinned list itself must have no duplicates",
  );
  const source = readFileSync(join(HERE, "wit-arity.test.ts"), "utf8");
  const found = [...source.matchAll(/MUT: ([a-z0-9][a-z0-9-]*)/g)].map((match) => match[1]);
  const duplicates = found.filter((id, index) => found.indexOf(id) !== index);
  assert.deepEqual(
    [...new Set(duplicates)],
    [],
    "each id may appear exactly once: a duplicated marker makes the table ambiguous " +
      "about which test pins it. got: " + duplicates.join(", "),
  );
  assert.deepEqual(
    [...found].sort(),
    [...MUT_IDS_IN_TREE].sort(),
    "the markers in this file and the pinned inventory must be the same set. An id " +
      "only in the PR table cannot be replayed; an id only here means the table is short",
  );
  // Exact one-to-one: same ids AND the same size. The set comparison above would pass with
  // 40 entries and one duplicated id, so the count is asserted separately. The table in the
  // PR body is written from this file, and the reviewer's reconciliation is `comm -3`
  // between this list and the table's id column.
  assert.equal(
    found.length,
    MUT_IDS_IN_TREE.length,
    "one marker per id: got " + found.length + " markers for " + MUT_IDS_IN_TREE.length + " ids",
  );
});

test("check_wit_arity.py: TWO reads of the wiring table in the SAME phase are RED (occurrence counting)", () => {
  // The mechanism the audit's "exactly once" claim rests on: READS keeps ONE ENTRY PER READ.
  // Deduplicating by (path, phase) — the semantics before the previous round — hides a second
  // read inside the wiring phase, and EVERY other control in this file still passes under it
  // (measured: rc 0, "WIT arity OK"), because the duplicate read the other tests plant is in a
  // DIFFERENT phase. So this control plants the duplicate where the phase is the same: a
  // second read of the wiring table inside check_wit_ops.wired_interfaces().
  // MUT: audit-same-phase-duplicate-read-in-wiring
  const twiceInWiring = (root) => {
    patch(
      join(root, "scripts", "check_wit_ops.py"),
      '    text = strip_comments(REGISTRY.read_text(encoding="utf-8", errors="replace"))',
      "    _again = REGISTRY.read_text(encoding=\"utf-8\", errors=\"replace\")\n" +
        '    text = strip_comments(REGISTRY.read_text(encoding="utf-8", errors="replace"))',
    );
  };
  const { rc, out } = runGateAgainst(twiceInWiring);
  assert.equal(rc, 1, "a second read in the SAME phase must fail the gate; got: " + out);
  assert.match(
    out,
    /registry\.ts was read in phase 'wiring' \(occurrence 2\)/,
    "the duplicate must be counted as an occurrence, not collapsed into one entry; got: " + out,
  );
  assert.match(out, /the wiring table may be read exactly once/, "got: " + out);
  // Structural half: the counting must stay a per-ENTRY scan. A set(READS), a dict keyed by
  // (path, phase), or a membership check before append re-introduces exactly the collapse
  // this test exists for, and nothing else in the file would notice.
  // MUT: audit-reads-deduped-by-pair
  const gate = readFileSync(GATE, "utf8");
  const counter = gate.slice(gate.indexOf("def source_reads"), gate.indexOf("def read_report"));
  assert.match(
    counter,
    /for path, phase in READS:/,
    "source_reads must ITERATE the list, one problem per entry; got: " + counter.slice(0, 400),
  );
  assert.doesNotMatch(
    counter,
    /set\(READS\)|dict\.fromkeys\(READS\)|\bnot in READS\b|\bin _seen\b|_seen\.add/,
    "a de-duplicating read collapses a same-phase duplicate; the counter must see every entry",
  );
});

// ---------------------------------------------------------------------------
// The meta-pin: the controls themselves are counted, so weakening one is red.
// ---------------------------------------------------------------------------

/**
 * How many `test(` blocks and `assert.` calls this file must have.
 *
 * No script in this tree reads this file: the suite runs it and reports pass/fail, which
 * says nothing about whether a control still asserts anything. Without this pin a control
 * can be gutted — its load-bearing matcher replaced by a constant — and the suite still
 * reports every test passing. The counts are the mechanical proxy: deleting a case or
 * removing an assertion moves a number, and both numbers live in this file.
 *
 * Update procedure: change a control, then bump these in the SAME commit, and say why in
 * the PR body. A silent bump is exactly the rot this pin exists to make visible.
 */
const EXPECTED_TESTS_IN_FILE = 41;
const EXPECTED_ASSERTIONS_IN_FILE = 123;

test("the control inventory is pinned: test count and assertion count are both exact", () => {
  // The mechanical meta-pin the review asked for. `assert.ok(true)` in a load-bearing spot,
  // a deleted case, or an assertion quietly dropped all move a number here.
  // MUT: control-count-unpinned
  const source = readFileSync(join(HERE, "wit-arity.test.ts"), "utf8");
  // Count at line starts so a mention inside a string or comment cannot inflate the pin.
  const tests = [...source.matchAll(/^test\(/gm)].length;
  const assertions = [...source.matchAll(/\bassert\./g)].length;
  assert.equal(
    tests,
    EXPECTED_TESTS_IN_FILE,
    "the number of controls moved. Add/remove one on purpose and bump the pin with a " +
      "reason in the PR body; got " + tests,
  );
  assert.equal(
    assertions,
    EXPECTED_ASSERTIONS_IN_FILE,
    "the number of assertions moved. A control whose assertion was removed is not a " +
      "control any more; got " + assertions,
  );
  // Counting calls catches a DELETED assertion but not a GUTTED one: replacing a matcher
  // with a constant keeps the call. Both weaknesses are scanned for, because the count
  // alone would read green on a vacuous assertion.
  //
  // MUT: vacuous-assertion
  //
  // Only CODE lines are scanned: the token this looks for is spelled out in the prose
  // above (and in this block), and a scanner that counted its own documentation would
  // report the doc as a defect. The backslash is built at run time so the pattern
  // declaration is not a match for its own source text either.
  const codeLines = source
    .split(String.fromCharCode(10))
    .filter((line) => {
      const trimmed = line.trimStart();
      return !trimmed.startsWith("//") && !trimmed.startsWith("*") && !trimmed.startsWith("/*");
    })
    .join(String.fromCharCode(10));
  const BS = String.fromCharCode(92);
  const vacuousPattern = new RegExp(
    "assert" + BS + "." + "(?:ok|equal|deepEqual|match|doesNotMatch)" + BS + "(" +
      BS + "s*(?:true|false)" + BS + "b",
    "g",
  );
  const vacuous = [...codeLines.matchAll(vacuousPattern)];
  assert.deepEqual(
    vacuous.map((match) => match[0]),
    [],
    "an assertion with a literal boolean cannot fail and pins nothing; got: " +
      vacuous.map((match) => match[0]).join(", "),
  );
  // And every control must still assert SOMETHING: a case that lost all its assertions
  // reads as passing while pinning nothing.
  const bodies = source.split(/^test\(/m).slice(1);
  const empty = bodies
    .map((body, index) => ({ body, index }))
    .filter(({ body }) => !/\bassert\./.test(body));
  assert.deepEqual(
    empty.map(({ index }) => index),
    [],
    "every control must contain at least one assertion; body indices with none: " +
      empty.map(({ index }) => index).join(", "),
  );
});
