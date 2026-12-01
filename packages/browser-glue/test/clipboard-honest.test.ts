/**
 * ClipboardOps::copy_to_clipboard — the synchronous contract's honesty.
 *
 * Why this file exists
 * --------------------
 * The legacy textarea + execCommand path used to return true
 * UNCONDITIONALLY: execCommand("copy") reports failure by RETURNING false
 * (it only throws on unsupported commands), and the old code ignored that
 * falsy return — so a write that verifiably never landed reported success
 * to the guest. MUT:clipboard-honest-exec pins this claim (the falsy-return
 * test below). That is the same defect hikari #409 fixed on its side and
 * the lagrange mirror killed outright (it diverged to an async
 * Promise<boolean>; user direction 2026-12-01, family copy paths converge).
 *
 * The async branch CANNOT be honest inside a synchronous bool slot — `true`
 * there means "handed to the browser", and that limit is documented on
 * platformHelpers.copyToClipboard itself. What this suite pins is the
 * branch that CAN be honest: the execCommand fallback reads the return
 * value, and the two branches stay mutually exclusive (the async API
 * present ⇒ the legacy path never runs).
 *
 * Mutation anchors: MUT:clipboard-honest-exec (the falsy-return pin and the
 * branch-exclusivity pin below carry the behavioral claims made here).
 *
 * Run with: npm run test
 *       or: node --experimental-strip-types --test test/clipboard-honest.test.ts
 */
import test from "node:test";
import assert from "node:assert/strict";
import { register } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

// The runtime sources are bundler-style (extensionless relative imports);
// the suite's resolve hook teaches Node what the bundler already knows.
register("./ts-resolve-hook.ts", import.meta.url);

const RUNTIME = join(dirname(fileURLToPath(import.meta.url)), "..", "src", "runtime");
const platformHelpers = (await import(join(RUNTIME, "platformHelpers.ts")))
  .platformHelpers_exports;

const originalNavigator = globalThis.navigator;
const originalDocument = globalThis.document;

function withStubs({ writeText, execCommand }) {
  if (writeText) {
    // The async API exists: `navigator.clipboard.writeText` is present and
    // the legacy branch must never run (enforced by MUT:clipboard-honest-exec
    // — the branch-exclusivity test below).
    Object.defineProperty(globalThis, "navigator", {
      value: { clipboard: { writeText } },
      configurable: true,
    });
  } else {
    // No clipboard API at all: `navigator.clipboard` reads undefined.
    Object.defineProperty(globalThis, "navigator", {
      value: {},
      configurable: true,
    });
  }
  globalThis.document = {
    createElement() {
      return {
        value: "",
        style: {},
        select() {},
      };
    },
    body: {
      appendChild() {},
      removeChild() {},
    },
    execCommand,
  };
}

function restoreStubs() {
  Object.defineProperty(globalThis, "navigator", {
    value: originalNavigator,
    configurable: true,
    writable: true,
  });
  globalThis.document = originalDocument;
}

test("MUT: clipboard-honest-exec — a falsy execCommand return reports failure", () => {
  withStubs({ execCommand: () => false });
  try {
    assert.equal(
      platformHelpers.copyToClipboard("ghost"),
      false,
      "execCommand said the write did not land; reporting true is the defect",
    );
  } finally {
    restoreStubs();
  }
});

test("a truthful execCommand success reports success", () => {
  withStubs({ execCommand: () => true });
  try {
    assert.equal(platformHelpers.copyToClipboard("landed"), true);
  } finally {
    restoreStubs();
  }
});

test("a thrown execCommand reports failure", () => {
  withStubs({
    execCommand: () => {
      throw new Error("unsupported");
    },
  });
  try {
    assert.equal(platformHelpers.copyToClipboard("boom"), false);
  } finally {
    restoreStubs();
  }
});

test("the async branch stays handed-off-true and never touches the legacy path", () => {
  const execCalls = [];
  const writeCalls = [];
  const writeText = (text) => {
    writeCalls.push(text);
    assert.equal(text, "handed off");
    return Promise.resolve();
  };
  withStubs({ writeText, execCommand: (cmd) => (execCalls.push(cmd), false) });
  try {
    // The synchronous contract: true = handed to the browser, while the
    // write is still in flight.
    assert.equal(platformHelpers.copyToClipboard("handed off"), true);
    assert.deepEqual(execCalls, [], "the legacy fallback must not run when the async API exists");
    // The write must actually have been ISSUED — a stub that never gets
    // called would otherwise be indistinguishable from a passing branch
    // (mutation-round survivor A5: deleting the writeText call stayed green
    // until this assertion existed). MUT:clipboard-honest-exec
    assert.deepEqual(writeCalls, ["handed off"]);
  } finally {
    restoreStubs();
  }
});
