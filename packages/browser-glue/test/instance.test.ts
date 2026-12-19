// W4: per-instance handle tables, dispose-time reclaim, and instance isolation.
//
// The three regressions these pin, in the order the task names them:
//   1. two instances on one page must not see each other's handles;
//   2. a disposed instance's handles must stop resolving (the table is
//      cleared), and its listeners/observers/timers must be reclaimed;
//   3. `globalThis` must carry no mutable handle state — only delegating
//      accessors to the current instance.

import assert from "node:assert/strict";
import { readdir, readFile } from "node:fs/promises";
import { register } from "node:module";
import { join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

// The runtime sources import each other WITHOUT an extension (bundler style).
// `platformHelpers.ts` gained a `./callbackValues` import, which Node's ESM
// resolver cannot find without the hook the other two suites already register.
register("./ts-resolve-hook.ts", import.meta.url);

const here = fileURLToPath(new URL(".", import.meta.url));
const INSTANCE_MODULE = resolve(here, "../src/runtime/instance.ts");
const {
  TairitsuInstance,
  claimGuest,
  createInstance,
  currentInstance,
  disposeInstance,
  installGlobalDelegates,
  installInstanceApi,
  listInstances,
  setCurrentInstance,
  withInstance,
} = await import(INSTANCE_MODULE);

installGlobalDelegates();
installInstanceApi();

/** Store a value the way the generated glue does, on a chosen instance. */
function store(instance, value) {
  return withInstance(instance, () => {
    const handle = globalThis.__nextHandle++;
    globalThis.__elementHandles.set(handle, value);
    return handle;
  });
}

test("handles are stored per instance, not per page", () => {
  const a = createInstance();
  const b = createInstance();

  const fromA = store(a, { owner: "a" });
  const fromB = store(b, { owner: "b" });

  // Handle numbers are instance-scoped (`nextHandle` is seeded from the
  // instance id), so a handle minted by B never resolves in A — it fails as
  // "not found" instead of silently naming A's object with the same number.
  assert.notEqual(fromA, fromB, "two instances minted the same handle number");
  assert.equal(a.tables.elementHandles.get(fromA).owner, "a");
  assert.equal(b.tables.elementHandles.get(fromB).owner, "b");
  assert.equal(a.tables.elementHandles.get(fromB), undefined, "B's handle resolved in A");
  assert.equal(b.tables.elementHandles.get(fromA), undefined, "A's handle resolved in B");

  // … and the delegating accessor follows the current instance.
  assert.equal(withInstance(a, () => globalThis.__elementHandles.get(fromA).owner), "a");
  assert.equal(withInstance(b, () => globalThis.__elementHandles.get(fromB).owner), "b");

  disposeInstance(a);
  disposeInstance(b);
});

test("EVERY handle counter is per instance and never collides", () => {
  const a = createInstance();
  const b = createInstance();
  // Derived from the instance's own counter bag, not hand-listed: a hand-kept
  // list silently missed `nextMediaQueryListHandle` when the match-media work
  // added it, so a page-global counter (the exact bug class this pins) would
  // have gone green. Enumerating `a.counters` makes a new counter self-covering.
  const names = Object.keys(a.counters).filter((name) => name.startsWith("next"));
  assert.ok(names.length >= 9, `expected the counter bag, got ${names.length}`);
  for (const name of names) {
    assert.notEqual(a.counters[name], b.counters[name], `${name} is shared across instances`);
    assert.equal(typeof a.counters[name], "bigint", `${name} is not a bigint counter`);
  }
  disposeInstance(a);
  disposeInstance(b);
});

test("the page-global indexes are delegated too", () => {
  for (const name of [
    "__elementReverseMap",
    "__listenerByElement",
    "__tairitsuResizeListeners",
    "__tairitsuScrollListeners",
    "__tairitsuWsCallbacks",
    "__subEventHandles",
  ]) {
    const descriptor = Object.getOwnPropertyDescriptor(globalThis, name);
    assert.ok(descriptor, `${name} is not defined`);
    assert.equal(typeof descriptor.get, "function", `${name} is not a delegating accessor`);
  }
});

test("disposing an instance clears its handles (old handles stop resolving)", () => {
  const instance = createInstance();
  const handle = store(instance, { owner: "gone" });
  assert.equal(instance.tables.elementHandles.has(handle), true);

  assert.equal(disposeInstance(instance), true);
  assert.equal(instance.disposed, true);
  assert.equal(instance.tables.elementHandles.has(handle), false, "handle survived dispose");
  // The contract W4 pins: the existing lookups throw for an unknown handle.
  withInstance(instance, () => {
    assert.throws(
      () => {
        const el = globalThis.__elementHandles.get(handle);
        if (!el) throw new Error(`Element handle ${handle} not found`);
      },
      /not found/,
    );
  });
});

test("dispose reclaims listeners, observers, timers and intervals", () => {
  const instance = createInstance();

  const listeners = [];
  const fakeTarget = {
    removeEventListener(type, handler) {
      listeners.push([type, handler]);
    },
  };
  const handler = () => {};
  instance.reclaimables.listeners.add({ target: fakeTarget, handler, type: "click" });

  let disconnected = 0;
  instance.reclaimables.observers.add({ disconnect: () => disconnected++ });

  const cleared = [];
  const originalClearTimeout = globalThis.clearTimeout;
  const originalClearInterval = globalThis.clearInterval;
  globalThis.clearTimeout = (id) => cleared.push(["timeout", id]);
  globalThis.clearInterval = (id) => cleared.push(["interval", id]);
  try {
    instance.reclaimables.timers.add(11);
    instance.reclaimables.intervals.add(22);
    disposeInstance(instance);
  } finally {
    globalThis.clearTimeout = originalClearTimeout;
    globalThis.clearInterval = originalClearInterval;
  }

  assert.deepEqual(listeners, [["click", handler]], "the listener was not removed");
  assert.equal(disconnected, 1, "the observer was not disconnected");
  assert.deepEqual(cleared, [["timeout", 11], ["interval", 22]]);
  assert.equal(instance.reclaimables.listeners.size, 0);
  assert.equal(instance.reclaimables.timers.size, 0);
});

test("listeners and observers created through the glue are owned by the instance", async () => {
  // The reclaimables table is only useful if the registration sites actually
  // feed it. This drives the real `addEventListener` export against a fake
  // element and checks the instance owns the listener (and dispose removes it).
  // Import the helper module first: it installs `__lookupElement`, which the
  // the `__lookupElement` helper the exports rely on (the shipped bundle does
  // the same through `runtime/index.ts`).
  await import("../src/runtime/helpers.ts");
  const { eventTarget_exports } = await import("../src/runtime/eventTarget.ts");
  const instance = createInstance();
  const previous = setCurrentInstance(instance);
  const removed = [];
  const fakeElement = {
    addEventListener: () => {},
    removeEventListener: (type, handler) => removed.push([type, handler]),
  };
  try {
    instance.tables.elementHandles.set(7n, fakeElement);
    const listenerHandle = eventTarget_exports.addEventListener(7n, "click", false);
    assert.equal(typeof listenerHandle, "bigint");
    assert.equal(instance.reclaimables.listeners.size, 1, "the listener was not registered");
    const [entry] = [...instance.reclaimables.listeners];
    assert.equal(entry.target, fakeElement);
    assert.equal(entry.type, "click");
    disposeInstance(instance);
    assert.equal(removed.length, 1, "dispose did not remove the listener");
    assert.equal(removed[0][0], "click");
  } finally {
    setCurrentInstance(previous);
  }
});

test("disposing twice is reported, not silently repeated", () => {
  const instance = createInstance();
  assert.equal(disposeInstance(instance), true);
  assert.equal(disposeInstance(instance), false);
});

test("disposing one instance never touches another", () => {
  const a = createInstance();
  const b = createInstance();
  const keepB = store(b, { owner: "survivor" });

  disposeInstance(a);
  assert.equal(b.disposed, false);
  assert.equal(b.tables.elementHandles.get(keepB).owner, "survivor");
  assert.equal(withInstance(b, () => globalThis.__elementHandles.get(keepB).owner), "survivor");
  disposeInstance(b);
});

test("currentInstance() creates the page default on first use", () => {
  setCurrentInstance(null);
  const implicit = currentInstance();
  assert.ok(implicit instanceof TairitsuInstance);
  assert.equal(implicit.disposed, false);
  assert.ok(listInstances().includes(implicit));
});

test("every delegate name maps to a real table (the scroll regression)", async () => {
  // The first version shipped `__tairitsuScrollListeners` pointing at a table
  // key that did not exist (the field was `scrollListeners`), so the getter was
  // undefined and `onScroll` threw on every guest call. Every delegate must
  // resolve to a Map/Set/WeakMap, never undefined.
  await import("../src/runtime/helpers.ts");
  const instance = createInstance();
  const previous = setCurrentInstance(instance);
  const originalWindow = globalThis.window;
  try {
    const names = [
      "__elementHandles",
      "__documentHandles",
      "__nodeHandles",
      "__textHandles",
      "__mutationRecordHandles",
      "__resizeObserverEntryHandles",
      "__resizeObserverSizeHandles",
      "__domRectHandles",
      "__listenerHandles",
      "__eventHandles",
      "__dispatchingEvents",
      "__tairitsuScrollListeners",
      "__listenerByElement",
      "__tairitsuResizeListeners",
      "__tairitsuWsCallbacks",
      "__subEventHandles",
      "__nodeIdentity",
    ];
    // `__elementReverseMap` is deliberately absent until the reverse index is
    // built (an eager empty Map would make its builder early-return), so it is
    // checked below rather than here.
    for (const name of names) {
      const value = globalThis[name];
      assert.ok(
        value instanceof Map || value instanceof Set || value instanceof WeakMap,
        `${name} resolves to ${typeof value} instead of a table`,
      );
    }
    // …and the guest-facing port that used it still works (node has no
    // `window`, so give it the two methods the port calls).
    const windowCalls = [];
    globalThis.window = {
      addEventListener: (type) => windowCalls.push(["add", type]),
      removeEventListener: (type) => windowCalls.push(["remove", type]),
    };
    const { platformHelpers_exports } = await import("../src/runtime/platformHelpers.ts");
    const handle = platformHelpers_exports.onScroll(1n);
    assert.equal(typeof handle, "bigint", "onScroll no longer returns a handle");
    assert.equal(instance.tables.tairitsuScrollListeners.size, 1, "the scroll handler was not stored");
    assert.deepEqual(windowCalls[0], ["add", "scroll"]);
    disposeInstance(instance);
    assert.deepEqual(windowCalls.at(-1), ["remove", "scroll"], "dispose did not remove the listener");
  } finally {
    globalThis.window = originalWindow;
    setCurrentInstance(previous);
  }
});

test("withInstance restores the previous instance even when the call throws", () => {
  const a = createInstance();
  const b = createInstance();
  setCurrentInstance(a);
  assert.throws(() =>
    withInstance(b, () => {
      assert.equal(currentInstance(), b);
      throw new Error("boom");
    }),
  );
  assert.equal(currentInstance(), a, "the previous instance was not restored");
  setCurrentInstance(null);
  disposeInstance(a);
  disposeInstance(b);
});

test("disposing the current instance clears the pointer, and counters reset to the seed", () => {
  const instance = createInstance();
  setCurrentInstance(instance);
  const before = instance.counters.nextHandle;
  store(instance, "x");
  assert.ok(instance.counters.nextHandle > before);
  disposeInstance(instance);
  assert.equal(globalThis.__TAIRITSU_INSTANCES__.list().includes(instance), false);
  assert.equal(currentInstance() === instance, false, "the disposed instance stayed current");
  assert.equal(instance.counters.nextHandle, instance.seed, "the counter did not reset to the seed");
});

test("a refused boot is TERMINAL in the page template (source pin)", async () => {
  const page = await readFile(resolve(here, "../../packager/src/wasm/boot.template.js"), "utf8");
  assert.match(page, /guestRefused = claimErr/, "the refusal is not remembered");
  assert.match(page, /bootSurface\.fail\('guest-active'/, "the refusal is not reported");
  assert.match(
    page,
    /if \(!guestRefused\) try \{/,
    "the boot does not abort after a refused claim",
  );
});

test("the boot template disposes its instance on a failed boot (source pin)", async () => {
  const page = await readFile(resolve(here, "../../packager/src/wasm/boot.template.js"), "utf8");
  assert.match(page, /instanceApi\.dispose\(bootInstance\)/, "a failed boot no longer reclaims");
  assert.match(page, /instanceApi\.create\(\)/, "the boot no longer creates an instance");
});

test("every creation site registers, and dispose reclaims it", async () => {
  // One table of (site, create, expected bucket). Each entry drives the REAL
  // export against stubs and asserts the instance owns what it created — the
  // registrations the review found ungated.
  await import("../src/runtime/helpers.ts");
  const instance = createInstance();
  const previous = setCurrentInstance(instance);
  claimGuest(instance);

  const cleared = [];
  const originalWindow = globalThis.window;
  const originalRaf = globalThis.requestAnimationFrame;
  const originalCancelRaf = globalThis.cancelAnimationFrame;
  const originalClearTimeout = globalThis.clearTimeout;
  const originalClearInterval = globalThis.clearInterval;
  globalThis.window = {
    setTimeout: () => 101,
    setInterval: () => 202,
    requestAnimationFrame: () => 303,
    addEventListener: () => {},
    removeEventListener: () => {},
  };
  globalThis.requestAnimationFrame = () => 303;
  globalThis.cancelAnimationFrame = (id) => cleared.push(["raf", id]);
  globalThis.clearTimeout = (id) => cleared.push(["timeout", id]);
  globalThis.clearInterval = (id) => cleared.push(["interval", id]);

  try {
    const { platformHelpers_exports: ph } = await import("../src/runtime/platformHelpers.ts");

    // timers / intervals / animation frames: registered AT CREATION
    ph.setTimeout(1n, 10);
    assert.ok(instance.reclaimables.timers.has(101), "setTimeout did not register its timer");
    ph.setInterval(1n, 10);
    assert.ok(instance.reclaimables.intervals.has(202), "setInterval did not register its interval");
    ph.requestAnimationFrame(1n);
    assert.ok(instance.reclaimables.frames.has(303), "rAF did not register its frame");

    // the resize listener
    ph.onResizeCallback?.(1n);
    assert.ok(
      instance.reclaimables.listeners.size >= 1,
      "the resize callback did not register its listener",
    );

    // observers (stub constructors: node has neither)
    const observers = [];
    globalThis.ResizeObserver = class {
      constructor() {
        observers.push(this);
      }
      observe() {}
      disconnect() {
        this.disconnected = true;
      }
    };
    globalThis.MutationObserver = globalThis.ResizeObserver;
    ph.createResizeObserver(1n);
    ph.createMutationObserver(1n);
    const platformHelpersObservers = instance.reclaimables.observers.size;
    assert.ok(platformHelpersObservers >= 2, "platform-helpers observers were not registered");

    // The three observer MODULES export observe/unobserve/disconnect (not
    // `create`), so they are driven through `observe` — the site that owns the
    // constructor. A no-op call would leave the count unchanged.
    const { resizeObserver_exports } = await import("../src/runtime/resizeObserver.ts");
    const { mutationObserver_exports } = await import("../src/runtime/mutationObserver.ts");
    const { observers_exports } = await import("../src/runtime/observers.ts");
    // `observe(self, target, options)` looks BOTH handles up as elements, so
    // the stub observer is stored as an element handle too — exactly the shape
    // the guest uses.
    const fakeEl = { nodeType: 1 };
    instance.tables.elementHandles.set(9n, fakeEl);
    instance.tables.nodeHandles.set(9n, fakeEl);
    for (const [name, exports] of [
      ["resizeObserver", resizeObserver_exports],
      ["mutationObserver", mutationObserver_exports],
      ["observers", observers_exports],
    ]) {
      assert.equal(typeof exports.observe, "function", `${name} has no observe export`);
      const stubObserver = {
        observed: [],
        observe(target, options) {
          this.observed.push([target, options]);
        },
        unobserve() {},
        disconnect() {
          this.disconnected = true;
        },
      };
      const selfHandle = 90n + BigInt(instance.reclaimables.observers.size);
      instance.tables.elementHandles.set(selfHandle, stubObserver);
      const before = instance.reclaimables.observers.size;
      exports.observe(selfHandle, 9n, { childList: true });
      assert.equal(stubObserver.observed.length, 1, `${name}.observe did not reach the stub`);
      assert.ok(
        instance.reclaimables.observers.size > before,
        `${name}.observe did not register its observer`,
      );
    }

    // …and dispose reclaims all of them
    const registeredObservers = [...instance.reclaimables.observers];
    disposeInstance(instance);
    assert.ok(cleared.some(([kind, id]) => kind === "timeout" && id === 101), "timer not cleared");
    assert.ok(cleared.some(([kind, id]) => kind === "interval" && id === 202), "interval not cleared");
    assert.ok(cleared.some(([kind, id]) => kind === "raf" && id === 303), "frame not cancelled");
    assert.ok(
      registeredObservers.every((observer) => observer.disconnected === true),
      "an observer was not disconnected",
    );
  } finally {
    globalThis.window = originalWindow;
    globalThis.requestAnimationFrame = originalRaf;
    globalThis.cancelAnimationFrame = originalCancelRaf;
    globalThis.clearTimeout = originalClearTimeout;
    globalThis.clearInterval = originalClearInterval;
    setCurrentInstance(previous);
  }
});

test("WebSocket creation registers and dispose closes it", async () => {
  await import("../src/runtime/helpers.ts");
  const instance = createInstance();
  const previous = setCurrentInstance(instance);
  claimGuest(instance);
  const closed = [];
  const sockets = [];
  const originalWebSocket = globalThis.WebSocket;
  globalThis.WebSocket = class {
    constructor(url) {
      this.url = url;
      sockets.push(this);
    }
    close() {
      closed.push(this.url);
    }
    addEventListener() {}
    send() {}
  };
  try {
    const { platformHelpers_exports: ph } = await import("../src/runtime/platformHelpers.ts");
    const connect = ph.connectWebSocket || ph.connect_websocket;
    assert.equal(typeof connect, "function", "no WebSocket connect export");
    connect.call(ph, "ws://example.test/socket", 1n, 1n, 1n, 1n);
    assert.equal(instance.reclaimables.sockets.size, 1, "the socket was not registered");
    disposeInstance(instance);
    assert.deepEqual(closed, ["ws://example.test/socket"], "dispose did not close the socket");
  } finally {
    globalThis.WebSocket = originalWebSocket;
    setCurrentInstance(previous);
  }
});

test("a second guest is refused, never silently pushed aside (the W4 contract)", () => {
  const first = createInstance();
  const second = createInstance();
  claimGuest(first);
  assert.equal(globalThis.__TAIRITSU_INSTANCES__.active(), first);
  assert.throws(() => claimGuest(second), /already owns this page/);
  // …and the first keeps the surface it took.
  assert.equal(globalThis.__TAIRITSU_INSTANCES__.active(), first);
  disposeInstance(first);
  // After the owning guest is gone, the next one may claim it.
  claimGuest(second);
  assert.equal(globalThis.__TAIRITSU_INSTANCES__.active(), second);
  disposeInstance(second);
});

test("the glue ships no blob modules and no import map (W5 pin)", async () => {
  // The retired path: stringify each interface, mint a blob URL per module and
  // inject an inline `<script type="importmap">`. Under `script-src 'self'` that
  // dies, and an import map cannot be declared twice. The interfaces are real
  // ESM files at build time now, so none of these may come back.
  const roots = [
    resolve(here, "../src/runtime"),
  ];
  const forbidden = [/new\s+Blob\s*\(/, /createObjectURL/, /revokeObjectURL/, /importmap/i];
  const offenders = [];
  for (const root of roots) {
    const walk = async (dir) => {
      const entries = await readdir(dir, { withFileTypes: true });
      for (const entry of entries) {
        const path = join(dir, entry.name);
        if (entry.isDirectory()) {
          await walk(path);
          continue;
        }
        if (!entry.name.endsWith(".ts")) continue;
        const source = await readFile(path, "utf8");
        for (const pattern of forbidden) {
          if (pattern.test(source)) offenders.push(`${path}: ${pattern}`);
        }
      }
    };
    await walk(root);
  }
  assert.deepEqual(offenders, [], "the retired blob/import-map path reappeared");
});

test("the build-time glue modules are real ESM with named exports (W5)", async () => {
  // The packager rewrites the wrapper's `@tairitsu-glue/<name>` specifiers to
  // `../glue/<name>.js`, so those files must exist and export named bindings.
  const { execFileSync } = await import("node:child_process");
  const { mkdtemp, rm } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const packageRoot = resolve(here, "..");
  const emitter = resolve(packageRoot, "scripts/emit-glue-esm.ts");
  // Emit into a FRESH directory: stale artifacts in `dist/glue` would otherwise
  // satisfy the assertions even when the emitter emits nothing.
  const glueDir = await mkdtemp(join(tmpdir(), "w5-glue-"));
  execFileSync(process.execPath, ["--experimental-strip-types", emitter], {
    cwd: packageRoot,
    stdio: "pipe",
    env: { ...process.env, GLUE_ESM_OUT: glueDir },
  });
  const files = (await readdir(glueDir)).filter((name) => name.endsWith(".js"));
  assert.ok(files.length >= 20, `expected the interface modules, got ${files.length}`);
  const documentModule = await readFile(join(glueDir, "document.js"), "utf8");
  assert.match(documentModule, /^export const createElement/m, "no named export emitted");
  assert.equal(
    /new\s+Blob\s*\(/.test(documentModule),
    false,
    "an emitted module still builds a blob",
  );
  // Every interface the registry declares must have a file — the check that
  // catches a wrong name (once shipped `css-inline-style` instead of
  // `element-css-inline-style`, so a real wrapper's import 404'd).
  const registry = await readFile(resolve(packageRoot, "src/runtime/registry.ts"), "utf8");
  const declared = [...registry.matchAll(/"@tairitsu-glue\/([a-z0-9-]+)"\s*:/g)].map((m) => m[1]);
  assert.ok(declared.length >= 20, `registry declares ${declared.length} interfaces`);
  for (const name of declared) {
    assert.ok(
      files.includes(`${name}.js`),
      `no emitted module for @tairitsu-glue/${name}`,
    );
  }
  // The export count is the interface surface, not a byproduct of the scanner:
  // 377 named functions across the 32 interfaces (a paren-scanning relapse once
  // inflated this to 364 by recording parameter names). The count moved
  // 299 -> 306 when `media-query-list` (6 ops) and `window.match-media` (1) were
  // wired: an interface-level gate could not see that either was missing — and
  // 306 -> 308 when `mutation-record`'s `get-added-nodes` / `get-removed-nodes`
  // were wired into the runtime table (they had shipped only in the generator's
  // unwired `glue/dom.ts`, so a guest calling them trapped). 308 -> 322 when the
  // page lane got `html-option-element` (13 ops) and `document.create-element-ns`
  // (1): both were imported by every component built against `tairitsu-web` and
  // neither had a host implementation, so no page could boot at all. 322 -> 323
  // when `island-markdown` was wired: one interface, one op (`render`), and the
  // default capability set below moved 27 -> 28 with it. 323 -> 342 when the
  // canvas host path was wired: `html-canvas-element` (8 ops), `canvas-rect`
  // (3) and `canvas-fill-stroke-styles` (8) — 19 declared, 13 implemented and
  // 6 full-signature stubs that throw `not-implemented` (`to-blob`,
  // `transfer-control-to-offscreen`, and the four gradient/pattern creators).
  // The stubs are exported all the same because the WIT declares them and jco
  // resolves every declared op at instantiate, so they add to the surface.
  // 342 -> 377 when the handwritten WebGL subset was wired: `webgl` declares 35
  // ops and exports 35, every one a call-through. 31 -> 32 interfaces with it.
  // 377 -> 408 when its WebGL 2 half joined (tairitsu #268): 31 more ops on the
  // same interface, same count of interfaces. The pin was not moved with them
  // and the test read red on master until this.
  // 408 -> 409 when `platform-helpers.fetch-promise-bytes` joined the promise
  // bridge: one op on an interface that was already wired.
  const total = files.reduce(async (sumPromise, name) => {
    const source = await readFile(join(glueDir, name), "utf8");
    return (await sumPromise) + (source.match(/^export const /gm) || []).length;
  }, Promise.resolve(0));
  assert.equal(await total, 409, "the emitted export surface changed");

  const manifest = JSON.parse(await readFile(join(glueDir, "manifest.json"), "utf8"));
  assert.ok(manifest.interfaces.length >= 20);
  assert.equal(
    manifest.interfaces.length,
    files.length - 0,
    "the manifest and the emitted module count disagree",
  );
  await rm(glueDir, { recursive: true, force: true });
});

test("the default capability set is data, and it matches the registry (W6)", async () => {
  const { execFileSync } = await import("node:child_process");
  const { mkdtemp, rm } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const packageRoot = resolve(here, "..");
  const glueDir = await mkdtemp(join(tmpdir(), "w6-caps-"));
  execFileSync(process.execPath, ["--experimental-strip-types", resolve(packageRoot, "scripts/emit-glue-esm.ts")], {
    cwd: packageRoot,
    stdio: "pipe",
    env: { ...process.env, GLUE_ESM_OUT: glueDir },
  });
  const defaults = JSON.parse(
    await readFile(join(glueDir, "default-capabilities.json"), "utf8"),
  );
  const registry = await readFile(resolve(packageRoot, "src/runtime/registry.ts"), "utf8");
  const declared = [...registry.matchAll(/"@tairitsu-glue\/([a-z0-9-]+)"\s*:/g)]
    .map((match) => match[1])
    .sort();
  assert.deepEqual(
    defaults.interfaces,
    declared,
    "the default set drifted from the glue registry (silent capability growth)",
  );
  assert.deepEqual(
    defaults.wasiModules,
    ["cli", "clocks", "filesystem", "io", "random", "sockets"],
    "the default WASI set changed",
  );
  // 25 -> 26 when `media-query-list` was wired (see media-query.test.ts), 26 -> 27
  // when `html-option-element` was, 27 -> 28 when `island-markdown` was, 28 -> 31
  // when the canvas host path was wired (`html-canvas-element`, `canvas-rect`,
  // `canvas-fill-stroke-styles` — a canvas-drawing component imports all three),
  // 31 -> 32 when the handwritten WebGL subset was wired (`webgl`):
  // the default capability set is derived from the registry, so a new interface
  // MUST move this number rather than slip into every component silently.
  assert.equal(defaults.interfaces.length, 32, "the default interface count changed");
  await rm(glueDir, { recursive: true, force: true });
});

test("the boot filters imports by the declaration (W6 source pin)", async () => {
  const { execFileSync } = await import("node:child_process");
  const { mkdtemp, rm } = await import("node:fs/promises");
  const { tmpdir } = await import("node:os");
  const packageRoot = resolve(here, "..");
  // A FRESH emission: `dist/` is gitignored, so reading it makes the documented
  // gate red on a clean checkout and decouples the pin from the emitter.
  const emitterOut = await mkdtemp(join(tmpdir(), "w6-pin-"));
  execFileSync(
    process.execPath,
    ["--experimental-strip-types", resolve(packageRoot, "scripts/emit-glue-esm.ts")],
    { cwd: packageRoot, stdio: "pipe", env: { ...process.env, GLUE_ESM_OUT: emitterOut } },
  );
  const boot = await readFile(resolve(here, "../../packager/src/wasm/boot.template.js"), "utf8");
  assert.match(boot, /const declaredInterfaces = new Set/, "no declared-interface set");
  assert.match(
    boot,
    /if \(!declaredInterfaces\.has\(ifaceName\)\) \{[\s\S]{0,120}?continue;/,
    "the boot injects interfaces it was not authorized for",
  );
  assert.match(
    boot,
    /does not provide: /,
    "a declared-but-missing interface is not reported before instantiate",
  );
  assert.equal(
    /for \(const \[shortName, exports\] of Object\.entries\(globalThis\.__TAIRITSU_GLUE__\.INTERFACES\)\) \{\n\s*const ifaceName[\s\S]{0,80}?imports\[fullName\] = exports;\n\s*\}/.test(boot),
    false,
    "the pre-W6 unfiltered injection is back",
  );
  // The emitted modules enforce it too (W5 made their imports static).
  const emitted = await readFile(join(emitterOut, "document.js"), "utf8");
  assert.match(emitted, /capability denied/, "the emitted module does not check the declaration");
  const defaults = JSON.parse(await readFile(join(emitterOut, "default-capabilities.json"), "utf8"));
  assert.ok(
    Array.isArray(defaults.interfaces) && defaults.interfaces.length === 32,
    "the emitted default set is not usable as data",
  );
  await rm(emitterOut, { recursive: true, force: true });
});

test("buildImports injects only what the declaration names (behavioural)", async () => {
  // Extract the real `buildImports` from the boot template and drive it: a
  // source-grep pin cannot tell an unfiltered second loop from the filter.
  const boot = await readFile(resolve(here, "../../packager/src/wasm/boot.template.js"), "utf8");
  const start = boot.indexOf("const normalizeInterface = (name) =>");
  assert.ok(start > 0, "normalizeInterface not found");
  const start2 = boot.indexOf("const buildImports = async (capabilities) => {");
  assert.ok(start > 0, "buildImports not found");
  const end = boot.indexOf("\n        };", start2);
  assert.ok(end > start, "buildImports does not end where expected");
  const body = boot.slice(start, end + "\n        };".length);

  const glue = {
    INTERFACES: {
      "@tairitsu-glue/document": { createElement: () => ({}) },
      "@tairitsu-glue/element-css-inline-style": { getStyle: () => ({}) },
    },
  };
  const calls = [];
  globalThis.__TAIRITSU_GLUE__ = glue;
  globalThis.__wasiShimModules = null;
  globalThis.__TAIRITSU_CAPABILITIES__ = { interfaces: [], wasiModules: [] };
  const originalFetch = globalThis.fetch;
  const originalImport = globalThis.__w6_import_shim__;
  try {
    const factory = new Function(
      "globalThis",
      body + "\nreturn buildImports;",
    );
    const buildImports = factory(globalThis);
    const declared = await buildImports({ interfaces: ["document"], wasiModules: [] });
    const keys = Object.keys(declared);
    assert.deepEqual(keys, ["tairitsu-browser:full/document@0.2.0"], "injected beyond the declaration");
    assert.deepEqual(globalThis.__TAIRITSU_SKIPPED_IMPORTS__, [
      "tairitsu-browser:full/element-css-inline-style@0.2.0",
    ]);
    // An unknown WASI module must fail like an unknown interface. The error KIND
    // (capability-denied vs instantiate-failed) is asserted end-to-end by the
    // `capability-wasi` browser scenario, which is where the classifier runs.
    await assert.rejects(
      () => buildImports({ interfaces: ["document"], wasiModules: ["nope"] }),
      /WASI modules the host does not provide/,
    );
    // Declared but the host cannot provide it.
    await assert.rejects(
      () => buildImports({ interfaces: ["does-not-exist"], wasiModules: [] }),
      /does not provide/,
    );
    calls.push(keys.length);
  } finally {
    globalThis.fetch = originalFetch;
    globalThis.__w6_import_shim__ = originalImport;
    delete globalThis.__TAIRITSU_GLUE__;
    delete globalThis.__TAIRITSU_SKIPPED_IMPORTS__;
  }
  assert.deepEqual(calls, [1]);
});

test("the worker lane exists and terminate is the hard kill (W7 pin)", async () => {
  const boot = await readFile(resolve(here, "../../packager/src/wasm/boot.template.js"), "utf8");
  // opt-in only: the default must stay the main thread
  assert.match(boot, /tairitsuWorker/, "no worker opt-in attribute");
  assert.match(boot, /new Worker\(\s*\n?\s*new URL\('glue-worker\.js'/, "no worker host");
  assert.match(boot, /const terminateWorkerHost = \(\) => \{/, "no terminate path");
  assert.match(
    boot,
    /workerHost\.terminate\(\)[\s\S]{0,200}?instanceApi\.dispose\(bootInstance\)/,
    "terminate does not dispose the W4 instance",
  );
  assert.match(
    boot,
    /globalThis\.__TAIRITSU_WORKER__ = \{/,
    "the hard kill is not exposed",
  );
  // the worker host refuses DOM-capability declarations (it has no DOM)
  const host = await readFile(resolve(here, "../../packager/src/wasm/worker.template.js"), "utf8");
  // The wrapper must go through the loader: a hardcoded path is exactly the
  // defect two review rounds found, and it must never come back silently.
  assert.match(
    host,
    /instantiateWithWrapper\(imports\)/,
    "the worker host does not use the wrapper loader",
  );
  assert.equal(
    /component-wrapper\/component\.js/.test(host),
    false,
    "the worker host hardcodes a wrapper path",
  );
  assert.match(host, /this lane cannot provide/, "the worker host does not refuse DOM capabilities");
  assert.match(host, /kind: "capability-denied"/, "the refusal is not a capability failure");
});

test("the mount root is a host container, and the default path is unchanged (W8 pin)", async () => {
  const boot = await readFile(resolve(here, "../../packager/src/wasm/boot.template.js"), "utf8");
  assert.match(boot, /tairitsuRoot/, "no host mount-root channel");
  // A host container is refused when it IS the shell, or when a page-level #app
  // lives elsewhere: the guest clears whatever it mounts into.
  assert.match(boot, /mount-root-conflict/, "the shell/container conflict is not refused");
  // A named root that does not exist fails closed with its own kind.
  assert.match(boot, /mount-root-missing/, "a missing named root is not refused");
  // The container is never adopted as the mount point: a shell is created in it.
  assert.match(
    boot,
    /container\.appendChild\(shell\)/,
    "no shell is created inside the host container",
  );
  assert.match(
    boot,
    /fallback = document\.createElement\('div'\)/,
    "the default path no longer creates #app",
  );
  // The card must not replace a host container's children.
  assert.match(
    boot,
    /const cardTarget = mountState\.shellOwned === true \? appRoot : null;/,
    "the failure card can write where the host owns the element",
  );
  // The message sink is innerHTML: the host's own text must be escaped.
  assert.match(boot, /replace\(\/&\/g, '&amp;'\)/, "the card does not escape its message");
  // The two refusals and the kind preservation are behaviour-tested by the
  // browser lane (`mount-conflict-shell` / `mount-conflict-page` /
  // `mount-missing`); these assert the shapes still exist for it to hit.
  assert.match(boot, /kind: mount\.kind|kind: topErr\.kind|reported: true/, "no refusal kind");
});

test("NEGATIVE CONTROL — globalThis holds no mutable handle tables", async () => {
  // The tables must be accessors whose storage is the instance, not data
  // properties holding Maps. A regression to `globalThis.__elementHandles =
  // new Map()` (the pre-W4 shape) fails here.
  for (const name of [
    "__elementHandles",
    "__nodeHandles",
    "__eventHandles",
    "__listenerHandles",
    "__tairitsuScrollListeners",
    "__dispatchingEvents",
  ]) {
    const descriptor = Object.getOwnPropertyDescriptor(globalThis, name);
    assert.ok(descriptor, `${name} is not defined`);
    assert.equal(typeof descriptor.get, "function", `${name} is not a delegating accessor`);
    assert.equal(typeof descriptor.set, "function", `${name} cannot be assigned`);
    assert.equal("value" in descriptor, false, `${name} is still a data property`);
  }
  // Writing through the compat name lands in the instance.
  const instance = createInstance();
  const previous = setCurrentInstance(instance);
  try {
    globalThis.__elementHandles = new Map([["k", "v"]]);
    assert.equal(instance.tables.elementHandles.get("k"), "v");
  } finally {
    setCurrentInstance(previous);
    disposeInstance(instance);
  }
});

test("the glue sources no longer initialise handle tables on globalThis", async () => {
  // Source-level half of the same pin: a fresh `globalThis.__xHandles =
  // new Map()` initialiser is exactly the pre-W4 shape.
  const sources = [
    "../src/runtime/handles.ts",
    "../src/runtime/eventTarget.ts",
    "../src/runtime/helpers.ts",
    "../src/runtime/elementCssInlineStyle.ts",
    "../src/runtime/platformHelpers.ts",
    "../src/runtime/parentNode.ts",
    "../src/runtime/pointerEvent.ts",
    "../src/runtime/node.ts",
    "../src/runtime/resizeObserverEntry.ts",
  ];
  for (const relative of sources) {
    const source = await readFile(resolve(here, relative), "utf8");
    // Both pre-W4 shapes: `globalThis.__x = new Map()` and the lazy
    // `globalThis.__x = globalThis.__x || new Map()`.
    const eager =
      source.match(
        /globalThis\.__\w*Handles\s*=\s*(?:globalThis\.__\w*\s*\|\||new Map\()/g,
      ) ?? [];
    assert.deepEqual(eager, [], `${relative} still creates a global handle table`);
  }
});
