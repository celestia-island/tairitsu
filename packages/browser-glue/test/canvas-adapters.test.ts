/**
 * The canvas host path: the three interfaces a canvas-drawing component cannot
 * boot without, and the one context table they share.
 *
 * Why this file exists: `tairitsu-web` reaches the whole canvas effect through
 * `html-canvas-element.get-context` and then drives the handle it got back with
 * `canvas-fill-stroke-styles.set-fill-style` and `canvas-rect.fill-rect` /
 * `clear-rect` (`wit_platform.rs`, `CanvasOps`). A component that draws imports
 * all three unconditionally, so a missing registration is not a degraded feature:
 * jco resolves every declared op at instantiate and the page never boots. This
 * is the same failure `html-input-element` had and
 * `registry-completeness.test.ts` documents.
 * MUT: canvas-registry-unregistered
 *
 * The pin has two halves, because either alone is satisfiable by a wrong tree:
 *
 *   1. coverage — every op the composed WIT declares on the three interfaces is
 *      either implemented here or listed as a known gap with its reason, in both
 *      directions, and every stub answers `not-implemented` instead of a value
 *      that would look usable to the guest;
 *   2. behaviour — the adapters RUN. `get-context` mints a handle, the other two
 *      interfaces take that handle as their `self` and reach the same host
 *      object, and the shared identity rule answers one handle for one context.
 *
 * Run with: npm run test
 *       or: node --experimental-strip-types --test test/canvas-adapters.test.ts
 */

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { register } from "node:module";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

// The runtime sources use bundler-style extensionless imports; teach the ESM
// resolver the same trick `registry-completeness.test.ts` does.
register("./ts-resolve-hook.ts", import.meta.url);

const HERE = dirname(fileURLToPath(import.meta.url));
const PKG = join(HERE, "..");
const REPO = join(PKG, "..", "..");
// The composed world a component is built against (single source; the
// `packages/web` copy is the generated mirror).
const WIT_DIR = join(REPO, "packages", "browser-worlds", "wit", "composed");
const WIT_FILE = "_domain-html.wit";

// The runtime bootstrap, exactly what the page runs: `runtime/index.ts` imports
// both of these for their side effects. `handles.ts` defines
// `globalThis.__elementHandles` and the other tables as accessors;
// `helpers.ts` installs `__storeElement` / `__lookupElement` and the node
// identity table the canvas context store reuses. Both must be imported BEFORE
// any table is touched, and in this order.
await import(join(PKG, "src", "runtime", "handles.ts"));
await import(join(PKG, "src", "runtime", "helpers.ts"));
const { INTERFACES } = await import(join(PKG, "src", "runtime", "registry.ts"));

// ---------------------------------------------------------------------------
// The three interfaces, and the gap this slice knowingly leaves.
// ---------------------------------------------------------------------------
const CANVAS = {
  "html-canvas-element": {
    // OffscreenCanvas is a handle type this runtime has no table for. The stub
    // throws rather than handing the guest a number that resolves to nothing.
    unwired: ["transfer-control-to-offscreen"],
  },
  "canvas-rect": { unwired: [] },
  "canvas-fill-stroke-styles": {
    // The generative half. Each needs an opaque CanvasGradient / CanvasPattern
    // handle table on both sides of the boundary, which this slice leaves out.
    unwired: [
      "create-linear-gradient",
      "create-radial-gradient",
      "create-conic-gradient",
      "create-pattern",
    ],
  },
};

/** Function names declared by an interface in the composed WIT. */
function declaredFunctions(interfaceName) {
  const text = readFileSync(join(WIT_DIR, WIT_FILE), "utf8");
  const start = text.indexOf(`interface ${interfaceName} {`);
  assert.notEqual(start, -1, `${interfaceName} not found in ${WIT_FILE}`);
  const body = text.slice(start, text.indexOf("\n}", start));
  return [...body.matchAll(/^\s+([a-z][a-z0-9-]*): func\(/gm)].map((match) => match[1]);
}

/** The registered glue object for one interface. */
function exportsOf(iface) {
  const exported = INTERFACES[`@tairitsu-glue/${iface}`];
  assert.ok(
    exported,
    `the registry must wire "@tairitsu-glue/${iface}" — a canvas-drawing component cannot instantiate without it`,
  );
  return exported;
}

/**
 * A fake `HTMLCanvasElement` and its 2D context.
 *
 * The context records the calls it receives so a test can assert the adapter
 * really drove it, and `getContext` answers the SAME object for a repeated id,
 * which is the DOM contract the handle identity relies on.
 */
const { CANVAS_CONTEXT_HANDLE_BIT } = await import(join(PKG, "src", "runtime", "instance.ts"));

function fakeCanvas() {
  const calls = [];
  const context = {
    fillStyle: "",
    strokeStyle: "",
    width: 0,
    height: 0,
    clearRect(...args) {
      calls.push(["clearRect", ...args]);
    },
    fillRect(...args) {
      calls.push(["fillRect", ...args]);
    },
    strokeRect(...args) {
      calls.push(["strokeRect", ...args]);
    },
    createLinearGradient() {
      throw new Error("the test must never reach the gradient");
    },
    createRadialGradient() {
      throw new Error("the test must never reach the gradient");
    },
    createConicGradient() {
      throw new Error("the test must never reach the gradient");
    },
    createPattern() {
      throw new Error("the test must never reach the pattern");
    },
  };
  const element = {
    nodeType: 1,
    width: 300,
    height: 150,
    getContext(id) {
      return id === "2d" ? context : null;
    },
    toDataURL(type, quality) {
      return `data:${type ?? "image/png"};quality=${quality ?? "default"}`;
    },
    toBlob() {
      throw new Error("the test must never reach to-blob");
    },
    transferControlToOffscreen() {
      throw new Error("the test must never reach transfer-control-to-offscreen");
    },
  };
  return { element, context, calls };
}

// ---------------------------------------------------------------------------
// 1. Coverage: declared === implemented ∪ known gap, in both directions.
// ---------------------------------------------------------------------------
for (const [iface, spec] of Object.entries(CANVAS)) {
  test(`${iface}: the adapter covers the whole WIT interface except the pinned gap`, () => {
    const declared = declaredFunctions(iface);
    assert.ok(declared.length > 0, `${iface} declares no functions?`);
    const wired = Object.keys(exportsOf(iface)).map((name) =>
      name.replace(/[A-Z]/g, (char) => `-${char.toLowerCase()}`),
    );
    const covered = new Set([...wired, ...spec.unwired]);

    const missing = declared.filter((fn) => !covered.has(fn));
    assert.deepEqual(
      missing,
      [],
      `${iface}: declared in WIT but neither implemented nor listed as a known gap: ` +
        `${missing.join(", ")} — implement it in src/runtime or list it above with the reason`,
    );

    const extra = [...covered].filter((fn) => !declared.includes(fn));
    assert.deepEqual(
      extra,
      [],
      `${iface}: implemented/listed but not declared by the WIT interface: ${extra.join(", ")}`,
    );
  });
}

for (const iface of Object.keys(CANVAS)) {
  test(`${iface}: the registry key is the bare WIT kebab name`, () => {
    // The page derives the component-side specifier by stripping the
    // "@tairitsu-glue/" prefix, so the key has to be the bare WIT name.
    assert.ok(
      Object.keys(INTERFACES).includes(`@tairitsu-glue/${iface}`),
      `registry must key ${iface} as "@tairitsu-glue/${iface}"`,
    );
  });
}

// ---------------------------------------------------------------------------
// 2. Behaviour: the three adapters run, and they share ONE context table.
// ---------------------------------------------------------------------------
test("a canvas boots: get-context mints a handle the other two interfaces accept", () => {
  // The measured failure this change removes is instantiation, so the first
  // assertion is that all three interfaces exist as objects and the second is
  // that a call through each one reaches the host context. A registration that
  // was present but empty would pass the first and fail the second.
  // MUT: canvas-registry-unregistered
  const canvasGlue = exportsOf("html-canvas-element");
  const rectGlue = exportsOf("canvas-rect");
  const stylesGlue = exportsOf("canvas-fill-stroke-styles");

  const { element, context, calls } = fakeCanvas();
  const canvasHandle = globalThis.__storeElement(element);

  // -- html-canvas-element --
  const contextHandle = canvasGlue.getContext(canvasHandle, "2d", undefined);
  assert.equal(typeof contextHandle, "bigint", "get-context must answer a handle");
  assert.equal(
    globalThis.__canvasContextHandles.get(contextHandle),
    context,
    "the handle must resolve to the context the canvas returned",
  );

  // -- canvas-fill-stroke-styles (same handle as its self) --
  stylesGlue.setFillStyle(contextHandle, "#102030");
  assert.equal(context.fillStyle, "#102030", "set-fill-style drives the canvas context");
  assert.equal(stylesGlue.getFillStyle(contextHandle), "#102030");
  stylesGlue.setStrokeStyle(contextHandle, "#a0b0c0");
  assert.equal(context.strokeStyle, "#a0b0c0");
  assert.equal(stylesGlue.getStrokeStyle(contextHandle), "#a0b0c0");

  // -- canvas-rect (same handle again) --
  rectGlue.fillRect(contextHandle, 1.5, 2.5, 30.0, 40.0);
  rectGlue.clearRect(contextHandle, 0.0, 0.0, 10.0, 10.0);
  rectGlue.strokeRect(contextHandle, 3.0, 4.0, 5.0, 6.0);
  assert.deepEqual(calls, [
    ["fillRect", 1.5, 2.5, 30, 40],
    ["clearRect", 0, 0, 10, 10],
    ["strokeRect", 3, 4, 5, 6],
  ]);
});

test("the canvas element ops drive the element, not the context", () => {
  // get/set width, get/set height and to-data-url are members of
  // html-canvas-element and must reach the ELEMENT: the six ops had zero
  // behavioural coverage (breaking all of them at once left 216/216 green),
  // so the "13 real ops" claim was a name check for these. The fake models
  // width/height/toDataURL on purpose.
  // MUT:canvas-dimensions-drive-element
  const canvasGlue = exportsOf("html-canvas-element");
  const { element } = fakeCanvas();
  const canvasHandle = globalThis.__storeElement(element);

  assert.equal(canvasGlue.getWidth(canvasHandle), 300, "get-width reads the element");
  assert.equal(canvasGlue.getHeight(canvasHandle), 150, "get-height reads the element");
  canvasGlue.setWidth(canvasHandle, 640);
  canvasGlue.setHeight(canvasHandle, 480);
  assert.equal(element.width, 640, "set-width writes the element");
  assert.equal(element.height, 480, "set-height writes the element");
  assert.equal(canvasGlue.getWidth(canvasHandle), 640);
  assert.equal(canvasGlue.getHeight(canvasHandle), 480);
  assert.equal(
    canvasGlue.toDataUrl(canvasHandle, "image/webp", "0.9"),
    "data:image/webp;quality=0.9",
    "to-data-url forwards type and parsed quality to the element",
  );
  assert.equal(
    canvasGlue.toDataUrl(canvasHandle, undefined, undefined),
    "data:image/png;quality=default",
    "to-data-url with none answers the element default",
  );
});

test("a context first reached as a NODE still answers a handle its own table resolves", () => {
  // `__nodeIdentity` is shared with the node / text / element stores. When the
  // SAME object was stored as a node first, its known number sits in the
  // ELEMENT segment; re-using it would make get-context answer a number that
  // every canvas op then refuses by segment (a usable-looking dead handle —
  // the class this slice exists to end). The store must mint in its own
  // segment instead.
  // MUT:canvas-identity-segment-reuse
  const canvasGlue = exportsOf("html-canvas-element");
  const rectGlue = exportsOf("canvas-rect");
  const { element, context, calls } = fakeCanvas();
  const canvasHandle = globalThis.__storeElement(element);
  // The context object also lives in the node domain here on purpose.
  (context as unknown as { nodeType: number }).nodeType = 1;
  const asNode = globalThis.__storeNode(context as unknown as Node);
  assert.notEqual(
    globalThis.__nodeIdentity.get(context),
    undefined,
    "the context now carries a node-segment identity handle",
  );
  const contextHandle = canvasGlue.getContext(canvasHandle, "2d", undefined);
  assert.notEqual(contextHandle, asNode, "the context must NOT re-use the node-segment number");
  rectGlue.fillRect(contextHandle, 1, 2, 3, 4);
  assert.deepEqual(calls, [["fillRect", 1, 2, 3, 4]], "the answered handle must drive the canvas");
});


test("a draw context stored as a node or element keeps its own segment number", async () => {
  // The mirror of the identity-reuse case above: `__nodeIdentity` is shared,
  // so a context that reaches `__storeElement` / `__storeNode` (a future
  // adapter, or a guest passing the wrong kind) already has a CANVAS-segment
  // number. Answering it here would file the context under the element
  // table, where the 27 direct readers would paint it as an Element — the
  // shape the dedicated canvas table exists to end.
  // MUT:canvas-identity-store-both-ways
  const canvasGlue = exportsOf("html-canvas-element");
  const { element, context } = fakeCanvas();
  const canvasHandle = globalThis.__storeElement(element);
  const contextHandle = canvasGlue.getContext(canvasHandle, "2d", undefined);

  const asElement = globalThis.__storeElement(context as unknown as Element);
  assert.notEqual(asElement, contextHandle, "storing the context as an element must not answer the canvas number");
  assert.equal(
    (asElement as bigint) & CANVAS_CONTEXT_HANDLE_BIT,
    0n,
    "the element answer must sit in the element segment",
  );
  assert.equal(
    globalThis.__elementHandles.get(contextHandle),
    undefined,
    "the canvas number must never be filed under the element table",
  );

  // The node store gets a FRESH context whose identity still points at its
  // canvas handle — after the element pass above, the identity table would
  // already name the element answer and the node guard would be unexercised.
  // MUT:canvas-identity-store-both-ways (node direction)
  const { element: element2, context: context2 } = fakeCanvas();
  const canvasHandle2 = globalThis.__storeElement(element2);
  const contextHandle2 = canvasGlue.getContext(canvasHandle2, "2d", undefined);
  const asNode = globalThis.__storeNode(context2 as unknown as Node);
  assert.notEqual(asNode, contextHandle2, "storing the context as a node must not answer the canvas number");
  assert.equal((asNode as bigint) & CANVAS_CONTEXT_HANDLE_BIT, 0n);
  assert.equal(
    globalThis.__nodeHandles.get(contextHandle2),
    undefined,
    "the canvas number must never be filed under the node table",
  );

  // Both copies agree, as everywhere else in this file. The twins carry no
  // canvas-segment check of their own: by the time a twin runs, the global
  // store has already re-pointed the identity table at an element-segment
  // number, so the twin can only ever see an element-segment hit.
  const { storeElement: moduleStoreElement, storeNode: moduleStoreNode } = await import(
    join(PKG, "src", "runtime", "helpers.ts")
  );
  assert.equal(moduleStoreElement(context as unknown as Element), asElement);
  assert.equal(moduleStoreNode(context2 as unknown as Node), asNode);

  // And the twins carry the guard in their OWN right: driven FIRST on a fresh
  // context (identity still pointing at the canvas handle), they must not
  // answer the canvas number or file the context under their table.
  // MUT:canvas-identity-store-both-ways (twin direction)
  const { element: element3, context: context3 } = fakeCanvas();
  const canvasHandle3 = globalThis.__storeElement(element3);
  const contextHandle3 = canvasGlue.getContext(canvasHandle3, "2d", undefined);
  const twinElement = moduleStoreElement(context3 as unknown as Element);
  assert.notEqual(twinElement, contextHandle3, "the twin element store must refuse the canvas number");
  assert.equal(globalThis.__elementHandles.get(contextHandle3), undefined, "no context under the element table from the twin");
  const { element: element4, context: context4 } = fakeCanvas();
  const canvasHandle4 = globalThis.__storeElement(element4);
  const contextHandle4 = canvasGlue.getContext(canvasHandle4, "2d", undefined);
  const twinNode = moduleStoreNode(context4 as unknown as Node);
  assert.notEqual(twinNode, contextHandle4, "the twin node store must refuse the canvas number");
  assert.equal(globalThis.__nodeHandles.get(contextHandle4), undefined, "no context under the node table from the twin");
  // And the context still resolves through its own table.
  assert.equal(globalThis.__canvasContextHandles.get(contextHandle), context);
});

test("get-context answers ONE handle for one context, so the guest can cache it", () => {
  // The guest holds the number in `wit_platform.rs`'s `CanvasContext` (a u64) and
  // calls back with it. A fresh number per call would leave it unable to tell two
  // gets apart and would grow the table on every render.
  const canvasGlue = exportsOf("html-canvas-element");
  const { element } = fakeCanvas();
  const canvasHandle = globalThis.__storeElement(element);

  const before = globalThis.__canvasContextHandles.size;
  const first = canvasGlue.getContext(canvasHandle, "2d", undefined);
  const afterFirst = globalThis.__canvasContextHandles.size;
  const second = canvasGlue.getContext(canvasHandle, "2d", undefined);
  assert.equal(second, first, "a repeated get-context must answer the same handle");
  assert.equal(
    afterFirst,
    before + 1,
    "the first get-context must mint exactly one table entry",
  );
  assert.equal(
    globalThis.__canvasContextHandles.size,
    afterFirst,
    "a repeated get-context must not grow the table",
  );
});

test("get-context refuses an options string instead of dropping it", () => {
  // The WIT models getContext's ContextAttributes as `option<string>`. A canvas
  // created with the wrong attributes is a wrong value, and the string has no
  // faithful mapping onto the DOM object — so a non-empty options argument is
  // refused rather than silently ignored. `none` is the default-attributes path
  // the guest uses today.
  const canvasGlue = exportsOf("html-canvas-element");
  const { element } = fakeCanvas();
  const canvasHandle = globalThis.__storeElement(element);

  assert.throws(
    () => canvasGlue.getContext(canvasHandle, "2d", "{\"alpha\":false}"),
    /not-implemented: .*get-context.*#237/,
    "an options string must refuse, not be dropped",
  );
  assert.equal(
    typeof canvasGlue.getContext(canvasHandle, "2d", ""),
    "bigint",
    "the empty string is the no-options path, like none",
  );
});

test("get-context folds the case of the context id and answers none for an unknown one", () => {
  const canvasGlue = exportsOf("html-canvas-element");
  const { element } = fakeCanvas();
  const canvasHandle = globalThis.__storeElement(element);

  assert.equal(typeof canvasGlue.getContext(canvasHandle, "2D", undefined), "bigint");
  assert.equal(
    canvasGlue.getContext(canvasHandle, "webgl", undefined),
    undefined,
    "a context type the canvas does not answer must be none, like the DOM",
  );
});

test("a context handle and an element handle never resolve into each other's table", () => {
  // Both counters used to start at the instance `seed`, so the FIRST
  // context handle was numerically the FIRST element handle:
  // `__lookupElement(contextHandle)` answered the root element and
  // `canvas-rect.fillRect(rootHandle, …)` drove the canvas. This mints the two in
  // the order that collided, and checks both lookups, so it does not depend on
  // which numbers the counters happen to be at.
  // MUT: canvas-handle-segment-shared
  const canvasGlue = exportsOf("html-canvas-element");
  const rectGlue = exportsOf("canvas-rect");
  const { element, context } = fakeCanvas();
  const canvasHandle = globalThis.__storeElement(element);
  const contextHandle = canvasGlue.getContext(canvasHandle, "2d", undefined);

  assert.notEqual(
    contextHandle,
    canvasHandle,
    "a context handle must not be the same number as the element handle that minted it",
  );
  assert.throws(
    () => globalThis.__lookupElement(contextHandle),
    /Element handle .* not found/,
    "a canvas context handle must not resolve as an element",
  );
  // The segment refusal has its OWN message: the table miss says "not found",
  // and a pin matching only that phrase could not tell the guard from the
  // miss (deleting the guard left 216/216 green).
  // MUT:canvas-segment-guard-lookup
  assert.throws(
    () => rectGlue.fillRect(canvasHandle, 0, 0, 1, 1),
    /is not a canvas context handle \(wrong segment\)/,
    "an element handle must be refused by its SEGMENT, not by a table miss",
  );
  // The guard is the ONLY thing that refuses here: give the element handle a
  // live entry in the context table, so only the segment bit can still say
  // no. Without the guard this call would drive the canvas.
  try {
    globalThis.__canvasContextHandles.set(canvasHandle, context);
    assert.throws(
      () => rectGlue.fillRect(canvasHandle, 0, 0, 1, 1),
      /is not a canvas context handle \(wrong segment\)/,
      "a live entry under an element-segment number must still be refused",
    );
  } finally {
    globalThis.__canvasContextHandles.delete(canvasHandle);
  }

  // The mirror direction: the element lookup refuses a context handle by its
  // segment too, and the same structural overlap proves that guard is live.
  // MUT:canvas-segment-guard-element
  try {
    globalThis.__elementHandles.set(contextHandle, element);
    assert.throws(
      () => globalThis.__lookupElement(contextHandle),
      /Element handle .* not found/,
      "a context-segment number must not resolve as an element even with a live entry",
    );
  } finally {
    globalThis.__elementHandles.delete(contextHandle);
  }

  // The context still resolves through its own table.
  rectGlue.fillRect(contextHandle, 2, 3, 4, 5);
  assert.equal(globalThis.__canvasContextHandles.get(contextHandle), context);
});

// ---------------------------------------------------------------------------
// 3. The pinned gap: every refusing member throws, and says what is missing.
// ---------------------------------------------------------------------------
const STUBS = [
  // [interface, exported key, arguments after `self`]
  ["html-canvas-element", "transferControlToOffscreen", []],
  ["html-canvas-element", "toBlob", [1n, "image/png", "0.9"]],
  ["canvas-fill-stroke-styles", "createLinearGradient", [0, 0, 1, 1]],
  ["canvas-fill-stroke-styles", "createRadialGradient", [0, 0, 1, 1, 1, 1]],
  ["canvas-fill-stroke-styles", "createConicGradient", [0, 0, 0]],
  ["canvas-fill-stroke-styles", "createPattern", [1n, "repeat"]],
];

for (const [iface, key, rest] of STUBS) {
  test(`${iface}.${key}: throws not-implemented instead of returning a value`, () => {
    // A silent `undefined` / `0n` here is the defect class this repo keeps
    // finding: the guest cannot tell a refused op from a real one, and the
    // failure surfaces far from the call. The message names issue #237 so the
    // gap is traceable from a stack trace.
    const glue = exportsOf(iface);
    assert.throws(
      () => glue[key](0xdeadbeefn, ...rest),
      /not-implemented: .*#237/,
      `${iface}.${key} must refuse loudly, and name the gap`,
    );
  });
}

// ---------------------------------------------------------------------------
// 4. The context table is per instance, like every other handle table (W4).
// ---------------------------------------------------------------------------
test("a disposed instance stops resolving its canvas contexts", async () => {
  // W4 made every handle table per instance so a destroyed component leaves no
  // live handle behind. The canvas context table is the newest one, and it must
  // inherit that: a handle from the disposed instance must fail as not-found
  // rather than resolve to a context the page no longer owns.
  const { createInstance, disposeInstance, withInstance } = await import(
    join(PKG, "src", "runtime", "instance.ts")
  );
  const instance = createInstance();
  const { element, context } = fakeCanvas();

  const handle = withInstance(instance, () => {
    const canvasHandle = globalThis.__storeElement(element);
    return exportsOf("html-canvas-element").getContext(canvasHandle, "2d", undefined);
  });
  assert.equal(
    withInstance(instance, () => globalThis.__canvasContextHandles.get(handle)),
    context,
    "the context must be live while its instance is",
  );

  assert.equal(disposeInstance(instance), true);
  assert.throws(
    () => withInstance(instance, () => exportsOf("canvas-rect").fillRect(handle, 0, 0, 1, 1)),
    /CanvasContext handle .* not found/,
    "a disposed instance must not keep its canvas contexts alive",
  );

  // The counter, not just the table: dispose resets every counter to the
  // instance seed, and the canvas counter must reset INTO ITS OWN SEGMENT. A
  // bare-seed reset would put the next context back in the element segment.
  // MUT:canvas-counter-segment-reset
  assert.equal(
    withInstance(instance, () => globalThis.__nextCanvasContext),
    instance.seed | CANVAS_CONTEXT_HANDLE_BIT,
    "dispose must reseat the canvas counter in its own segment",
  );
});
