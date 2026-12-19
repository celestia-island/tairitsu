// Behaviour tests for the mirror's `fetchPromiseBytes` — the second implementation
// of the `platform-helpers.fetch-promise-bytes` WIT op, next to the runtime's own in
// `packages/browser-glue` (whose `callback-bridge.test.ts` carries the same cases).
// The two must agree arm for arm: the body is handed to
// `on-promise-resolved-bytes(promise-id, value: list<u8>)` as bytes, not decoded as
// text; a non-2xx answer is a REJECTION carrying the status; a malformed options
// string is a rejection, not a throw; and a non-Error rejection spells
// `rejectionText`'s fallback.
//
// The names below are the real jco 1.42.0 output for `promise-callbacks`
// (`jco types packages/browser-worlds/wit/composed -n browser-full`):
// `onPromiseResolvedBytes(promiseId, value: Uint8Array)`. They are spelled from that
// output, never copied from the glue: a property jco never emits reads `undefined`,
// and the call drops with no error (MUT: mirror-bytes-misspells-the-export — the
// first test reds on zero calls).
//
// Run with: npm run test   (or: node --experimental-strip-types --test "test/**/*.test.ts")

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

globalThis.__elementHandles = new Map();
globalThis.__storeElement = (element) => {
  const handle = 1n;
  globalThis.__elementHandles.set(handle, element);
  return handle;
};

const { platformHelpers_exports: platformHelpers } = await import("../src/glue-platform.ts");

const KEY = "tairitsu-browser:full/promise-callbacks@0.2.0";

// A glb's first bytes: the `glTF` magic, version 2, then byte values that are not
// UTF-8 (0xFF, 0xFE, 0x80, 0xC0) and a NUL — the shape a text decode eats.
const GLB_BYTES = Uint8Array.from([
  0x67, 0x6c, 0x54, 0x46, 0x02, 0x00, 0x00, 0x00, 0xff, 0xfe, 0x80, 0xc0, 0x00, 0x0d, 0x1a, 0x0a,
]);

/** A guest that records every callback, refusing the wrong value type like jco. */
function installStrictGuest() {
  const calls = [];
  const requireString = (value) => {
    if (typeof value !== "string") throw new TypeError("expected a string, received [undefined]");
    return value;
  };
  const requireBytes = (value) => {
    if (!(value instanceof Uint8Array)) throw new TypeError("expected a Uint8Array");
    return value;
  };
  globalThis.__wasmExports = {
    [KEY]: {
      onPromiseResolved(id, value) {
        calls.push(["resolved", id, requireString(value)]);
      },
      onPromiseResolvedBytes(id, value) {
        calls.push(["resolved-bytes", id, requireBytes(value)]);
      },
      onPromiseRejected(id, error) {
        calls.push(["rejected", id, requireString(error)]);
      },
    },
  };
  return calls;
}

async function withServer(handler, run) {
  const server = createServer(handler);
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  try {
    await run(port);
  } finally {
    server.close();
  }
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 400));

const saw = (calls) => calls.map((c) => c[0]).join(",") || "none";

test("fetch bytes: a 200 body reaches the guest as resolved bytes, byte for byte", async () => {
  // The text arm (`fetchPromise`) delivers these same bytes with every non-UTF-8
  // one replaced by U+FFFD and no error anywhere; this arm is the fix.
  // MUT: mirror-bytes-reads-text-op (the glue reading `guest()?.onPromiseResolved`
  // instead of `onPromiseResolvedBytes`: `requireString` throws on the Uint8Array,
  // the outer catch reports it, and the `resolved-bytes` assertion reds)
  // MUT: mirror-bytes-misspells-the-export (any other property name: the read is
  // `undefined`, nothing is called, and `calls.length` is 0)
  // MUT: mirror-bytes-passes-text (`resp.text()` handed over as the value:
  // `requireBytes` throws and the call never records)
  const calls = installStrictGuest();
  try {
    await withServer((_req, res) => {
      res.writeHead(200, { "content-type": "model/gltf-binary" });
      res.end(Buffer.from(GLB_BYTES));
    }, async (port) => {
      const id = platformHelpers.fetchPromiseBytes(`http://127.0.0.1:${port}/scene.glb`, null);
      assert.equal(typeof id, "bigint");
      await settle();
      assert.equal(calls.length, 1, `one callback, saw ${saw(calls)}`);
      assert.equal(calls[0][0], "resolved-bytes");
      assert.equal(calls[0][1], id);
      assert.deepEqual([...calls[0][2]], [...GLB_BYTES], "every byte, including the non-UTF-8 ones");
    });
  } finally {
    delete globalThis.__wasmExports;
  }
});

test("fetch bytes: an empty body is a resolved EMPTY byte list", async () => {
  // Zero bytes is a valid answer, not a rejection and not a missing callback.
  const calls = installStrictGuest();
  try {
    await withServer((_req, res) => {
      res.writeHead(200, { "content-type": "application/octet-stream", "content-length": "0" });
      res.end();
    }, async (port) => {
      const id = platformHelpers.fetchPromiseBytes(`http://127.0.0.1:${port}/empty.glb`, null);
      await settle();
      assert.equal(calls.length, 1, `one callback, saw ${saw(calls)}`);
      assert.equal(calls[0][0], "resolved-bytes");
      assert.equal(calls[0][1], id);
      assert.equal(calls[0][2].length, 0, "zero bytes");
    });
  } finally {
    delete globalThis.__wasmExports;
  }
});
test("fetch bytes: a 404 rejects with the status, it does not resolve the error page", async () => {
  // MUT: mirror-bytes-resolves-404 (delete the `!resp.ok` gate: the 404 body
  // arrives through `onPromiseResolvedBytes` and this reds on `resolved-bytes`)
  const calls = installStrictGuest();
  try {
    await withServer((_req, res) => {
      res.writeHead(404, { "content-type": "text/plain" });
      res.end("no such scene");
    }, async (port) => {
      const id = platformHelpers.fetchPromiseBytes(`http://127.0.0.1:${port}/scene.glb`, null);
      await settle();
      assert.equal(calls.length, 1, `one callback, saw ${saw(calls)}`);
      assert.equal(calls[0][0], "rejected", "a 404 must reject");
      assert.equal(calls[0][1], id);
      assert.match(calls[0][2], /404/, "and name the status");
    });
  } finally {
    delete globalThis.__wasmExports;
  }
});

test("fetch bytes: a malformed options string rejects instead of throwing", async () => {
  // MUT: mirror-bytes-throws-on-bad-options (move `JSON.parse` out of its
  // `try`: the `fetchPromiseBytes(...)` call throws and this reds on the throw)
  const calls = installStrictGuest();
  try {
    const id = platformHelpers.fetchPromiseBytes("http://127.0.0.1:1/scene.glb", "{not json");
    await settle();
    assert.equal(calls.length, 1, `one callback, saw ${saw(calls)}`);
    assert.equal(calls[0][0], "rejected");
    assert.equal(calls[0][1], id);
    assert.match(calls[0][2], /SyntaxError/, "and say what was wrong");
  } finally {
    delete globalThis.__wasmExports;
  }
});

test("fetch bytes: a non-Error rejection still reaches the guest as a string", async () => {
  // `rejectionText` is the one spelling every producer here shares; the bytes
  // arm is new, so it is pinned on the value only its second half can spell.
  // MUT: mirror-bytes-String-or-rejection (`String(error || "promise rejected")`
  // on this arm and the `"rejected"` assertion reds)
  const calls = installStrictGuest();
  const originalFetch = globalThis.fetch;
  try {
    globalThis.fetch = () => Promise.reject(undefined);
    const id = platformHelpers.fetchPromiseBytes("http://127.0.0.1:1/scene.glb", null);
    await settle();
    assert.equal(calls.length, 1, `one callback, saw ${saw(calls)}`);
    assert.equal(calls[0][0], "rejected");
    assert.equal(calls[0][1], id);
    assert.equal(calls[0][2], "rejected", "an undefined rejection says so, not an empty string");
  } finally {
    globalThis.fetch = originalFetch;
    delete globalThis.__wasmExports;
  }
});

test("fetch bytes: a body that dies mid-read rejects instead of vanishing", async () => {
  // Headers and some bytes first, THEN die, so `fetch` resolves and it is
  // `resp.arrayBuffer()` that rejects (the inner catch).
  // MUT: mirror-bytes-drops-body-read-error (delete the `.catch` on the
  // `arrayBuffer()` read: no callback ever arrives and `calls.length` is 0)
  const calls = installStrictGuest();
  try {
    await withServer((_req, res) => {
      res.writeHead(200, { "content-type": "model/gltf-binary", "content-length": "100" });
      res.write(Buffer.from(GLB_BYTES), () => {
        setTimeout(() => res.destroy(), 30);
      });
    }, async (port) => {
      const id = platformHelpers.fetchPromiseBytes(`http://127.0.0.1:${port}/scene.glb`, null);
      await settle();
      assert.equal(calls.length, 1, `one callback, saw ${saw(calls)}`);
      assert.equal(calls[0][0], "rejected", "a body that dies mid-read must reject");
      assert.equal(calls[0][1], id);
      assert.match(calls[0][2], /terminated|fetch failed/i, "and name the failure");
    });
  } finally {
    delete globalThis.__wasmExports;
  }
});

// ---------------------------------------------------------------------------
// Parity lock: the two hand-synced copies of the bytes arm.
//
// `fetchPromiseBytes` lives twice — the runtime source and this mirror — and
// nothing else enforces that they agree (the same gap `clipboard-parity.test.ts`
// closes for `copyToClipboard`). Reverting one copy alone leaves its own suite
// green, and the mirror is the copy npm consumers receive. This reads BOTH
// sources and pins the lines the bytes arm cannot lose: the byte read, the
// export name, the status gate, and the body-read catch.
// MUT: fetch-bytes-parity (either copy losing one of those lines reds the parity
// test that names it; the mutation was run against each copy in turn)
// ---------------------------------------------------------------------------

const npmRoot = join(dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = join(npmRoot, "..", "..", "..");
const RUNTIME = join(repoRoot, "packages", "browser-glue", "src", "runtime", "platformHelpers.ts");
const MIRROR = join(npmRoot, "src", "glue-platform.ts");

function bytesArm(source) {
  const start = source.indexOf("fetchPromiseBytes(");
  assert.notEqual(start, -1, "fetchPromiseBytes not found in source");
  const end = source.indexOf("\n  },", start);
  assert.ok(end > start, "fetchPromiseBytes has no closing brace");
  return source.slice(start, end);
}

test("MUT: fetch-bytes-parity — the byte read and the bytes export are in BOTH copies", () => {
  for (const [label, path] of [["runtime", RUNTIME], ["mirror", MIRROR]]) {
    const arm = bytesArm(readFileSync(path, "utf8"));
    assert.match(arm, /[.]arrayBuffer[(][)]/, `${label} (${path}) does not read the body as bytes`);
    assert.match(arm, /new Uint8Array[(]buffer[)]/, `${label} (${path}) does not hand over a Uint8Array`);
    // The runtime binds `const guest = …` and reads `guest?.onPromiseResolvedBytes`;
    // the mirror reaches through a `guest()` helper. Either spelling, the same jco name.
    assert.match(arm, /guest(?:[(][)])?[?]\.onPromiseResolvedBytes/, `${label} (${path}) lost the jco name onPromiseResolvedBytes`);
  }
});

test("MUT: fetch-bytes-parity — the status gate and the body-read catch are in BOTH copies", () => {
  for (const [label, path] of [["runtime", RUNTIME], ["mirror", MIRROR]]) {
    const arm = bytesArm(readFileSync(path, "utf8"));
    assert.match(
      arm,
      /if [(]!resp[.]ok[)] [{]\s*reject[(]resp[.]status \+ " " \+ resp[.]statusText[)];\s*return;/,
      `${label} (${path}) lost the non-2xx rejection`,
    );
    // The byte read's own `.catch` (a body that dies mid-read), followed by the
    // fetch's outer `.catch` — a block in the runtime, a `reject(…)` call in the
    // mirror, both landing on `rejectionText` / `onPromiseRejected`.
    // MUT: fetch-bytes-parity (deleting either catch from either copy reds this)
    assert.match(
      arm,
      /[.]arrayBuffer[(][)]\s*[.]then[(][(]buffer[)] => [{][\s\S]*?[}]\)\s*[.]catch[(][(]error[)] => reject[(]rejectionText[(]error[)][)][)];/,
      `${label} (${path}) lost the body-read catch`,
    );
    assert.match(
      arm,
      /[}][)]\s*[.]catch[(][(]error[)] => (?:reject[(]rejectionText[(]error[)][)]|[{][\s\S]*?onPromiseRejected)/,
      `${label} (${path}) lost the fetch's outer catch`,
    );
  }
});
