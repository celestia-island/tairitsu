// Behaviour tests for the mirror's `fetchPromise` — the second implementation
// of the `platform-helpers.fetch-promise` WIT op, next to the runtime's own in
// `packages/browser-glue`. They must agree: `on-promise-resolved(id, value)`
// carries a required string, so the body as text; and a non-2xx answer is a
// REJECTION carrying the status, not a resolved document reading
// "404 Not Found" (the runtime bridge got that in tairitsu #269; this mirror
// still handed over every status's body — known-live-issues L14629).
//
// Run with: npm run test   (or: node --experimental-strip-types --test "test/**/*.test.ts")

import assert from "node:assert/strict";
import { createServer } from "node:http";
import test from "node:test";

globalThis.__elementHandles = new Map();
globalThis.__storeElement = (element) => {
  const handle = 1n;
  globalThis.__elementHandles.set(handle, element);
  return handle;
};

const { platformHelpers_exports: platformHelpers } = await import("../src/glue-platform.ts");

const KEY = "tairitsu-browser:full/promise-callbacks@0.2.0";

/** A guest that records every callback, enforcing the required string. */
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

test("fetch: a 200 body reaches the guest as resolved text", async () => {
  const calls = installStrictGuest();
  try {
    await withServer((_req, res) => {
      res.writeHead(200, { "content-type": "text/plain" });
      res.end("schema = 1");
    }, async (port) => {
      const id = platformHelpers.fetchPromise(`http://127.0.0.1:${port}/scene.toml`, null);
      assert.equal(typeof id, "bigint");
      await settle();
      assert.deepEqual(calls, [["resolved", id, "schema = 1"]]);
    });
  } finally {
    delete globalThis.__wasmExports;
  }
});

test("fetch: a 404 rejects with the status, it does not resolve the error page", async () => {
  const calls = installStrictGuest();
  try {
    await withServer((_req, res) => {
      res.writeHead(404, { "content-type": "text/plain" });
      res.end("no such scene");
    }, async (port) => {
      const id = platformHelpers.fetchPromise(`http://127.0.0.1:${port}/scene.toml`, null);
      await settle();
      assert.equal(calls.length, 1, `one callback, saw ${calls.map((c) => c[0]).join(",") || "none"}`);
      assert.equal(calls[0][0], "rejected", "a 404 must reject");
      assert.equal(calls[0][1], id);
      assert.match(calls[0][2], /404/, "and name the status");
    });
  } finally {
    delete globalThis.__wasmExports;
  }
});

test("fetch: a body that dies mid-read rejects instead of vanishing", async () => {
  const calls = installStrictGuest();
  try {
    await withServer((_req, res) => {
      // Headers and some bytes first, THEN die, so `fetch` resolves and it is
      // `resp.text()` that rejects. A destroy before the headers rejects the
      // fetch itself, which the outer catch handles.
      // MUT: fetch-mid-read-shape (destroy before the headers and this test
      // still passes — the outer catch takes it — but it then no longer
      // exercises the inner `.catch`, which is what it exists for)
      res.writeHead(200, { "content-type": "text/plain", "content-length": "100" });
      res.write("partial", () => {
        setTimeout(() => res.destroy(), 30);
      });
    }, async (port) => {
      const id = platformHelpers.fetchPromise(`http://127.0.0.1:${port}/scene.toml`, null);
      await settle();
      assert.equal(calls.length, 1, `one callback, saw ${calls.map((c) => c[0]).join(",") || "none"}`);
      assert.equal(calls[0][0], "rejected", "a body that dies mid-read must reject");
      assert.equal(calls[0][1], id);
      assert.match(calls[0][2], /terminated|fetch failed/i, "and name the failure");
    });
  } finally {
    delete globalThis.__wasmExports;
  }
});

test("fetch: a refused connection rejects with the error text", async () => {
  const calls = installStrictGuest();
  try {
    // Port 1 on loopback refuses without a network.
    const id = platformHelpers.fetchPromise("http://127.0.0.1:1/scene.toml", null);
    await settle();
    assert.equal(calls.length, 1, `one callback, saw ${calls.map((c) => c[0]).join(",") || "none"}`);
    assert.equal(calls[0][0], "rejected");
    assert.equal(calls[0][1], id);
    assert.equal(typeof calls[0][2], "string");
  } finally {
    delete globalThis.__wasmExports;
  }
});

test("fetch: a malformed options string rejects instead of throwing", async () => {
  const calls = installStrictGuest();
  try {
    const id = platformHelpers.fetchPromise("http://127.0.0.1:1/scene.toml", "{not json");
    await settle();
    assert.equal(calls.length, 1, `one callback, saw ${calls.map((c) => c[0]).join(",") || "none"}`);
    assert.equal(calls[0][0], "rejected");
    assert.equal(calls[0][1], id);
    assert.match(calls[0][2], /SyntaxError/, "and say what was wrong");
  } finally {
    delete globalThis.__wasmExports;
  }
});
test("fetch: a non-Error rejection still reaches the guest as a string", async () => {
  // `rejectionText` is the mirror's one spelling for the three promise
  // producers now: `Err.name + ": " + Err.message` for an `Error`, and
  // `String(value ?? "rejected")` otherwise. `String(err || "promise
  // rejected")` agreed on the first and lost the second (undefined -> its
  // own default, but a bare value went through `||`).
  const calls = installStrictGuest();
  const originalFetch = globalThis.fetch;
  try {
    globalThis.fetch = () => Promise.reject(undefined);
    const id = platformHelpers.fetchPromise("http://127.0.0.1:1/scene.toml", null);
    await settle();
    assert.equal(calls.length, 1, `one callback, saw ${calls.map((c) => c[0]).join(",") || "none"}`);
    assert.equal(calls[0][0], "rejected");
    assert.equal(calls[0][1], id);
    assert.equal(calls[0][2], "rejected", "an undefined rejection says so, not an empty string");
  } finally {
    globalThis.fetch = originalFetch;
    delete globalThis.__wasmExports;
  }
});
