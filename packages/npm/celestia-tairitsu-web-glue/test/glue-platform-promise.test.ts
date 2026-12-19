// Behaviour tests for the promise-producing platform helpers
// (`fetchPromise`, `clipboardWriteTextPromise`, `clipboardReadTextPromise`).
//
// `on-promise-resolved(promise-id, value: string)` and
// `on-promise-rejected(promise-id, error: string)` both carry a REQUIRED string
// (jco: `requireString`). `navigator.clipboard.writeText` resolves with nothing,
// so the mirror must hand over the empty string: omitting the value made the
// wrapper throw inside `.then`, which `.catch` then reported as a rejection —
// MUT: npm-glue-clipboard-promise-value (revert #186 in src/glue-platform.ts and
// the two value-shape tests go red: 2 pass / 2 fail, measured)
// a write that SUCCEEDED reached the component as a failure.
//
// The fake guest below mimics the wrapper on that one point: a missing string
// argument throws, exactly like `requireString(undefined)`.
//
// Run with: npm run test   (or: node --experimental-strip-types --test "test/**/*.test.ts")

import assert from "node:assert/strict";
import test from "node:test";

globalThis.__elementHandles = new Map();
globalThis.__storeElement = (element) => {
  const handle = 1n;
  globalThis.__elementHandles.set(handle, element);
  return handle;
};

const { platformHelpers_exports: platformHelpers } = await import("../src/glue-platform.ts");

const KEY = "tairitsu-browser:full/promise-callbacks@0.2.0";

/** A guest whose `requireString` throws on a missing argument, like jco. */
function installStrictGuest() {
  const calls = [];
  const requireString = (value) => {
    if (typeof value !== "string") throw new TypeError("expected a string, received [undefined]");
    return value;
  };
  globalThis.__wasmExports = {
    [KEY]: {
      onPromiseResolved(id, value) {
        calls.push(["resolved", id, requireString(value)]);
      },
      onPromiseRejected(id, error) {
        calls.push(["rejected", id, requireString(error)]);
      },
    },
  };
  return calls;
}

/** A `navigator.clipboard` whose `writeText` resolves after a tick. */
function installClipboard({ write = () => Promise.resolve(), read = () => Promise.resolve("copied") } = {}) {
  const original = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  Object.defineProperty(globalThis, "navigator", {
    configurable: true,
    value: { clipboard: { writeText: write, readText: read } },
  });
  return () => {
    if (original) Object.defineProperty(globalThis, "navigator", original);
    else delete globalThis.navigator;
  };
}

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

test("clipboard write: a successful write reaches the guest as resolved, with the required empty value", async () => {
  const restore = installClipboard();
  const calls = installStrictGuest();
  try {
    const id = platformHelpers.clipboardWriteTextPromise("hello");
    assert.equal(typeof id, "bigint");
    await tick();
    assert.deepEqual(calls, [["resolved", id, ""]]);
  } finally {
    restore();
    delete globalThis.__wasmExports;
  }
});

test("clipboard write: a refused write reaches the guest as rejected with the error text", async () => {
  const restore = installClipboard({ write: () => Promise.reject(new Error("Write permission denied")) });
  const calls = installStrictGuest();
  try {
    const id = platformHelpers.clipboardWriteTextPromise("hello");
    await tick();
    assert.equal(calls.length, 1);
    assert.equal(calls[0][0], "rejected");
    assert.equal(calls[0][1], id);
    assert.match(calls[0][2], /Write permission denied/);
  } finally {
    restore();
    delete globalThis.__wasmExports;
  }
});

test("clipboard read: the text is the resolved value", async () => {
  const restore = installClipboard();
  const calls = installStrictGuest();
  try {
    const id = platformHelpers.clipboardReadTextPromise();
    await tick();
    assert.deepEqual(calls, [["resolved", id, "copied"]]);
  } finally {
    restore();
    delete globalThis.__wasmExports;
  }
});

test("promise ids: every in-flight promise gets its own id", async () => {
  const restore = installClipboard();
  const calls = installStrictGuest();
  try {
    const ids = new Set();
    for (let i = 0; i < 3; i += 1) ids.add(platformHelpers.clipboardWriteTextPromise("x" + i));
    ids.add(platformHelpers.clipboardReadTextPromise());
    assert.equal(ids.size, 4, "four promises, four ids");
  } finally {
    restore();
    delete globalThis.__wasmExports;
  }
});

test("clipboard write: a non-Error rejection spells the shared fallback", async () => {
  // The mirror's three promise producers share `rejectionText` now (fetch and
  // both clipboard arms), matching the runtime bridge. `String(err || "promise
  // rejected")` agreed for an `Error` and differed for anything else: `undefined`
  // became its own default and a bare value went through `||`. The `Error` arm
  // above cannot tell the two spellings apart — this one can.
  // MUT: clipboard-rejection-uses-String-or (revert the two arms to
  // `String(err || "promise rejected")` and this test reds)
  const restore = installClipboard({ write: () => Promise.reject(undefined) });
  const calls = installStrictGuest();
  try {
    const id = platformHelpers.clipboardWriteTextPromise("hello");
    await tick();
    assert.equal(calls.length, 1);
    assert.equal(calls[0][0], "rejected");
    assert.equal(calls[0][1], id);
    assert.equal(calls[0][2], "rejected", "an undefined rejection says so, not an empty string");
  } finally {
    restore();
    delete globalThis.__wasmExports;
  }
});

test("clipboard read: a non-Error rejection spells the shared fallback", async () => {
  // Same contract on the read arm: a mirror that reverted only one of the two
  // would still pass the write arm's test.
  const restore = installClipboard({ read: () => Promise.reject(0) });
  const calls = installStrictGuest();
  try {
    const id = platformHelpers.clipboardReadTextPromise();
    await tick();
    assert.equal(calls.length, 1);
    assert.equal(calls[0][0], "rejected");
    assert.equal(calls[0][1], id);
    assert.equal(calls[0][2], "0", "a falsy non-undefined rejection survives: 0 -> \"0\"");
  } finally {
    restore();
    delete globalThis.__wasmExports;
  }
});