/**
 * Handle SEGMENTS for the npm mirror glue (issue #251, following #249 / #250 in
 * `packages/browser-glue`).
 *
 * The defect this file pins: every mirror counter started at `1n`, so the FIRST
 * element handle, the FIRST node-list handle, the FIRST event handle … were
 * all the same number, and each mirror reader answered whatever sat in its
 * table under a number another table minted instead of refusing it. Four
 * directions, because three of them are individually satisfiable by a wrong
 * implementation:
 *
 *   1. distinct numbers — one mint per shared table, each landing in its own
 *      slice and no two firsts equal (`MUT:mirror-segment-first-handles-distinct`);
 *   2. foreign numbers refused, per reader and per other table, exact message
 *      (`MUT:mirror-segment-foreign-handle-refused`);
 *   3. every init / reset point of every counter writes ITS OWN segment
 *      (`MUT:mirror-segment-reset-into-own-segment` — a reset back to `1n`
 *      reopens the collision but is invisible to a suite that never re-inits);
 *   4. direction 2 again with the foreign number PLANTED in the target table,
 *      so the only thing that can refuse it is the segment guard
 *      (`MUT:mirror-segment-guard-outranks-table-content`).
 *
 * Plus the reconciliation pin (`MUT:mirror-segments-reconciled`): this package
 * IMPORTS the runtime's segment table instead of copying it, so the test pins
 * table IDENTITY (`HANDLE_SEGMENTS` is the runtime's object, not an equal one)
 * and every shared row's number; the mirror-only rows (`MIRROR_SEGMENTS`) are
 * pinned to their literal numbers so a local edit cannot pass unchecked.
 *
 * And the three pins that close the ways a correct-looking table can still be
 * wrong: `MUT:mirror-segments-avoid-bit31` (ids 16–31 are the runtime's own
 * allocation band — canvas 16, webgl 17 — so the mirror's rows must stay
 * below it), `MUT:mirror-segment-mint-sites-read-back`
 * (the three mint sites that are not a table's first mint), and
 * `MUT:mirror-remove-listener-arity` (`remove-event-listener` is a two-parameter
 * WIT op; jco binds positionally, so `tsc` cannot see this one).
 *
 * Run with: node --experimental-strip-types --test test/handle-segments.test.ts
 */

import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import test from "node:test";

// The runtime's table — imported separately from the mirror so the test can
// compare the two. In the import route they are ONE module instance.
const runtimeSeg = await import(
  "../../../browser-glue/src/runtime/handleSegments.ts"
);
const mirrorSeg = await import("../src/handle-segments.ts");

const {
  SEGMENTS,
  MIRROR_SEGMENTS,
  HANDLE_SEGMENTS,
  segmentBase,
  requireSegment,
  lookupIn,
  handleSegment,
} = mirrorSeg;

/**
 * The exact wrong-segment sentence, per segment (mirrors the label table in
 * `handle-segments.ts`). Hard-coded on purpose: the test must fail if a label
 * is reworded, and `MUT:mirror-segment-message-parity` pins it against the
 * runtime's own `requireSegment` for every shared row.
 */
const SEGMENT_MESSAGE = {
  element: "an element/node",
  nodeList: "a node-list",
  mutationRecord: "a mutation-record",
  resizeObserverEntry: "a resize-observer-entry",
  resizeObserverSize: "a resize-observer-size",
  domRect: "a dom-rect",
  cssStyleDeclaration: "a css-style-declaration",
  mediaQueryList: "a media-query-list",
  listener: "a listener",
  event: "an event",
  canvas: "a canvas-context",
  webgl: "a webgl-object",
  canvasCtx: "a canvas-context",
  mql: "a media-query-list",
  fileList: "a file-list",
  validityState: "a validity-state",
  webSocket: "a web-socket",
};

function wrongSegment(handle, segment) {
  return `handle ${handle} is not ${SEGMENT_MESSAGE[segment]} handle (wrong segment)`;
}

// ------
// Host surfaces the mirror glue expects from the rest of the bundle
// ------

let epoch = 0;

/** Unique module specifier so a re-import re-runs the module body (the reset
 *  point of a module-load-initialised counter). */
function freshSpecifier(path) {
  epoch += 1;
  return `${path}?reset=${epoch}`;
}

let nextHostElement = 1n;
globalThis.__elementHandles = new Map();
globalThis.__nodeHandles = new Map();

/** Store `el` under a fresh ELEMENT-slice number, the way the runtime does. */
function plantElement(el) {
  const handle = segmentBase(0n, "element") + nextHostElement;
  nextHostElement += 1n;
  globalThis.__elementHandles.set(handle, el);
  return handle;
}

globalThis.__storeElement = (el) => (el ? plantElement(el) : undefined);
globalThis.__lookupElement = (handle) => globalThis.__elementHandles.get(handle);
globalThis.__lookupNode = (handle) => globalThis.__nodeHandles.get(handle);
globalThis.__storeNode = (node) => (node ? plantElement(node) : undefined);
globalThis.__storeText = globalThis.__storeNode;

const { platformHelpers_exports, htmlCanvasElement_exports, canvasRect_exports, canvasFillStrokeStyles_exports } =
  await import("../src/glue-platform.ts");
const { element_exports, node_exports, parentNode_exports, nonElementParentNode_exports } = await import(
  "../src/glue-dom.ts"
);
const { observers_exports, mutationRecord_exports } = await import("../src/glue-observers.ts");
const {
  event_exports,
  mouseEvent_exports,
  pointerEvent_exports,
  eventTarget_exports,
} = await import("../src/glue-events.ts");
const {
  window_exports,
  mediaQueryList_exports,
  htmlInputElement_exports,
  htmlOptionElement_exports,
} = await import("../src/glue-html.ts");
const { nodeList_exports } = await import("../src/glue-node-list.ts");
const { cssStyleDeclaration_exports } = await import("../src/glue-css.ts");
const { resizeObserverEntry_exports, resizeObserverSize_exports } = await import(
  "../src/glue-resize-observer.ts"
);

const ALL_TABLES = {
  element: "__elementHandles",
  nodeList: "__nodeListHandles",
  event: "__eventHandles",
  listener: "__listenerHandles",
  mutationRecord: "__mutationRecordHandles",
  resizeObserverEntry: "__resizeObserverEntryHandles",
  resizeObserverSize: "__resizeObserverSizeHandles",
  domRect: "__domRectHandles",
  cssStyleDeclaration: "__cssStyleDeclarationHandles",
  mql: "__mqlHandles",
  canvasCtx: "__canvasCtxHandles",
  fileList: "__fileListHandles",
  validityState: "__validityStateHandles",
  webSocket: "__wsConns",
  document: "__documentHandles",
};

const ALL_COUNTERS = {
  element: "__nextHandle",
  nodeList: "__nextNodeList",
  event: "__nextEventHandle",
  listener: "__nextListenerHandle",
  mutationRecord: "__nextMutationRecord",
  resizeObserverEntry: "__nextResizeObserverEntry",
  resizeObserverSize: "__nextResizeObserverSizeHandle",
  domRect: "__nextDomRectHandle",
  cssStyleDeclaration: "__nextCssStyleDeclarationHandle",
  mql: "__nextMqlHandle",
  canvasCtx: "__nextCanvasCtxHandle",
  fileList: "__nextFileList",
  validityState: "__nextValidityState",
  webSocket: "__wsConnSeq",
};

/** Rebuild every shared table at an empty map and every counter at its base. */
function resetAll() {
  for (const name of Object.values(ALL_TABLES)) globalThis[name] = new Map();
  for (const [segment, name] of Object.entries(ALL_COUNTERS)) {
    if (segment === "webSocket") continue; // this one is a Number, checked below
    if (segment === "element") continue; // the element counter has no init of its own
    globalThis[name] = segmentBase(0n, segment);
  }
  globalThis.__wsConnSeq = Number(segmentBase(0n, "webSocket"));
  delete globalThis.__nextHandle;
  globalThis.__dispatchingEvents = new Set();
  nextHostElement = 1n;
}

// ---------------------------------------------------------------------------
// (d) reconciliation: the mirror's table IS the runtime's table
// ---------------------------------------------------------------------------

test("MUT:mirror-segments-reconciled — the mirror resolves the runtime's rows by identity, and its own rows are pinned", () => {
  // Same OBJECT, not an equal copy: the mirror imports the runtime's table.
  assert.strictEqual(
    HANDLE_SEGMENTS,
    runtimeSeg.HANDLE_SEGMENTS,
    "MUT:mirror-segments-reconciled — the mirror must import the runtime's HANDLE_SEGMENTS, not copy it",
  );

  // Every runtime row, name by name: same number, same base arithmetic.
  for (const [name, value] of Object.entries(runtimeSeg.HANDLE_SEGMENTS)) {
    assert.equal(
      SEGMENTS[name],
      value,
      `MUT:mirror-segments-reconciled — segment ${name} must be the runtime's number`,
    );
    assert.equal(
      segmentBase(0n, name),
      runtimeSeg.segmentBase(0n, name),
      `MUT:mirror-segments-reconciled — segmentBase must agree with the runtime's for ${name}`,
    );
  }

  // The mirror-only rows: the free band 10..15 (15 is the mirror's private row),
  // distinct from every runtime row and from each other. Pinned literally so a
  // local edit (or a swap of two) is red here.
  assert.deepEqual(
    { ...MIRROR_SEGMENTS },
    {
      canvasCtx: 10n,
      mql: 11n,
      fileList: 12n,
      validityState: 13n,
      webSocket: 14n,
      private: 15n,
    },
    "MUT:mirror-segments-reconciled — the mirror-only segments must keep their pinned numbers",
  );
  const runtimeValues = Object.values(runtimeSeg.HANDLE_SEGMENTS);
  for (const [name, value] of Object.entries(MIRROR_SEGMENTS)) {
    assert.equal(
      Object.hasOwn(runtimeSeg.HANDLE_SEGMENTS, name),
      false,
      `MUT:mirror-segments-reconciled — ${name} must not shadow a runtime segment name`,
    );
    assert.ok(
      value >= 10n && value < 16n,
      `MUT:mirror-segments-reconciled — mirror-only segment ${name} must be in the free band 10..15, not ${value}`,
    );
    assert.equal(
      runtimeValues.includes(value),
      false,
      `MUT:mirror-segments-reconciled — ${name} reuses a runtime segment value`,
    );
  }
  const all = Object.values(SEGMENTS);
  assert.equal(
    new Set(all.map(String)).size,
    all.length,
    "MUT:mirror-segments-reconciled — two tables share one segment value",
  );
  // …and the resolved table is exactly the union of the two sources.
  assert.deepEqual(
    Object.keys(SEGMENTS).sort(),
    [...Object.keys(runtimeSeg.HANDLE_SEGMENTS), ...Object.keys(MIRROR_SEGMENTS)].sort(),
    "MUT:mirror-segments-reconciled — SEGMENTS must be the union of the runtime table and MIRROR_SEGMENTS",
  );
});

test("MUT:mirror-segment-message-parity — every shared row refuses with the runtime's own sentence", () => {
  for (const name of Object.keys(runtimeSeg.HANDLE_SEGMENTS)) {
    // A number from ANOTHER slice, so the runtime refuses it for this name.
    const other = name === "nodeList" ? "event" : "nodeList";
    const foreign = runtimeSeg.segmentBase(0n, other) + 5n;
    let runtimeMessage = null;
    try {
      runtimeSeg.requireSegment(foreign, name);
    } catch (error) {
      runtimeMessage = error.message;
    }
    assert.ok(runtimeMessage, `the runtime refused the probe for ${name}`);
    assert.equal(
      runtimeMessage,
      wrongSegment(foreign, name),
      `MUT:mirror-segment-message-parity — the label table in handle-segments.ts drifted from the hard-coded one for ${name}`,
    );
    let mirrorMessage = null;
    try {
      requireSegment(foreign, name);
    } catch (error) {
      mirrorMessage = error.message;
    }
    assert.equal(
      mirrorMessage,
      runtimeMessage,
      `MUT:mirror-segment-message-parity — the mirror must answer one number with one sentence for ${name}`,
    );
  }
});

// ---------------------------------------------------------------------------
// (a) one minted number per shared table, all distinct, each in its own slice
// ---------------------------------------------------------------------------

// ------
// mint drivers: drive the REAL mint path of each counter
// ------

function mintPromiseId() {
  const original = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  Object.defineProperty(globalThis, "navigator", {
    configurable: true,
    value: { clipboard: { writeText: () => Promise.resolve() } },
  });
  try {
    return platformHelpers_exports.clipboardWriteTextPromise("probe");
  } finally {
    if (original) Object.defineProperty(globalThis, "navigator", original);
    else delete globalThis.navigator;
  }
}

function mintNodeList() {
  const nodeHandle = plantElement({ childNodes: { length: 0 } });
  globalThis.__nodeHandles.set(nodeHandle, { childNodes: { length: 0 } });
  return node_exports.getChildNodes(nodeHandle);
}

/** `parent-node.querySelector-all` — the SECOND `__nextNodeList` mint site.
 *  It had no driver, so a wrong segment argument here stayed green (M15). */
function mintNodeListViaQuerySelectorAll() {
  const hostHandle = plantElement({
    querySelectorAll: () => ({ length: 3 }),
  });
  return parentNode_exports.querySelectorAll(hostHandle, ".probe");
}

/** `resize-observer-entry.get-content-box-size` — the THIRD
 *  `__nextResizeObserverSizeHandle` reset site (M16). */
function mintResizeObserverSizeViaContentBox() {
  const entryHandle = entryHandleFor({
    borderBoxSize: [{}],
    contentBoxSize: [{ inlineSize: 7, blockSize: 9 }],
  });
  return resizeObserverEntry_exports.getContentBoxSize(entryHandle)[0];
}

/** `html-input-element.get-labels` — the `inputHandleIn` call site whose
 *  segment ARGUMENT is what M9 changed (the helper itself is shared). */
function mintNodeListViaGetLabels() {
  const inputHandle = plantElement({ labels: { length: 2 } });
  return htmlInputElement_exports.getLabels(inputHandle);
}

function mintEvent() {
  const source = segmentBase(0n, "event") + 77n;
  globalThis.__eventHandles.set(source, { getCoalescedEvents: () => [{}] });
  return pointerEvent_exports.getCoalescedEvents(source)[0];
}

function mintListener() {
  const elementHandle = plantElement({ addEventListener() {}, removeEventListener() {} });
  return eventTarget_exports.addEventListener(elementHandle, "click", false);
}

function mintMutationRecord() {
  const seen = [];
  globalThis.MutationObserver = class {
    constructor(cb) {
      this.cb = cb;
      seen.push(this);
    }
    observe() {}
    disconnect() {}
    takeRecords() {
      return [];
    }
  };
  globalThis.__wasmExports = {
    "tairitsu-browser:full/mutation-observer-callbacks@0.2.0": { onMutate() {} },
  };
  try {
    platformHelpers_exports.createMutationObserver(1n);
    seen.at(-1).cb([{ type: "attributes", target: {} }]);
  } finally {
    delete globalThis.__wasmExports;
    delete globalThis.MutationObserver;
  }
  return globalThis.__mutationRecordHandles.keys().next().value;
}

function mintResizeObserverEntry() {
  const seen = [];
  globalThis.ResizeObserver = class {
    constructor(cb) {
      this.cb = cb;
      seen.push(this);
    }
    observe() {}
    unobserve() {}
    disconnect() {}
  };
  globalThis.__wasmExports = {
    "tairitsu-browser:full/resize-observer-callbacks@0.2.0": { onResize() {} },
  };
  try {
    platformHelpers_exports.createResizeObserver(1n);
    seen.at(-1).cb([{ target: {}, contentRect: {} }], seen.at(-1));
  } finally {
    delete globalThis.__wasmExports;
    delete globalThis.ResizeObserver;
  }
  return globalThis.__resizeObserverEntryHandles.keys().next().value;
}

function entryHandleFor(entry) {
  if (!globalThis.__resizeObserverEntryHandles) {
    globalThis.__resizeObserverEntryHandles = new Map();
  }
  const handle = segmentBase(0n, "resizeObserverEntry") + 9n;
  globalThis.__resizeObserverEntryHandles.set(handle, entry);
  return handle;
}

function mintResizeObserverSize() {
  const entryHandle = entryHandleFor({ borderBoxSize: [{}], contentBoxSize: [{}] });
  return resizeObserverEntry_exports.getBorderBoxSize(entryHandle)[0];
}

function mintDomRect() {
  const entryHandle = entryHandleFor({ contentRect: {} });
  return resizeObserverEntry_exports.getContentRect(entryHandle);
}

function mintCssStyleDeclaration() {
  return globalThis.__storeCssStyleDeclaration({});
}

function mintMql() {
  const original = globalThis.window;
  globalThis.window = {
    matchMedia: () => ({ media: "(probe)", matches: false, addEventListener() {} }),
  };
  try {
    return window_exports.matchMedia("(probe)");
  } finally {
    if (original === undefined) delete globalThis.window;
    else globalThis.window = original;
  }
}

function mintCanvasCtx() {
  const canvasHandle = plantElement({ getContext: () => ({}) });
  return htmlCanvasElement_exports.getContext(canvasHandle, "2d");
}

function mintFileList() {
  const inputHandle = plantElement({ files: {} });
  return htmlInputElement_exports.getFiles(inputHandle);
}

function mintValidityState() {
  const inputHandle = plantElement({ validity: {} });
  return htmlInputElement_exports.getValidity(inputHandle);
}

function mintWebSocket() {
  const original = globalThis.WebSocket;
  globalThis.WebSocket = class {
    constructor() {}
    close() {}
  };
  try {
    return platformHelpers_exports.connectWebSocket("ws://example.invalid");
  } finally {
    if (original === undefined) delete globalThis.WebSocket;
    else globalThis.WebSocket = original;
  }
}

/** One row per shared counter: its segment, its counter global, the reset point
 *  (how to put the counter back to "not initialised"), and the real mint path. */
const MINT_ROWS = [
  {
    segment: "element",
    label: "promise id out of the element counter",
    reset: () => delete globalThis.__nextHandle,
    mint: mintPromiseId,
    first: () => segmentBase(0n, "element") + 1n,
    counterAfter: () => 2n,
  },
  {
    segment: "nodeList",
    reset: () => {
      delete globalThis.__nodeListHandles;
      delete globalThis.__nextNodeList;
    },
    mint: mintNodeList,
    first: () => segmentBase(0n, "nodeList"),
    counterAfter: () => segmentBase(0n, "nodeList") + 1n,
  },
  {
    segment: "event",
    reset: () => {
      delete globalThis.__eventHandles;
      delete globalThis.__nextEventHandle;
      return import(freshSpecifier("../src/glue-events.ts"));
    },
    mint: mintEvent,
    first: () => segmentBase(0n, "event"),
    counterAfter: () => segmentBase(0n, "event") + 1n,
  },
  {
    segment: "listener",
    reset: () => {
      delete globalThis.__listenerHandles;
      delete globalThis.__nextListenerHandle;
      return import(freshSpecifier("../src/glue-events.ts"));
    },
    mint: mintListener,
    first: () => segmentBase(0n, "listener"),
    counterAfter: () => segmentBase(0n, "listener") + 1n,
  },
  {
    segment: "mutationRecord",
    reset: () => {
      delete globalThis.__mutationRecordHandles;
      delete globalThis.__nextMutationRecord;
    },
    mint: mintMutationRecord,
    first: () => segmentBase(0n, "mutationRecord"),
    counterAfter: () => segmentBase(0n, "mutationRecord") + 1n,
  },
  {
    segment: "resizeObserverEntry",
    reset: () => {
      delete globalThis.__resizeObserverEntryHandles;
      delete globalThis.__nextResizeObserverEntry;
    },
    mint: mintResizeObserverEntry,
    first: () => segmentBase(0n, "resizeObserverEntry"),
    counterAfter: () => segmentBase(0n, "resizeObserverEntry") + 1n,
  },
  {
    segment: "resizeObserverSize",
    reset: () => {
      delete globalThis.__resizeObserverSizeHandles;
      delete globalThis.__nextResizeObserverSizeHandle;
      delete globalThis.__resizeObserverEntryHandles;
    },
    mint: mintResizeObserverSize,
    first: () => segmentBase(0n, "resizeObserverSize"),
    counterAfter: () => segmentBase(0n, "resizeObserverSize") + 1n,
  },
  {
    segment: "domRect",
    reset: () => {
      delete globalThis.__domRectHandles;
      delete globalThis.__nextDomRectHandle;
      delete globalThis.__resizeObserverEntryHandles;
    },
    mint: mintDomRect,
    first: () => segmentBase(0n, "domRect"),
    counterAfter: () => segmentBase(0n, "domRect") + 1n,
  },
  {
    segment: "cssStyleDeclaration",
    reset: () => {
      delete globalThis.__cssStyleDeclarationHandles;
      delete globalThis.__nextCssStyleDeclarationHandle;
      return import(freshSpecifier("../src/glue-css.ts"));
    },
    mint: mintCssStyleDeclaration,
    first: () => segmentBase(0n, "cssStyleDeclaration"),
    counterAfter: () => segmentBase(0n, "cssStyleDeclaration") + 1n,
  },
  {
    segment: "mql",
    reset: () => {
      delete globalThis.__mqlHandles;
      delete globalThis.__nextMqlHandle;
    },
    mint: mintMql,
    first: () => segmentBase(0n, "mql"),
    counterAfter: () => segmentBase(0n, "mql") + 1n,
  },
  {
    segment: "canvasCtx",
    reset: () => {
      delete globalThis.__canvasCtxHandles;
      delete globalThis.__nextCanvasCtxHandle;
    },
    mint: mintCanvasCtx,
    first: () => segmentBase(0n, "canvasCtx"),
    counterAfter: () => segmentBase(0n, "canvasCtx") + 1n,
  },
  {
    segment: "fileList",
    reset: () => {
      delete globalThis.__fileListHandles;
      delete globalThis.__nextFileList;
    },
    mint: mintFileList,
    first: () => segmentBase(0n, "fileList"),
    counterAfter: () => segmentBase(0n, "fileList") + 1n,
  },
  {
    segment: "validityState",
    reset: () => {
      delete globalThis.__validityStateHandles;
      delete globalThis.__nextValidityState;
    },
    mint: mintValidityState,
    first: () => segmentBase(0n, "validityState"),
    counterAfter: () => segmentBase(0n, "validityState") + 1n,
  },
  {
    segment: "webSocket",
    reset: () => {
      delete globalThis.__wsConns;
      delete globalThis.__wsConnSeq;
    },
    mint: mintWebSocket,
    first: () => segmentBase(0n, "webSocket") + 1n, // seq is pre-incremented
    counterAfter: () => Number(segmentBase(0n, "webSocket")) + 1,
  },
];

/** MINT_ROWS_EXTRA: the init / reset sites that are NOT the one-per-table first mint — a second
 *  `__nextNodeList` literal, the third `__nextResizeObserverSizeHandle` literal,
 *  and the `inputHandleIn` call site whose segment is an ARGUMENT. Each is
 *  driven here and read back through the table's own reader, so a wrong
 *  segment in the literal or argument cannot stay green (M9 / M15 / M16). */
const MINT_ROWS_EXTRA = [
  {
    segment: "nodeList",
    label: "parent-node.querySelector-all",
    reset: () => {
      delete globalThis.__nodeListHandles;
      delete globalThis.__nextNodeList;
    },
    mint: mintNodeListViaQuerySelectorAll,
    read: (h) => nodeList_exports.getLength(h),
    expectReading: 3,
    first: () => segmentBase(0n, "nodeList"),
    counterAfter: () => segmentBase(0n, "nodeList") + 1n,
  },
  {
    segment: "resizeObserverSize",
    label: "resize-observer-entry.get-content-box-size",
    reset: () => {
      delete globalThis.__resizeObserverSizeHandles;
      delete globalThis.__nextResizeObserverSizeHandle;
      delete globalThis.__resizeObserverEntryHandles;
    },
    mint: mintResizeObserverSizeViaContentBox,
    read: (h) => resizeObserverSize_exports.getInlineSize(h),
    expectReading: 7,
    first: () => segmentBase(0n, "resizeObserverSize"),
    counterAfter: () => segmentBase(0n, "resizeObserverSize") + 1n,
  },
  {
    segment: "nodeList",
    label: "html-input-element.get-labels (inputHandleIn segment argument)",
    reset: () => {
      delete globalThis.__nodeListHandles;
      delete globalThis.__nextNodeList;
    },
    mint: mintNodeListViaGetLabels,
    read: (h) => nodeList_exports.getLength(h),
    expectReading: 2,
    first: () => segmentBase(0n, "nodeList"),
    counterAfter: () => segmentBase(0n, "nodeList") + 1n,
  },
];

test("MUT:mirror-segment-mint-sites-read-back — each extra mint site lands in its own slice and its table's reader accepts it", async () => {
  resetAll();
  for (const site of MINT_ROWS_EXTRA) {
    await site.reset();
    const handle = site.mint();
    assert.equal(
      handleSegment(handle),
      SEGMENTS[site.segment],
      `MUT:mirror-segment-mint-sites-read-back — ${site.label} minted outside the ${site.segment} slice`,
    );
    assert.equal(
      site.read(handle),
      site.expectReading,
      `MUT:mirror-segment-mint-sites-read-back — ${site.segment}'s own reader did not accept the handle ${site.label} minted`,
    );
  }
});

test("MUT:mirror-segments-avoid-bit31 — every mirror row sits in the bit-31-clean allocation band (10–14 shared, 15 private)", () => {
  const CANVAS_CONTEXT_HANDLE_BIT = 1n << 31n;
  // The runtime reads the SLICE now (helpers.ts / canvasShared.ts compare
  // `handleSegment(handle) === HANDLE_SEGMENTS.canvas`), so a bit-31 mirror row
  // would be refused with the ordinary wrong-segment sentence — but it would
  // still sit in the band the runtime allocates from (canvas 16, webgl 17, …),
  // so the mirror stays below bit 31 and this pin keeps it there.
  assert.equal(
    segmentBase(0n, "canvas"),
    CANVAS_CONTEXT_HANDLE_BIT,
    "MUT:mirror-segments-avoid-bit31 — the canvas slice IS bit 31; the check below is the real one",
  );
  for (const name of Object.keys(MIRROR_SEGMENTS)) {
    const base = segmentBase(0n, name);
    assert.equal(
      base & CANVAS_CONTEXT_HANDLE_BIT,
      0n,
      `MUT:mirror-segments-avoid-bit31 — segment ${name} (base ${base}) sets handle bit 31; it would sit in the runtime's allocation band (canvas 16, webgl 17, …)`,
    );
  }
});

test("MUT:mirror-segment-first-handles-distinct — one mint per shared table, each its own number", async () => {
  resetAll();
  const minted = [];
  for (const row of MINT_ROWS) {
    await row.reset();
    const handle = row.mint();
    assert.equal(
      typeof handle,
      "bigint",
      `MUT:mirror-segment-first-handles-distinct — ${row.segment} did not mint a handle`,
    );
    assert.equal(
      handle,
      row.first(),
      `MUT:mirror-segment-first-handles-distinct — first ${row.segment} handle must be its segment's base`,
    );
    assert.equal(
      handleSegment(handle),
      SEGMENTS[row.segment],
      `MUT:mirror-segment-first-handles-distinct — ${row.segment} minted outside its own segment`,
    );
    minted.push({ segment: row.segment, handle });
  }
  const numbers = minted.map(({ handle }) => String(handle));
  assert.equal(
    new Set(numbers).size,
    numbers.length,
    "MUT:mirror-segment-first-handles-distinct — two tables minted the same first handle: " +
      JSON.stringify(minted.map(({ segment, handle }) => [segment, String(handle)])),
  );
});

test("MUT:mirror-segment-reset-into-own-segment — every init / reset point (all 15 literals + all 3 inputHandleIn call sites) writes its own segment", async () => {
  resetAll();
  for (const row of [...MINT_ROWS, ...MINT_ROWS_EXTRA]) {
    await row.reset();
    const handle = row.mint();
    const counterName = ALL_COUNTERS[row.segment];
    assert.equal(
      globalThis[counterName],
      row.counterAfter(),
      `MUT:mirror-segment-reset-into-own-segment — ${counterName} did not reset into ${row.segment}`,
    );
    assert.equal(
      handleSegment(handle),
      SEGMENTS[row.segment],
      `MUT:mirror-segment-reset-into-own-segment — ${row.segment} reset minted outside its slice`,
    );
  }
});

// ---------------------------------------------------------------------------
// (b) + (c) foreign numbers refused, planted direction too
// ---------------------------------------------------------------------------

resetAll();
const EL = plantElement({
  addEventListener() {},
  removeEventListener() {},
  observe() {},
  unobserve() {},
  disconnect() {},
});

/**
 * Every mirror reader that resolves a guest handle from a shared table.
 * `table` is the table the reader reads (for the planted direction), `segment`
 * is the slice it must require, and `call` is a real entry point fed \`foreign\`.
 *
 * `document` readers read `__documentHandles` with the ELEMENT slice (the table
 * has no counter of its own — the literal `0` caller is element-slice, exactly
 * as in the runtime's `nonElementParentNode.ts`).
 */
const READERS = [
  // ---- glue-platform: the 25 __elementHandles reads
  { segment: "element", table: "__elementHandles", label: "platformHelpers.getBoundingClientRect", call: (h) => platformHelpers_exports.getBoundingClientRect(h) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.observeResize(observer)", call: (h) => platformHelpers_exports.observeResize(h, EL) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.observeResize(element)", call: (h) => platformHelpers_exports.observeResize(EL, h) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.unobserveResize(observer)", call: (h) => platformHelpers_exports.unobserveResize(h, EL) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.unobserveResize(element)", call: (h) => platformHelpers_exports.unobserveResize(EL, h) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.disconnectResize", call: (h) => platformHelpers_exports.disconnectResize(h) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.observeMutations(observer)", call: (h) => platformHelpers_exports.observeMutations(h, EL, {}) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.observeMutations(target)", call: (h) => platformHelpers_exports.observeMutations(EL, h, {}) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.disconnectMutation", call: (h) => platformHelpers_exports.disconnectMutation(h) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.setContentEditable", call: (h) => platformHelpers_exports.setContentEditable(h, true) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.getBoundingRectByClass", call: (h) => platformHelpers_exports.getBoundingRectByClass("x", h) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.getContenteditableState", call: (h) => platformHelpers_exports.getContenteditableState(h) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.getSelectionStart", call: (h) => platformHelpers_exports.getSelectionStart(h) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.getSelectionEnd", call: (h) => platformHelpers_exports.getSelectionEnd(h) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.analyserGetFrequencyData", call: (h) => platformHelpers_exports.analyserGetFrequencyData(h) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.analyserGetTimeDomainData", call: (h) => platformHelpers_exports.analyserGetTimeDomainData(h) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.fileReaderSyncReadAsText", call: (h) => platformHelpers_exports.fileReaderSyncReadAsText(h, null) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.fileReaderSyncReadAsArrayBuffer", call: (h) => platformHelpers_exports.fileReaderSyncReadAsArrayBuffer(h) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.fileReaderReadAsText", call: (h) => platformHelpers_exports.fileReaderReadAsText(h, null, 0n) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.fileReaderReadAsArrayBuffer", call: (h) => platformHelpers_exports.fileReaderReadAsArrayBuffer(h, 0n) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.idbPut", call: (h) => platformHelpers_exports.idbPut(h, "s", "v", null, 0n) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.idbGet", call: (h) => platformHelpers_exports.idbGet(h, "s", "k", 0n) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.idbDelete", call: (h) => platformHelpers_exports.idbDelete(h, "s", "k", 0n) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.idbGetAll", call: (h) => platformHelpers_exports.idbGetAll(h, "s", 0n) },
  { segment: "element", table: "__elementHandles", label: "platformHelpers.idbClear", call: (h) => platformHelpers_exports.idbClear(h, "s", 0n) },
  // ---- glue-platform: the 3 __canvasCtxHandles reads
  { segment: "canvasCtx", table: "__canvasCtxHandles", label: "canvasRect.clearRect", call: (h) => canvasRect_exports.clearRect(h, 0, 0, 0, 0) },
  { segment: "canvasCtx", table: "__canvasCtxHandles", label: "canvasRect.fillRect", call: (h) => canvasRect_exports.fillRect(h, 0, 0, 0, 0) },
  { segment: "canvasCtx", table: "__canvasCtxHandles", label: "canvasFillStrokeStyles.setFillStyle", call: (h) => canvasFillStrokeStyles_exports.setFillStyle(h, "#000") },
  // ---- glue-dom: element (1) + document (1, element slice)
  { segment: "element", table: "__elementHandles", label: "element.getBoundingClientRect", call: (h) => element_exports.getBoundingClientRect(h) },
  { segment: "element", table: "__documentHandles", label: "nonElementParentNode.getElementById", call: (h) => nonElementParentNode_exports.getElementById(h, "app") },
  // ---- glue-observers: element (1) + mutationRecord (6)
  { segment: "element", table: "__elementHandles", label: "observers.getBoundingClientRect", call: (h) => observers_exports.getBoundingClientRect(h) },
  { segment: "mutationRecord", table: "__mutationRecordHandles", label: "mutationRecord.getType", call: (h) => mutationRecord_exports.getType(h) },
  { segment: "mutationRecord", table: "__mutationRecordHandles", label: "mutationRecord.getTarget", call: (h) => mutationRecord_exports.getTarget(h) },
  { segment: "mutationRecord", table: "__mutationRecordHandles", label: "mutationRecord.getPreviousSibling", call: (h) => mutationRecord_exports.getPreviousSibling(h) },
  { segment: "mutationRecord", table: "__mutationRecordHandles", label: "mutationRecord.getNextSibling", call: (h) => mutationRecord_exports.getNextSibling(h) },
  { segment: "mutationRecord", table: "__mutationRecordHandles", label: "mutationRecord.getAttributeName", call: (h) => mutationRecord_exports.getAttributeName(h) },
  { segment: "mutationRecord", table: "__mutationRecordHandles", label: "mutationRecord.getAttributeNamespace", call: (h) => mutationRecord_exports.getAttributeNamespace(h) },
  { segment: "mutationRecord", table: "__mutationRecordHandles", label: "mutationRecord.getOldValue", call: (h) => mutationRecord_exports.getOldValue(h) },
  // ---- glue-events: the 15 event_exports reads
  { segment: "event", table: "__eventHandles", label: "event.getCurrentTarget", call: (h) => event_exports.getCurrentTarget(h) },
  { segment: "event", table: "__eventHandles", label: "event.getTarget", call: (h) => event_exports.getTarget(h) },
  { segment: "event", table: "__eventHandles", label: "event.getEventType", call: (h) => event_exports.getEventType(h) },
  { segment: "event", table: "__eventHandles", label: "event.getSrcElement", call: (h) => event_exports.getSrcElement(h) },
  { segment: "event", table: "__eventHandles", label: "event.getEventPhase", call: (h) => event_exports.getEventPhase(h) },
  { segment: "event", table: "__eventHandles", label: "event.eventStopPropagation", call: (h) => event_exports.eventStopPropagation(h) },
  { segment: "event", table: "__eventHandles", label: "event.stopImmediatePropagation", call: (h) => event_exports.stopImmediatePropagation(h) },
  { segment: "event", table: "__eventHandles", label: "event.getBubbles", call: (h) => event_exports.getBubbles(h) },
  { segment: "event", table: "__eventHandles", label: "event.getCancelable", call: (h) => event_exports.getCancelable(h) },
  { segment: "event", table: "__eventHandles", label: "event.getDefaultPrevented", call: (h) => event_exports.getDefaultPrevented(h) },
  { segment: "event", table: "__eventHandles", label: "event.getTimeStamp", call: (h) => event_exports.getTimeStamp(h) },
  { segment: "event", table: "__eventHandles", label: "event.getIsTrusted", call: (h) => event_exports.getIsTrusted(h) },
  { segment: "event", table: "__eventHandles", label: "event.getCancelBubble", call: (h) => event_exports.getCancelBubble(h) },
  { segment: "event", table: "__eventHandles", label: "event.setCancelBubble", call: (h) => event_exports.setCancelBubble(h, true) },
  { segment: "event", table: "__eventHandles", label: "event.composedPath", call: (h) => event_exports.composedPath(h) },
  // ---- glue-events: the eventOf chokepoint + the two direct event reads
  { segment: "event", table: "__eventHandles", label: "mouseEvent.getScreenX", call: (h) => mouseEvent_exports.getScreenX(h) },
  { segment: "event", table: "__eventHandles", label: "pointerEvent.getPointerId", call: (h) => pointerEvent_exports.getPointerId(h) },
  { segment: "event", table: "__eventHandles", label: "eventTarget.preventDefault", call: (h) => eventTarget_exports.preventDefault(h) },
  { segment: "event", table: "__eventHandles", label: "eventTarget.stopPropagation", call: (h) => eventTarget_exports.stopPropagation(h) },
  // ---- glue-events: listener handle
  { segment: "listener", table: "__listenerHandles", label: "eventTarget.removeEventListener", call: (h) => eventTarget_exports.removeEventListener(EL, h) },
  // ---- glue-html: the 3 __mqlHandles reads + the element chokepoint
  { segment: "mql", table: "__mqlHandles", label: "mediaQueryList.getMedia", call: (h) => mediaQueryList_exports.getMedia(h) },
  { segment: "mql", table: "__mqlHandles", label: "mediaQueryList.getMatches", call: (h) => mediaQueryList_exports.getMatches(h) },
  { segment: "mql", table: "__mqlHandles", label: "mediaQueryList.addListener", call: (h) => mediaQueryList_exports.addListener(h, 1n) },
  { segment: "element", table: "__elementHandles", label: "htmlInputElement.getValue (inputElementOf)", call: (h) => htmlInputElement_exports.getValue(h) },
  { segment: "element", table: "__elementHandles", label: "htmlInputElement.getFiles (inputElementOf)", call: (h) => htmlInputElement_exports.getFiles(h) },
  { segment: "element", table: "__elementHandles", label: "htmlOptionElement.getValue (inputElementOf)", call: (h) => htmlOptionElement_exports.getValue(h) },
  // ---- glue-node-list: the 2 __nodeListHandles reads
  { segment: "nodeList", table: "__nodeListHandles", label: "nodeList.getLength", call: (h) => nodeList_exports.getLength(h) },
  { segment: "nodeList", table: "__nodeListHandles", label: "nodeList.item", call: (h) => nodeList_exports.item(h, 0) },
  // ---- glue-css: the __cssStyleDeclarationHandles read
  { segment: "cssStyleDeclaration", table: "__cssStyleDeclarationHandles", label: "cssStyleDeclaration.getPropertyValue", call: (h) => cssStyleDeclaration_exports.getPropertyValue(h, "color") },
  // ---- glue-resize-observer: the 4 entry reads + the 2 size reads
  { segment: "resizeObserverEntry", table: "__resizeObserverEntryHandles", label: "resizeObserverEntry.getTarget", call: (h) => resizeObserverEntry_exports.getTarget(h) },
  { segment: "resizeObserverEntry", table: "__resizeObserverEntryHandles", label: "resizeObserverEntry.getContentRect", call: (h) => resizeObserverEntry_exports.getContentRect(h) },
  { segment: "resizeObserverEntry", table: "__resizeObserverEntryHandles", label: "resizeObserverEntry.getBorderBoxSize", call: (h) => resizeObserverEntry_exports.getBorderBoxSize(h) },
  { segment: "resizeObserverEntry", table: "__resizeObserverEntryHandles", label: "resizeObserverEntry.getContentBoxSize", call: (h) => resizeObserverEntry_exports.getContentBoxSize(h) },
  { segment: "resizeObserverSize", table: "__resizeObserverSizeHandles", label: "resizeObserverSize.getInlineSize", call: (h) => resizeObserverSize_exports.getInlineSize(h) },
  { segment: "resizeObserverSize", table: "__resizeObserverSizeHandles", label: "resizeObserverSize.getBlockSize", call: (h) => resizeObserverSize_exports.getBlockSize(h) },
];

/** A number another table minted — one foreign slice per segment name. */
const FOREIGN = Object.fromEntries(
  Object.entries(SEGMENTS).map(([name, value]) => [
    name,
    segmentBase(0n, name) + 3n,
  ]),
);

test("MUT:mirror-segment-foreign-handle-refused — every reader refuses a number another table minted", () => {
  resetAll();
  for (const reader of READERS) {
    for (const [other, foreign] of Object.entries(FOREIGN)) {
      if (other === reader.segment) continue;
      const expected = wrongSegment(foreign, reader.segment);
      assert.throws(
        () => reader.call(foreign),
        (error) => error.message === expected,
        `MUT:mirror-segment-foreign-handle-refused — ${reader.label} did not refuse ${other}'s handle with "${expected}"`,
      );
    }
  }
});

test("MUT:mirror-segment-guard-outranks-table-content — a PLANTED foreign handle is still refused", () => {
  resetAll();
  for (const reader of READERS) {
    for (const [other, foreign] of Object.entries(FOREIGN)) {
      if (other === reader.segment) continue;
      // Planted under the FOREIGN number in THIS table: a plain `get` would find
      // it. Only the segment guard can refuse the number. Deleting the planting
      // line below reds this test while the one above stays green.
      // MUT:mirror-segment-guard-outranks-table-content
      globalThis[reader.table].set(foreign, { planted: true });
      assert.notEqual(
        globalThis[reader.table].get(foreign),
        undefined,
        `MUT:mirror-segment-guard-outranks-table-content — the fixture must really plant ${other}'s handle into ${reader.table}`,
      );
      const expected = wrongSegment(foreign, reader.segment);
      assert.throws(
        () => reader.call(foreign),
        (error) => error.message === expected,
        `MUT:mirror-segment-guard-outranks-table-content — ${reader.label} answered a PLANTED ${other} handle instead of refusing its segment`,
      );
      globalThis[reader.table].delete(foreign);
    }
  }
});

test("MUT:mirror-remove-listener-arity — removeEventListener is the WIT's two parameters and it detaches the listener", () => {
  resetAll();
  // `remove-event-listener: func(target: node-handle, listener-id: u64)` — TWO
  // parameters, and jco passes exactly two. Declaring a third binds `undefined`
  // and the host lookup never matches: the call reports success while nothing
  // is detached. The id carries the type back through `__listenerHandles`.
  // MUT:mirror-remove-listener-arity
  assert.equal(
    eventTarget_exports.removeEventListener.length,
    2,
    "MUT:mirror-remove-listener-arity — removeEventListener must declare exactly the WIT's two parameters",
  );
  const attached = [];
  const detached = [];
  const element = {
    addEventListener(type, listener, capture) {
      attached.push([type, listener, capture]);
    },
    removeEventListener(type, listener, capture) {
      detached.push([type, listener, capture]);
    },
  };
  const elementHandle = plantElement(element);
  const listenerHandle = eventTarget_exports.addEventListener(elementHandle, "click", false);
  assert.equal(typeof listenerHandle, "bigint", "addEventListener must return a listener id");
  assert.equal(attached.length, 1, "the host must have been asked to attach once");
  assert.equal(
    globalThis.__listenerHandles.has(listenerHandle),
    true,
    "the listener id must be in the listener table before removal",
  );
  eventTarget_exports.removeEventListener(elementHandle, listenerHandle);
  assert.equal(
    globalThis.__listenerHandles.has(listenerHandle),
    false,
    "MUT:mirror-remove-listener-arity — a two-argument removeEventListener must detach the listener that id names",
  );
  assert.deepEqual(
    detached,
    [attached[0]],
    "MUT:mirror-remove-listener-arity — remove must detach exactly the (type, handler, capture) triple add attached",
  );
});

test("MUT:mirror-remove-listener-capture — a capture-phase listener is detached with its own capture flag", () => {
  resetAll();
  // The DOM matches listeners on (type, fn, capture). `remove-event-listener` is a
  // two-parameter WIT op and carries no capture flag, so the flag must ride along in
  // `__listenerHandles` from add time — otherwise a capture listener is never
  // detached while its table entry is deleted (it could never be removed again).
  // MUT:mirror-remove-listener-capture
  const attached = [];
  const detached = [];
  const element = {
    addEventListener(type, listener, capture) {
      attached.push([type, listener, capture]);
    },
    removeEventListener(type, listener, capture) {
      detached.push([type, listener, capture]);
    },
  };
  const elementHandle = plantElement(element);
  const listenerHandle = eventTarget_exports.addEventListener(elementHandle, "click", true);
  assert.deepEqual(
    attached,
    [["click", attached[0][1], true]],
    "the host must have been asked to attach with capture=true",
  );
  eventTarget_exports.removeEventListener(elementHandle, listenerHandle);
  assert.deepEqual(
    detached,
    [attached[0]],
    "MUT:mirror-remove-listener-capture — the capture=true listener must be detached with the same (type, handler, true) triple it was added with",
  );
  assert.equal(
    globalThis.__listenerHandles.has(listenerHandle),
    false,
    "MUT:mirror-remove-listener-capture — the host's listener record must be dropped too",
  );
});

test("MUT:mirror-segment-not-found-stays-a-miss — an in-segment number that is not in the table keeps the reader's default", () => {
  resetAll();
  // A number from the reader's OWN slice that the table does not hold: the old
  // default must survive, or the two refusals would collapse into one and a
  // guard deletion could not be told from an empty table.
  // MUT:mirror-segment-not-found-stays-a-miss
  const inSlice = (segment) => segmentBase(0n, segment) + 5n;
  assert.deepEqual(
    platformHelpers_exports.getBoundingClientRect(inSlice("element")),
    { x: 0, y: 0, width: 0, height: 0 },
    "MUT:mirror-segment-not-found-stays-a-miss — an in-segment element miss must keep the zero rect",
  );
  assert.equal(
    event_exports.getEventType(inSlice("event")),
    "",
    "MUT:mirror-segment-not-found-stays-a-miss — an in-segment event miss must keep the empty type",
  );
  assert.equal(
    mutationRecord_exports.getType(inSlice("mutationRecord")),
    "",
    "MUT:mirror-segment-not-found-stays-a-miss — an in-segment record miss must keep ''",
  );
  assert.equal(
    nodeList_exports.getLength(inSlice("nodeList")),
    0,
    "MUT:mirror-segment-not-found-stays-a-miss — an in-segment list miss must keep 0",
  );
  // …while the same number IS refused when it came from another table.
  assert.throws(
    () => event_exports.getEventType(inSlice("element")),
    (error) => error.message === wrongSegment(inSlice("element"), "event"),
    "MUT:mirror-segment-not-found-stays-a-miss — a foreign number must be refused, not defaulted",
  );
});

// ---------------------------------------------------------------------------
// (e) the 398 module-private tables (issue #254): one segment, sub-sliced per table
// ---------------------------------------------------------------------------
//
// Every `glue-*.ts` that imports nothing carries module-private tables — `const
// _xhandles = new Map()` + `let _nextX = …`, minted by `_nextX++`, read back by a
// `.get` — and all 398 of those counters started at `1n`. On this surface `1n` is
// also the page's first element handle (seed `0n`, segment 0), so a private number
// was answered by every element reader AND by every other private table with an
// entry under it. Measured at c976db6 through the real entry points: crypto's first
// SubtleCrypto was answered as the first element and as a BatteryManager, and
// auth's first request id polled through notifications answered notifications'
// own request.
//
// The segment field is five bits and ids 17–31 set the canvas bit, so after 0–14
// there is ONE id left for 398 tables: `private` (15), sub-sliced per table by
// `privateTableBase` (2^18 numbers each, 512 fit). Two pins: the SHAPE of all 398
// initialisers (`MUT:private-table-source-shape`), and the NUMBERS a sample mints
// through its real entry point, read back through its own reader.

const { TABLE_SEGMENT_STRIDE, PRIVATE_TABLE_STRIDE, PRIVATE_TABLE_COUNT, privateTableBase } = mirrorSeg;

const SRC_DIR = new URL("../src/", import.meta.url);
/** Any declaration of a `_next*` counter, with or without a type annotation. */
const PRIVATE_DECL = /^\s*(?:let|var|const)\s+(_next\w+)\s*(?::\s*[^=]+)?=\s*(.+?);\s*$/;
const PRIVATE_BASE = /^privateTableBase\((\d+)\)$/;
/** A line that starts a `_next*` binding: its declaration MUST be a complete one-line declaration. */
const PRIVATE_DECL_START = /^\s*(?:let|var|const)\s+(_next\w+)\b/;
/**
 * Any assignment INTO a `_next*` name, wherever it sits in the line (`=`, `+=`,
 * `-=`, …): `if (x) _nextX = 1n;`, `{ _nextX += 1n }` and `foo(); _nextX = 1n;`
 * all match. Not `++`, not `==`/`>=`, not a property (`globalThis.__nextX`).
 * Whether a match is the declaration or a re-seed is decided by what precedes it
 * on its line, in `scanPrivateDeclarations`.
 */
const PRIVATE_ASSIGN = /(?<![\w.$])(_next\w+)\s*(?:[-+*/%&|^]|&&|\|\||\?\?)?=(?!=)/g;
/** The one import line every seeded file carries. */
const PRIVATE_IMPORT = /^import \{ privateTableBase \} from "\.\/handle-segments\.ts";$/gm;
/**
* The three `number` counters of glue-platform.ts are the `s32` / `u32` timer and
 * animation ids of the WIT's timer-callbacks / animation-callbacks interfaces:
 * returned to the guest, but not `u64` handles and outside this number space.
 */
const NON_HANDLE_COUNTERS = new Set(["_nextIntervalId", "_nextTimeoutId", "_nextAnimationId"]);

/** Every private counter declaration under `src/`, with the sub-slice it takes. */
function scanPrivateDeclarations() {
  const rows = [];
  const reseeded = [];
  const importsMissing = [];
  const malformed = [];
  for (const file of readdirSync(SRC_DIR).filter((f) => /^glue-.*\.ts$/.test(f)).sort()) {
    const text = readFileSync(new URL(file, SRC_DIR), "utf8");
    const lines = text.split("\n");
    for (const [i, line] of lines.entries()) {
      const decl = PRIVATE_DECL.exec(line);
      if (decl) {
        if (NON_HANDLE_COUNTERS.has(decl[1])) continue;
        const base = PRIVATE_BASE.exec(decl[2]);
        rows.push({ file, counter: decl[1], at: `${file}:${i + 1}`, init: decl[2], index: base ? BigInt(base[1]) : null });
      }
      // A declaration that is not the complete one-line shape (a continued
      // initialiser, no `;`, a trailing body …) would be invisible to every
      // row check — record it so the pin refuses it instead of skipping it.
      else if (PRIVATE_DECL_START.test(line)) malformed.push(`${file}:${i + 1}: ${line.trim()}`);
    }
    // Re-seeds: every assignment into a `_next*` name that is not its declaration.
    for (const m of text.matchAll(PRIVATE_ASSIGN)) {
      if (NON_HANDLE_COUNTERS.has(m[1])) continue;
      const lineStart = text.lastIndexOf("\n", m.index - 1) + 1;
      if (/^\s*(?:let|var|const)\s+$/.test(text.slice(lineStart, m.index))) continue;
      const at = `${file}:${text.slice(0, m.index).split("\n").length}`;
      reseeded.push(`${at}: ${text.slice(lineStart, text.indexOf("\n", m.index)).trim()}`);
    }
    const imports = (text.match(PRIVATE_IMPORT) ?? []).length;
    if (rows.some((r) => r.file === file) && imports !== 1) importsMissing.push(`${file}: ${imports} import line(s)`);
  }
  return { rows, reseeded, importsMissing, malformed };
}

test("MUT:private-table-source-shape — every private counter initialises at its own privateTableBase(i), its file imports it, and nothing ever re-seeds one", () => {
  const { rows, reseeded, importsMissing, malformed } = scanPrivateDeclarations();
  assert.deepEqual(
    malformed,
    [],
    "MUT:private-table-source-shape — a `_next*` declaration is not one complete line (`let _nextX = privateTableBase(i);`): a continued initialiser hides the counter from the row checks below",
  );
  assert.deepEqual(
    importsMissing,
    [],
    "MUT:private-table-source-shape — a file seeded from privateTableBase carries no exactly-one import of it (@ts-nocheck hides the missing name from tsc; the module throws ReferenceError at load)",
  );
  assert.deepEqual(
    reseeded,
    [],
    "MUT:private-table-source-shape — a private counter is re-assigned; the initialiser is the only seed a private table has, so a re-seed at `1n` reopens #254 unseen",
  );
  assert.equal(
    new Set(rows.map((r) => r.file)).size,
    20,
    "MUT:private-table-source-shape — 20 files carry the private counters (issue #254)",
  );
  assert.equal(
    rows.length,
    398,
    `MUT:private-table-source-shape — ${rows.length} private counters found, 398 declared by #254; a new private table must take its own sub-slice (update this count deliberately)`,
  );
  const unseeded = rows.filter((r) => r.index === null).map((r) => `${r.at} ${r.counter} = ${r.init}`);
  assert.deepEqual(
    unseeded,
    [],
    "MUT:private-table-source-shape — these private counters are not seeded from privateTableBase (a `1n` here is the collision of #254)",
  );
  const firstOwner = new Map();
  const shared = [];
  for (const r of rows) {
    if (firstOwner.has(r.index)) shared.push(`${r.at} ${r.counter} and ${firstOwner.get(r.index)} both take sub-slice ${r.index}`);
    else firstOwner.set(r.index, `${r.at} ${r.counter}`);
    assert.ok(
      r.index >= 0n && r.index < PRIVATE_TABLE_COUNT,
      `MUT:private-table-source-shape — ${r.at} ${r.counter} takes sub-slice ${r.index}, outside 0..${PRIVATE_TABLE_COUNT - 1n}`,
    );
  }
  assert.deepEqual(
    shared,
    [],
    "MUT:private-table-source-shape — two private tables share one sub-slice, so their numbers coincide again",
  );
});

test("MUT:private-table-modules-load — every seeded glue module evaluates, so its privateTableBase import is really there", async () => {
  // The structural half of the import check above: `@ts-nocheck` keeps tsc from
  // seeing a missing name, and esbuild bundles a free identifier without a word,
  // so the first thing that notices a deleted import is the module's own load.
  // MUT:private-table-modules-load
  const files = [...new Set(scanPrivateDeclarations().rows.map((r) => r.file))];
  for (const file of files) {
    await assert.doesNotReject(
      () => import(new URL(file, SRC_DIR)),
      `MUT:private-table-modules-load — ${file} did not evaluate: a seeded file without its privateTableBase import throws ReferenceError at load`,
    );
  }
});

// ------
// a sample of private tables, driven through their REAL mint and read-back ops
// ------

const crypto_exports = await import("../src/glue-crypto.ts");
const device_exports = await import("../src/glue-device.ts");
const fetch_exports = await import("../src/glue-fetch.ts");
const auth_exports = await import("../src/glue-auth.ts");
const notifications_exports = await import("../src/glue-notifications.ts");
const performance_exports = await import("../src/glue-performance.ts");

/** Install `stub` on globalThis for the duration of `fn`, restoring every key after. */
function withGlobals(stub, fn) {
  const saved = Object.keys(stub).map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]);
  Object.defineProperties(
    globalThis,
    Object.fromEntries(Object.entries(stub).map(([k, v]) => [k, { configurable: true, writable: true, value: v }])),
  );
  try {
    return fn();
  } finally {
    for (const [k, d] of saved) {
      if (d) Object.defineProperty(globalThis, k, d);
      else delete globalThis[k];
    }
  }
}

const PENDING = () => new Promise(() => {});
const SUBTLE = { digest: PENDING };
const CRYPTO_WINDOW = { window: { crypto: { subtle: SUBTLE } } };

/**
 * One row per sampled private table: the file and counter it is declared as, the
 * globals its mint needs, the real mint op, the table's own reader op with the
 * reading it must give the handle it minted, and the reader's own miss for a
 * number absent from its table (an `Error` means the reader throws it).
 */
const PRIVATE_ROWS = [
  {
    file: "glue-auth.ts",
    counter: "_nextAsyncHandle",
    exports: () => auth_exports,
    stub: () => ({ Credential: { isConditionalMediationAvailable: PENDING } }),
    mint: (m) => m.CredentialIsConditionalMediationAvailable(),
    read: (m, h) => m.pollIsConditionalMediationAvailable(h),
    expectReading: undefined,
    miss: (h) => ({ ok: false, error: `Unknown request ID ${h}` }),
  },
  {
    file: "glue-crypto.ts",
    counter: "_nextSubtleCrypto",
    exports: () => crypto_exports,
    stub: () => CRYPTO_WINDOW,
    mint: (m) => m.getSubtle(),
    read: (m, h) => typeof m.digest(h, 0n, new Uint8Array()),
    expectReading: "bigint",
    miss: (h) => new Error(`SubtleCrypto handle ${h} not found`),
  },
  {
    file: "glue-device.ts",
    counter: "_nextBatteryManager",
    exports: () => device_exports,
    stub: () => ({ navigator: { battery: { charging: true } } }),
    mint: (m) => m.getBattery(),
    read: (m, h) => m.getCharging(h),
    expectReading: true,
    miss: (h) => new Error(`battery-manager handle ${h} not found`),
  },
  {
    file: "glue-fetch.ts",
    counter: "_nextResponse",
    exports: () => fetch_exports,
    stub: () => ({}),
    mint: (m) => m.ResponseError(),
    read: (m, h) => m.getRedirected(h),
    expectReading: 0n,
    miss: (h) => new Error(`response handle ${h} not found`),
  },
  {
    file: "glue-notifications.ts",
    counter: "_nextAsyncHandle",
    exports: () => notifications_exports,
    stub: () => ({ Notification: { requestPermission: PENDING, permission: "default" } }),
    mint: (m) => m.requestPermission(undefined),
    read: (m, h) => m.pollRequestPermission(h),
    expectReading: undefined,
    miss: (h) => ({ ok: false, error: `Unknown request ID ${h}` }),
  },
  {
    file: "glue-performance.ts",
    counter: "_nextPerformanceTiming",
    exports: () => performance_exports,
    stub: () => ({ window: { performance: { timing: { unloadEventStart: 7 } } } }),
    mint: (m) => m.getTiming(),
    read: (m, h) => m.PerformanceTimingGetUnloadEventStart(h),
    expectReading: 7n,
    miss: (h) => new Error(`PerformanceTiming handle ${h} not found`),
  },
  {
    file: "glue-performance.ts",
    counter: "_nextPerformanceNavigation",
    exports: () => performance_exports,
    stub: () => ({ window: { performance: { navigation: { getType: () => 1 } } } }),
    mint: (m) => m.getNavigation(),
    read: (m, h) => m.PerformanceNavigationGetType(h),
    expectReading: 1,
    miss: (h) => new Error(`PerformanceNavigation handle ${h} not found`),
  },
];

/** The sub-slice index a private counter is declared with (from the source scan). */
function declaredIndex(file, counter) {
  const row = scanPrivateDeclarations().rows.find((r) => r.file === file && r.counter === counter);
  assert.ok(row && row.index !== null, `no privateTableBase declaration for ${file} ${counter}`);
  return row.index;
}

/** The sub-slice of the `private` segment a number was minted in. */
function subSliceOf(handle) {
  return (handle - segmentBase(0n, "private")) / PRIVATE_TABLE_STRIDE;
}

function mintEach() {
  return PRIVATE_ROWS.map((row) => {
    const m = row.exports();
    return { ...row, handle: withGlobals(row.stub(), () => row.mint(m)) };
  });
}

test("MUT:private-table-mints-distinct — each sampled private table mints in its own sub-slice of the private segment, its own reader reads it back, and no two mint the same number", () => {
  const minted = mintEach();
  for (const row of minted) {
    const m = row.exports();
    assert.equal(typeof row.handle, "bigint", `${row.file} ${row.counter} did not mint a bigint`);
    assert.equal(
      handleSegment(row.handle),
      SEGMENTS.private,
      `MUT:private-table-mints-distinct — ${row.file} ${row.counter} minted ${row.handle} outside the private segment`,
    );
    assert.equal(
      subSliceOf(row.handle),
      declaredIndex(row.file, row.counter),
      `MUT:private-table-mints-distinct — ${row.file} ${row.counter} minted ${row.handle} outside the sub-slice it is declared with`,
    );
    assert.deepEqual(
      withGlobals(row.stub(), () => row.read(m, row.handle)),
      row.expectReading,
      `MUT:private-table-mints-distinct — ${row.file} ${row.counter}'s own reader did not read back the handle it minted`,
    );
  }
  const numbers = minted.map((r) => String(r.handle));
  assert.equal(
    new Set(numbers).size,
    numbers.length,
    "MUT:private-table-mints-distinct — two private tables minted the same number: " +
      JSON.stringify(minted.map((r) => [r.file, r.counter, String(r.handle)])),
  );
});

test("MUT:private-table-foreign-is-a-miss — a private number given to another private table's reader is that reader's own miss, and shared readers refuse it by segment", () => {
  const minted = mintEach();
  for (const a of minted) {
    for (const b of minted) {
      if (a === b) continue;
      const m = b.exports();
      const expected = b.miss(a.handle);
      const why = `MUT:private-table-foreign-is-a-miss — ${b.file} ${b.counter}'s reader answered ${a.file} ${a.counter}'s handle ${a.handle} instead of its own miss`;
      if (expected instanceof Error) {
        assert.throws(() => withGlobals(b.stub(), () => b.read(m, a.handle)), (error) => error.message === expected.message, why);
      } else {
        assert.deepEqual(withGlobals(b.stub(), () => b.read(m, a.handle)), expected, why);
      }
    }
  }
  // The shared element reader refuses a private number by segment — before this
  // change it answered the page's first element for the `1n` every private table
  // minted, because `1n` IS an element-slice number and the guard had nothing to refuse.
  // MUT:private-table-foreign-is-a-miss
  resetAll();
  const elementHandle = plantElement({ getBoundingClientRect: () => ({ x: 1, y: 2, width: 3, height: 4 }) });
  for (const a of minted) {
    assert.throws(
      () => element_exports.getBoundingClientRect(a.handle),
      (error) => error.message === wrongSegment(a.handle, "element"),
      `MUT:private-table-foreign-is-a-miss — element.getBoundingClientRect answered ${a.file} ${a.counter}'s handle ${a.handle} instead of refusing its segment`,
    );
  }
  // …and the reverse: an element-slice number is a private reader's miss, never the element.
  const battery = minted.find((r) => r.counter === "_nextBatteryManager");
  assert.throws(
    () => withGlobals(battery.stub(), () => battery.exports().getCharging(elementHandle)),
    (error) => error.message === `battery-manager handle ${elementHandle} not found`,
    "MUT:private-table-foreign-is-a-miss — device.getCharging answered the element planted at the element-slice number instead of its own not-found",
  );
});

test("MUT:private-table-avoid-bit31 — the private sub-slices tile segment 15 exactly up to the canvas bit, and no index past them allocates", () => {
  const CANVAS_CONTEXT_HANDLE_BIT = 1n << 31n;
  assert.equal(
    PRIVATE_TABLE_COUNT * PRIVATE_TABLE_STRIDE,
    TABLE_SEGMENT_STRIDE,
    "MUT:private-table-avoid-bit31 — count × stride must tile the private segment exactly; an overshoot mints into bit 31",
  );
  const last = privateTableBase(PRIVATE_TABLE_COUNT - 1n);
  assert.equal(
    last + PRIVATE_TABLE_STRIDE,
    CANVAS_CONTEXT_HANDLE_BIT,
    "MUT:private-table-avoid-bit31 — the last private number must stop one short of the canvas bit",
  );
  assert.equal(last & CANVAS_CONTEXT_HANDLE_BIT, 0n, "MUT:private-table-avoid-bit31 — the last sub-slice sets the canvas bit");
  assert.equal(privateTableBase(0n), segmentBase(0n, "private"), "MUT:private-table-avoid-bit31 — sub-slice 0 must start at the private segment's base");
  assert.throws(
    () => privateTableBase(PRIVATE_TABLE_COUNT),
    /private table index 512 is outside/,
    "MUT:private-table-avoid-bit31 — index 512 is the canvas bit; it must be refused where it is evaluated (every glue module's load)",
  );
  assert.throws(() => privateTableBase(-1n), /private table index -1 is outside/, "MUT:private-table-avoid-bit31 — a negative index must be refused");
  for (const r of scanPrivateDeclarations().rows) {
    assert.ok(r.index !== null, `MUT:private-table-avoid-bit31 — ${r.at} ${r.counter} is not seeded from privateTableBase (see MUT:private-table-source-shape)`);
    assert.equal(
      privateTableBase(r.index) & CANVAS_CONTEXT_HANDLE_BIT,
      0n,
      `MUT:private-table-avoid-bit31 — ${r.at} ${r.counter} (sub-slice ${r.index}) mints into the canvas bit`,
    );
  }
  // The private row's own refusal sentence. No private reader calls the guard
  // today (they are the generated @ts-nocheck glue, ledger L40); the label is
  // pinned so the sentence is fixed before a reader does.
  const probe = segmentBase(0n, "element") + 1n;
  assert.throws(
    () => requireSegment(probe, "private"),
    (error) => error.message === `handle ${probe} is not a module-private-table handle (wrong segment)`,
    "MUT:private-table-avoid-bit31 — the private row's refusal sentence drifted",
  );
});

test("MUT:private-table-reseed-into-own-sub-slice — re-evaluating a glue module (the only reset a private counter has) re-mints the table's own sub-slice, never another table's", async () => {
  const others = mintEach()
    .filter((r) => r.file !== "glue-crypto.ts")
    .map((r) => [r.file, r.counter, r.handle]);
  const fresh = await import(freshSpecifier("../src/glue-crypto.ts"));
  const again = withGlobals(CRYPTO_WINDOW, () => fresh.getSubtle());
  assert.equal(handleSegment(again), SEGMENTS.private, "MUT:private-table-reseed-into-own-sub-slice — a re-evaluated module minted outside the private segment");
  assert.equal(
    subSliceOf(again),
    declaredIndex("glue-crypto.ts", "_nextSubtleCrypto"),
    "MUT:private-table-reseed-into-own-sub-slice — a re-evaluated module re-seeded outside its own sub-slice",
  );
  assert.equal(
    typeof withGlobals(CRYPTO_WINDOW, () => fresh.digest(again, 0n, new Uint8Array())),
    "bigint",
    "MUT:private-table-reseed-into-own-sub-slice — the re-evaluated module's own reader did not accept the handle it re-minted",
  );
  assert.equal(
    others.some(([, , h]) => h === again),
    false,
    "MUT:private-table-reseed-into-own-sub-slice — the re-seeded table minted a number another private table owns: " +
      JSON.stringify(others, (_, v) => (typeof v === "bigint" ? String(v) : v)),
  );
});
