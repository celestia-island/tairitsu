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
 * Run with: node --experimental-strip-types --test test/handle-segments.test.mjs
 */

import assert from "node:assert/strict";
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
const { element_exports, node_exports, nonElementParentNode_exports } = await import(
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

  // The mirror-only rows: their own slices, from 17 up, distinct from every
  // runtime row and from each other. Pinned literally so a local edit (or a
  // swap of two) is red here.
  assert.deepEqual(
    { ...MIRROR_SEGMENTS },
    {
      canvasCtx: 17n,
      mql: 18n,
      fileList: 19n,
      validityState: 20n,
      webSocket: 21n,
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
      value >= 17n,
      `MUT:mirror-segments-reconciled — mirror-only segment ${name} must be 17 or above`,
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

test("MUT:mirror-segment-first-handles-distinct — every shared table's first handle is its own number", async () => {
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

test("MUT:mirror-segment-reset-into-own-segment — every init / reset point writes its own segment", async () => {
  resetAll();
  for (const row of MINT_ROWS) {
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
  { segment: "listener", table: "__listenerHandles", label: "eventTarget.removeEventListener", call: (h) => eventTarget_exports.removeEventListener(EL, "click", h) },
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
