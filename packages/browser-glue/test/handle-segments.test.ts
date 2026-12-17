/**
 * Handle SEGMENTS (issue #249): one slice of the number space per handle table.
 *
 * The defect this file pins (issue #249): every per-instance counter started at
 * the instance seed, so the FIRST handle of every table was the SAME number. On
 * one fresh instance `__lookupElement(nodeListHandle)` answered the root
 * element, and each table resolved the other tables' numbers to a live object of
 * the wrong type instead of failing. `MUT:segment-first-handles-distinct` and
 * `MUT:segment-foreign-handle-refused` are the two tests that pin it, and the
 * mutation table in the PR description carries the per-row result of deleting
 * each guard (the guard rows all pass while it stands).
 *
 * Four directions, because three of them are individually satisfiable by a
 * wrong implementation:
 *   1. distinct numbers — a per-table OFFSET alone satisfies this and nothing
 *      else, and an offset is not a guard;
 *   2. foreign numbers refused, per table, each pinned by `error.message`;
 *   3. dispose resets every counter to ITS OWN segment (a reset to the bare
 *      seed reopens the collision, but only after the first dispose);
 *   4. direction 2 again with the foreign number PLANTED in the target table,
 *      so the only thing that can refuse it is the segment guard.
 *
 * Every table with a counter of its own appears here. The exception
 * (`__documentHandles`, answered with the page document for the literal `0`
 * that its only caller passes) is listed at the bottom with that reason rather
 * than given an invented segment.
 *
 * Run with: node --experimental-strip-types --test test/handle-segments.test.ts
 */

import assert from "node:assert/strict";
import { register } from "node:module";
import test from "node:test";

register("./ts-resolve-hook.ts", import.meta.url);

const RUNTIME = new URL("../src/runtime/", import.meta.url).pathname;

// The real modules: the counters live in `instance.ts`, the guards in
// `handleSegments.ts`, and the readers are the ones the registry wires.
interface InstanceLike {
  id: number;
  seed: bigint;
  counters: Record<string, bigint>;
  tables: Record<string, Map<bigint, unknown>>;
  dispose(): void;
}

type Runtime = {
  TairitsuInstance: new () => InstanceLike;
  createInstance: () => InstanceLike;
  disposeInstance: (instance: InstanceLike) => boolean;
  setCurrentInstance: (instance: InstanceLike | null) => InstanceLike | null;
  installGlobalDelegates: () => void;
};

const runtime: Runtime = (await import(RUNTIME + "instance.ts")) as Runtime;
const { COUNTER_SEGMENTS: COUNTER_SEGMENT_MAP } = (await import(
  RUNTIME + "instance.ts"
)) as unknown as { COUNTER_SEGMENTS: Record<string, string> };
const {
  COUNTER_NAMES,
  createInstance,
  disposeInstance,
  setCurrentInstance,
  installGlobalDelegates,
} = runtime as unknown as Runtime & { COUNTER_NAMES: readonly string[] };
const { HANDLE_SEGMENTS, handleSegment, requireSegment, segmentBase, TABLE_SEGMENT_STRIDE } =
  await import(RUNTIME + "handleSegments.ts");

// The readers under test, imported for real so the guard that runs is the one
// the page ships (a re-implementation here would pin nothing).
const { lookupElement: moduleLookupElement, lookupNode: moduleLookupNode } = await import(
  RUNTIME + "helpers.ts"
);
const { nodeList_exports } = await import(RUNTIME + "nodeList.ts");
const { mutationRecord_exports } = await import(RUNTIME + "mutationRecord.ts");
const { resizeObserverEntry_exports } = await import(RUNTIME + "resizeObserverEntry.ts");
const { resizeObserverSize_exports } = await import(RUNTIME + "resizeObserverSize.ts");
const { mediaQueryList_exports } = await import(RUNTIME + "mediaQueryList.ts");
const { eventTarget_exports } = await import(RUNTIME + "eventTarget.ts");
const { event_exports } = await import(RUNTIME + "event.ts");
const { element_exports } = await import(RUNTIME + "element.ts");
const { observers_exports } = await import(RUNTIME + "observers.ts");
const { mouseEvent_exports } = await import(RUNTIME + "mouseEvent.ts");
const { wheelEvent_exports } = await import(RUNTIME + "wheelEvent.ts");
const { pointerEvent_exports } = await import(RUNTIME + "pointerEvent.ts");
const { nonElementParentNode_exports } = await import(RUNTIME + "nonElementParentNode.ts");
const { platformHelpers_exports } = await import(RUNTIME + "platformHelpers.ts");
const { canvasRect_exports } = await import(RUNTIME + "canvasRect.ts");
const { webgl_exports } = await import(RUNTIME + "webgl.ts");
// Installs `globalThis.__lookupCssStyleDeclaration` — the reader this file drives
// for the CSS-declaration row (the module, not the export object, owns it).
await import(RUNTIME + "elementCssInlineStyle.ts");

installGlobalDelegates();
/** The exact wrong-segment sentence, per segment (mirrors `handleSegments.ts`). */
const SEGMENT_MESSAGE: Record<string, string> = {
  element: "an element/node handle (wrong segment)",
  nodeList: "a node-list handle (wrong segment)",
  mutationRecord: "a mutation-record handle (wrong segment)",
  resizeObserverEntry: "a resize-observer-entry handle (wrong segment)",
  resizeObserverSize: "a resize-observer-size handle (wrong segment)",
  domRect: "a dom-rect handle (wrong segment)",
  cssStyleDeclaration: "a css-style-declaration handle (wrong segment)",
  mediaQueryList: "a media-query-list handle (wrong segment)",
  listener: "a listener handle (wrong segment)",
  event: "an event handle (wrong segment)",
  canvas: "a canvas-context handle (wrong segment)",
  webgl: "a webgl-object handle (wrong segment)",
};

/** One row per handle table that has a counter: how to mint, and how to read. */
interface Row {
  /** The counter this table mints from (`instance.counters` key). */
  counter: string;
  /** The segment `handleSegments.ts` assigns it. */
  segment: string;
  /** The `globalThis.__next*` accessor the glue increments. */
  accessor: string;
  /** The table the mint writes. */
  table: string;
  /** Read one handle; throws its own refusal for a number it will not answer. */
  read: (handle: bigint) => unknown;
  /**
   * The exact refusal message this reader produces, when it is not the bare
   * sentence from `handleSegments.ts` (a reader that wraps the cause, say).
   */
  refusal?: (handle: bigint) => string;
}

let active: InstanceLike | null = null;

function currentInstance(): InstanceLike {
  if (!active) throw new Error("no active instance");
  return active;
}

/** Mint one handle from `row`'s own counter, the way the glue stores it. */
function mint(row: Row): bigint {
  const instance = currentInstance();
  const handle = (globalThis as any)[row.accessor]++;
  instance.tables[row.table].set(handle, { minted: row.counter });
  return handle;
}

/** Run `fn` with a fresh instance current, and dispose it afterwards. */
function withFreshInstance<T>(fn: (instance: InstanceLike) => T): T {
  const instance = createInstance();
  const previous = setCurrentInstance(instance);
  active = instance;
  try {
    return fn(instance);
  } finally {
    active = null;
    setCurrentInstance(previous);
    disposeInstance(instance);
  }
}

/** The exact sentence the guard throws for `segment` and `handle`. */
function wrongSegment(handle: bigint, segment: string): string {
  return `handle ${handle} is not ${SEGMENT_MESSAGE[segment]}`;
}

/** The exact sentence `row`'s reader throws for a foreign `handle`. */
function expectedRefusal(row: Row, handle: bigint): string {
  return row.refusal ? row.refusal(handle) : wrongSegment(handle, row.segment);
}

/**
 * A live element handle of the current instance, for the rows whose reader
 * resolves its TARGET first (`remove-event-listener`).
 *
 * Set by the fixture after minting; without it the target lookup fails with a
 * "not found" and the listener guard this row is about stays unexercised.
 */
let elementTargetHandle = 0n;

const ROWS: Row[] = [
  {
    counter: "nextHandle",
    segment: "element",
    accessor: "__nextHandle",
    table: "elementHandles",
    read: (handle) => globalThis.__lookupElement(handle),
    // #248's canvas arm comes first in `__lookupElement`: a canvas-SLICE handle
    // is answered with the "not found" sentence, not the guard's (both are
    // refusals; the arm is pinned by `MUT:segment-canvas-arm-all-copies`). The
    // arm tests the slice, not bit 31 — the `webgl` slice (17) sets the bit too
    // and must get the guard's sentence.
    refusal: (handle) =>
      handleSegment(handle) === HANDLE_SEGMENTS.canvas
        ? "Element handle " + handle + " not found"
        : wrongSegment(handle, "element"),
  },
  {
    counter: "nextNodeList",
    segment: "nodeList",
    accessor: "__nextNodeList",
    table: "nodeListHandles",
    read: (handle) => nodeList_exports.getLength(handle),
  },
  {
    counter: "nextMutationRecord",
    segment: "mutationRecord",
    accessor: "__nextMutationRecord",
    table: "mutationRecordHandles",
    read: (handle) => mutationRecord_exports.getType(handle),
  },
  {
    counter: "nextResizeObserverEntry",
    segment: "resizeObserverEntry",
    accessor: "__nextResizeObserverEntry",
    table: "resizeObserverEntryHandles",
    read: (handle) => resizeObserverEntry_exports.getTarget(handle),
  },
  {
    counter: "nextResizeObserverSizeHandle",
    segment: "resizeObserverSize",
    accessor: "__nextResizeObserverSizeHandle",
    table: "resizeObserverSizeHandles",
    read: (handle) => resizeObserverSize_exports.getInlineSize(handle),
  },
  {
    counter: "nextCssStyleDeclarationHandle",
    segment: "cssStyleDeclaration",
    accessor: "__nextCssStyleDeclarationHandle",
    table: "cssStyleDeclarationHandles",
    read: (handle) => globalThis.__lookupCssStyleDeclaration(handle),
  },
  {
    counter: "nextMediaQueryListHandle",
    segment: "mediaQueryList",
    accessor: "__nextMediaQueryListHandle",
    table: "mediaQueryListHandles",
    read: (handle) => mediaQueryList_exports.getMedia(handle),
  },
  {
    counter: "nextListenerHandle",
    segment: "listener",
    accessor: "__nextListenerHandle",
    table: "listenerHandles",
    read: (handle) => {
      // `remove-event-listener` resolves its TARGET before the listener id, so
      // the target has to be a live element handle: with a bogus one the target
      // refusal fires first and the listener guard stays unexercised.
      eventTarget_exports.removeEventListener(elementTargetHandle, handle);
      return undefined;
    },
    // The only reader that WRAPS its cause: `eventTarget.ts` signals a
    // `result<_, string>` failure by throwing `resultError`, whose message is
    // `<op>: <cause>` and whose cause stringifies as `Error: <guard sentence>`.
    // Still an exact comparison, prefix included.
    refusal: (handle) =>
      "Error removing event listener: Error: " + wrongSegment(handle, "listener"),
  },
  {
    counter: "nextEventHandle",
    segment: "event",
    accessor: "__nextEventHandle",
    table: "eventHandles",
    read: (handle) => event_exports.getEventType(handle),
  },
  {
    counter: "nextCanvasContext",
    segment: "canvas",
    accessor: "__nextCanvasContext",
    table: "canvasContextHandles",
    // `canvas-rect.fill-rect` resolves its `self` through `lookupCanvasContext`,
    // whose wrong-segment sentence predates the label table ("canvas context",
    // no hyphen) — pinned verbatim here so the two cannot drift silently.
    read: (handle) => canvasRect_exports.fillRect(handle, 0, 0, 0, 0),
    refusal: (handle) => "handle " + handle + " is not a canvas context handle (wrong segment)",
  },
  {
    counter: "nextWebglObject",
    segment: "webgl",
    accessor: "__nextWebglObject",
    table: "webglObjectHandles",
    // `webgl.clear` resolves its `self` through `lookupWebglContext` ->
    // `lookupWebglObject` -> `lookupIn`, so the guard fires before the table.
    read: (handle) => webgl_exports.clear(handle, 0),
  },
];

/**
 * Readers that share a segment with a counter row but need their own pin.
 *
 * Each entry is a reader the row above does not drive: a second copy of the same
 * contract (`helpers.ts` keeps a `globalThis` install and a module export), a
 * second op over the same table (`preventDefault` beside `getEventType`), or a
 * reader over a table with no counter. Before this matrix existed the rest of the
 * suite stayed green with any one of those guards deleted (the PR's mutation table
 * records each case), so every entry is fed a foreign handle here and has to
 * answer with its own exact refusal.
 */
interface ExtraReader {
  /** Which segment this reader belongs to (the message it must use). */
  segment: string;
  /** What to call it in failure messages. */
  label: string;
  /** Read one handle; must refuse a foreign one. */
  read: (handle: bigint) => unknown;
  /** Override the exact expected message (readers that wrap their cause). */
  refusal?: (handle: bigint) => string;
}

const EXTRA_READERS: ExtraReader[] = [
  {
    segment: "element",
    label: "globalThis.__lookupNode",
    read: (handle) => globalThis.__lookupNode(handle),
    // `__lookupNode`'s miss text is its own ("Node handle N not found"); the
    // wrong-segment refusal is the shared sentence, so the guard is what fires.
    // #248's canvas arm fires FIRST for a bit-31 handle (same order as element).
    refusal: (handle) =>
      handleSegment(handle) === HANDLE_SEGMENTS.canvas
        ? "Node handle " + handle + " not found"
        : wrongSegment(handle, "element"),
  },
  {
    segment: "element",
    label: "helpers.lookupElement (module twin)",
    read: (handle) => moduleLookupElement(handle),
    refusal: (handle) =>
      handleSegment(handle) === HANDLE_SEGMENTS.canvas
        ? "Element handle " + handle + " not found"
        : wrongSegment(handle, "element"),
  },
  {
    segment: "element",
    label: "helpers.lookupNode (module twin)",
    read: (handle) => moduleLookupNode(handle),
    refusal: (handle) =>
      handleSegment(handle) === HANDLE_SEGMENTS.canvas
        ? "Node handle " + handle + " not found"
        : wrongSegment(handle, "element"),
  },
  {
    segment: "element",
    label: "element.getBoundingClientRect",
    read: (handle) => element_exports.getBoundingClientRect(handle),
  },
  {
    segment: "element",
    label: "observers.getBoundingClientRect",
    read: (handle) => observers_exports.getBoundingClientRect(handle),
  },
  {
    segment: "event",
    label: "eventTarget.preventDefault",
    read: (handle) => eventTarget_exports.preventDefault(handle),
  },
  {
    segment: "event",
    label: "eventTarget.stopPropagation",
    read: (handle) => eventTarget_exports.stopPropagation(handle),
  },
  {
    segment: "event",
    label: "mouseEvent.getClientX",
    read: (handle) => mouseEvent_exports.getClientX(handle),
  },
  {
    segment: "event",
    label: "wheelEvent.getDeltaY",
    read: (handle) => wheelEvent_exports.getDeltaY(handle),
  },
  {
    segment: "event",
    label: "pointerEvent.getPointerId",
    read: (handle) => pointerEvent_exports.getPointerId(handle),
  },
  // `platformHelpers.ts` reads `__elementHandles` at 26 call sites (25 through
  // `elementOf`, 1 through `elementOfId`)
  // (observers, Blobs, IDB databases, audio analysers, contenteditable ops). They
  // and both chokepoints take the same guard, so one reachable op per shape is
  // enough to pin the guard; each of these is driven because it takes a handle
  // straight from the guest and answers a default instead of throwing.
  {
    segment: "element",
    label: "platformHelpers.getBoundingClientRect",
    read: (handle) => platformHelpers_exports.getBoundingClientRect(handle),
  },
  {
    segment: "element",
    label: "platformHelpers.setContentEditable",
    read: (handle) => platformHelpers_exports.setContentEditable(handle, true),
  },
  {
    segment: "element",
    label: "platformHelpers.getSelectionStart",
    read: (handle) => platformHelpers_exports.getSelectionStart(handle),
  },
  {
    segment: "element",
    label: "platformHelpers.analyserGetFrequencyData",
    read: (handle) => platformHelpers_exports.analyserGetFrequencyData(handle),
  },
  {
    segment: "mediaQueryList",
    label: "mediaQueryList.getOnchange",
    read: (handle) => mediaQueryList_exports.getOnchange(handle),
  },
  {
    segment: "element",
    label: "nonElementParentNode.getElementById",
    read: (handle) => nonElementParentNode_exports.getElementById(handle, "app"),
  },
];

/** Which table a segment's reader reads (for the planted direction). */
const SEGMENT_TABLE: Record<string, string> = {
  element: "elementHandles",
  nodeList: "nodeListHandles",
  mutationRecord: "mutationRecordHandles",
  resizeObserverEntry: "resizeObserverEntryHandles",
  resizeObserverSize: "resizeObserverSizeHandles",
  domRect: "domRectHandles",
  cssStyleDeclaration: "cssStyleDeclarationHandles",
  mediaQueryList: "mediaQueryListHandles",
  listener: "listenerHandles",
  event: "eventHandles",
  canvas: "canvasContextHandles",
  webgl: "webglObjectHandles",
};

/** The DOMRect table: a counter and a minting site, and no reader of its own. */
const DOM_RECT: Row = {
  counter: "nextDomRectHandle",
  segment: "domRect",
  accessor: "__nextDomRectHandle",
  table: "domRectHandles",
  // `resizeObserverEntry.getContentRect` mints one; nothing reads the table
  // back (the WIT `dom-rect` record is marshalled inline by `callbackValues`).
  read: () => undefined,
};
test("MUT:segment-first-handles-distinct — every table's first handle is its own number", () => {
  withFreshInstance(() => {
    const minted = new Map<string, bigint>();
    for (const row of [...ROWS, DOM_RECT]) minted.set(row.counter, mint(row));

    const handles = [...minted.values()];
    assert.equal(
      new Set(handles.map(String)).size,
      handles.length,
      "MUT:segment-first-handles-distinct — two tables minted the same first handle: " +
        JSON.stringify([...minted].map(([name, handle]) => [name, String(handle)])),
    );

    // …and each one really sits in its own slice, so the distinctness is the
    // SEGMENTS and not an accident of the minting order.
    for (const row of [...ROWS, DOM_RECT]) {
      assert.equal(
        handleSegment(minted.get(row.counter) as bigint),
        HANDLE_SEGMENTS[row.segment as keyof typeof HANDLE_SEGMENTS],
        `MUT:segment-first-handles-distinct — ${row.counter} must mint in its own segment`,
      );
    }
  });
});

/** Every (reader, foreign handle) pair the two guard directions drive. */
interface GuardPair {
  row: Row;
  foreign: bigint;
  other: Row;
}

/**
 * Mint one handle from every table and build the (reader, foreign handle) pairs.
 *
 * Returns the handles too: the extra-reader matrix below needs a handle of each
 * OTHER segment, and re-minting would answer different numbers.
 */
function guardPairs(): { pairs: GuardPair[]; minted: Map<string, bigint> } {
  const minted = new Map<string, bigint>();
  for (const row of [...ROWS, DOM_RECT]) minted.set(row.counter, mint(row));
  elementTargetHandle = minted.get("nextHandle") as bigint;
  const pairs: GuardPair[] = [];
  for (const row of ROWS) {
    for (const other of [...ROWS, DOM_RECT]) {
      if (other.counter === row.counter) continue;
      pairs.push({ row, foreign: minted.get(other.counter) as bigint, other });
    }
  }
  return { pairs, minted };
}

test("MUT:segment-foreign-handle-refused — every reader refuses a number another table minted", () => {
  withFreshInstance(() => {
    const { pairs, minted } = guardPairs();
    // Sanity: the loop below is worthless if it drives nothing.
    assert.equal(
      pairs.length,
      ROWS.length * ([...ROWS, DOM_RECT].length - 1),
      "MUT:segment-foreign-handle-refused — the pair fixture must cover every table",
    );
    // The message is compared EXACTLY (not by regex): a pattern loose enough to
    // also match the table-miss text would keep this green with the guard
    // deleted, which is the failure mode this direction exists to exclude.
    for (const { row, foreign, other } of pairs) {
      const expected = expectedRefusal(row, foreign);
      assert.throws(
        () => row.read(foreign),
        (error: Error) => error.message === expected,
        `MUT:segment-foreign-handle-refused — ${row.counter} did not refuse ${other.counter}'s handle ` +
          `with "${expected}"`,
      );
    }

    // The same matrix for the readers that are NOT the one op a row names: the
    // second copy of a contract, a second op over the same table, and the readers
    // over tables with no counter. Each gets a handle from every other segment.
    // MUT:segment-extra-readers-guarded
    for (const reader of EXTRA_READERS) {
      for (const other of [...ROWS, DOM_RECT]) {
        if (other.segment === reader.segment) continue;
        const foreign = minted.get(other.counter) as bigint;
        const expected = reader.refusal
          ? reader.refusal(foreign)
          : wrongSegment(foreign, reader.segment);
        assert.throws(
          () => reader.read(foreign),
          (error: Error) => error.message === expected,
          `MUT:segment-extra-readers-guarded — ${reader.label} did not refuse ` +
            `${other.counter}'s handle with "${expected}"`,
        );
      }
    }
  });
});

test("MUT:segment-dispose-resets-into-own-segment — dispose puts every counter back in ITS slice", () => {
  const instance = createInstance();
  try {
    for (const row of [...ROWS, DOM_RECT]) {
      assert.equal(
        instance.counters[row.counter],
        segmentBase(instance.seed, row.segment as keyof typeof HANDLE_SEGMENTS),
        `MUT:segment-dispose-resets-into-own-segment — ${row.counter} must START in its own segment`,
      );
    }
    // Mint from every counter, then dispose: a reset to the bare seed would put
    // every counter back in the element/node slice, and only show up here.
    const previous = setCurrentInstance(instance);
    active = instance;
    try {
      for (const row of [...ROWS, DOM_RECT]) mint(row);
    } finally {
      active = null;
      setCurrentInstance(previous);
    }
    disposeInstance(instance);
    for (const row of [...ROWS, DOM_RECT]) {
      assert.equal(
        instance.counters[row.counter],
        segmentBase(instance.seed, row.segment as keyof typeof HANDLE_SEGMENTS),
        `MUT:segment-dispose-resets-into-own-segment — ${row.counter} must RESET into its own segment`,
      );
      // Only the element/node slice starts AT the seed (segment 0 — see
      // `handleSegments.ts`); every other counter must land above it. This is the
      // arm a "reset everything to `this.seed`" mutation cannot survive, because
      // the line above alone would still hold for the element row.
      if (row.segment !== "element") {
        assert.notEqual(
          instance.counters[row.counter],
          instance.seed,
          `MUT:segment-dispose-resets-into-own-segment — ${row.counter} reset to the bare seed`,
        );
      }
    }
  } finally {
    disposeInstance(instance);
  }
});

test("MUT:segment-guard-outranks-table-content — a PLANTED foreign handle is still refused", () => {
  withFreshInstance((instance) => {
    // The reverse direction: put the foreign entry IN the target table, under the
    // foreign number. A reader that merely looks its table up now finds something
    // and answers — the only thing that can refuse the number is the segment
    // guard. Without this arm, the direction above is satisfiable by an empty
    // table (which is exactly how the pre-change code looked green): deleting the
    // PLANTING line below reds this test while the one above stays green, and
    // deleting the guard reds both. MUT:segment-guard-outranks-table-content
    const { pairs, minted } = guardPairs();
    for (const { row, foreign, other } of pairs) {
      // Planted under the FOREIGN number in THIS table: a `get` would find it.
      instance.tables[row.table].set(foreign, { planted: true });
      assert.notEqual(
        instance.tables[row.table].get(foreign),
        undefined,
        `MUT:segment-guard-outranks-table-content — the fixture must really plant ${row.counter}`,
      );
      const expected = expectedRefusal(row, foreign);
      assert.throws(
        () => row.read(foreign),
        (error: Error) => error.message === expected,
        `MUT:segment-guard-outranks-table-content — ${row.counter} answered a PLANTED ` +
          `${other.counter} handle instead of refusing its segment`,
      );
    }

    // The planted direction for the extra readers too: put the foreign entry in
    // the table that reader reads, so a plain `get` would answer it.
    for (const reader of EXTRA_READERS) {
      const table = SEGMENT_TABLE[reader.segment];
      const other = [...ROWS, DOM_RECT].find((row) => row.segment !== reader.segment) as Row;
      const foreign = minted.get(other.counter) as bigint;
      instance.tables[table].set(foreign, { planted: true });
      const expected = reader.refusal
        ? reader.refusal(foreign)
        : wrongSegment(foreign, reader.segment);
      assert.throws(
        () => reader.read(foreign),
        (error: Error) => error.message === expected,
        `MUT:segment-guard-outranks-table-content — ${reader.label} answered a PLANTED ` +
          `${other.counter} handle instead of refusing its segment`,
      );
    }
  });
});

test("MUT:segment-covers-every-counter — the segment table and the counter bag cannot drift", () => {
  const instance = createInstance();
  try {
    const segments = Object.keys(HANDLE_SEGMENTS).sort();
    const counters = Object.keys(instance.counters).sort();
    // One segment per counter, exactly: `CounterBag` declares every counter
    // this runtime owns (canvas included since #248 merged), so the two sets must
    // be the same size with no exemption at all.
    assert.equal(
      segments.length,
      counters.length,
      "MUT:segment-covers-every-counter — a counter has no segment (or a segment has no counter): " +
        `segments=${segments.join(",")} counters=${counters.join(",")}`,
    );
    assert.ok(
      segments.includes("canvas"),
      "MUT:segment-covers-every-counter — the canvas segment #248 needs is missing",
    );
    assert.ok(
      segments.includes("webgl"),
      "MUT:segment-covers-every-counter — the webgl segment the WebGL interface needs is missing",
    );
    // …and `COUNTER_NAMES` (the `globalThis.__next*` accessor list, a second list
    // only because a runtime loop cannot turn a type into identifiers) is exactly
    // the `__`-prefixed form of the bag's keys. This is the reconciliation that
    // keeps it from drifting, since the compiler cannot see it.
    assert.deepEqual(
      [...COUNTER_NAMES].sort(),
      counters.map((name) => "__" + name).sort(),
      "MUT:segment-covers-every-counter — COUNTER_NAMES and the instance's counter bag disagree",
    );
    assert.equal(
      new Set(Object.values(HANDLE_SEGMENTS).map(String)).size,
      segments.length,
      "MUT:segment-covers-every-counter — two tables share a segment value",
    );
    // Not just the COUNT and not just the set of values: each counter has to be
    // mapped to the very segment it mints in, read back off a real handle. A
    // counter pointed at the wrong row would keep both counts above correct.
    for (const [counter, segment] of Object.entries(COUNTER_SEGMENT_MAP)) {
      if (!(counter in instance.counters)) continue;
      assert.equal(
        instance.counters[counter],
        segmentBase(instance.seed, segment),
        `MUT:segment-covers-every-counter — ${counter} must start in the ${segment} segment`,
      );
      assert.equal(
        handleSegment(instance.counters[counter]),
        HANDLE_SEGMENTS[segment],
        `MUT:segment-covers-every-counter — ${counter}'s seed must land in ${segment}`,
      );
    }
    // Every counter this runtime mints from lands strictly below bit 31 …
    for (const [name, value] of Object.entries(HANDLE_SEGMENTS)) {
      // Two exemptions, both asserted instead of silently skipped: `canvas` IS
      // bit 31 (below), and `webgl` (17) is the first free slice above the bit-31-clean
      // band — safe because the element/node/canvas readers test the SLICE, not
      // the bit (`MUT:segment-canvas-arm-all-copies` + the webgl rows above).
      if (name === "canvas" || name === "webgl") continue;
      const top = (value + 1n) * TABLE_SEGMENT_STRIDE;
      assert.ok(
        top <= 1n << 31n,
        `MUT:segment-covers-every-counter — ${name} crosses bit 31 (issue #248 reserves it)`,
      );
    }
    assert.ok(
      HANDLE_SEGMENTS.webgl * TABLE_SEGMENT_STRIDE >= 1n << 31n,
      "MUT:segment-covers-every-counter — webgl must sit at or above bit 31 (17): the bit-31-clean band 0–15 is fully allocated",
    );
    // … and the canvas segment is EXACTLY bit 31, which is why the loop above
    // exempts it by name instead of the assertion being weakened for everyone.
    assert.equal(
      HANDLE_SEGMENTS.canvas * TABLE_SEGMENT_STRIDE,
      1n << 31n,
      "MUT:segment-covers-every-counter — the canvas segment must be bit 31 itself (#248)",
    );
  } finally {
    disposeInstance(instance);
  }
});

test("MUT:segment-element-direct-reads — an id-addressed op refuses a foreign handle and falls through", () => {
  // `drawQrcodeOnCanvasById` is the one `__elementHandles` read whose argument may
  // be a HANDLE or a numeric DOM id, so it cannot use the throwing guard: it
  // checks the segment and falls through to `document.getElementById` when the
  // number is not in the element slice. That non-throwing shape is exactly why it
  // needs its own pin — the foreign-handle matrix above cannot see it, because a
  // fall-through answers `false` where the throwing readers answer an error.
  // MUT:segment-element-direct-reads
  withFreshInstance((instance) => {
    // A canvas-shaped object with a working `getContext`, planted under a handle
    // from ANOTHER segment: without the guard this op reads it and returns true.
    const foreign = segmentBase(instance.seed, "nodeList") + 1n;
    let reached = 0;
    instance.tables.elementHandles.set(foreign, {
      width: 10,
      height: 10,
      getContext() {
        reached += 1;
        return { fillRect() {}, set fillStyle(_value: string) {} };
      },
    });

    const originalDocument = (globalThis as any).document;
    let fallbacks = 0;
    (globalThis as any).document = {
      getElementById() {
        fallbacks += 1;
        return null;
      },
    };
    try {
      const drew = platformHelpers_exports.drawQrcodeOnCanvasById(
        String(foreign),
        [[true]],
        1n,
        "#000000",
        "#ffffff",
      );
      assert.equal(drew, false, "MUT:segment-element-direct-reads — a foreign handle must not draw");
      assert.equal(reached, 0, "MUT:segment-element-direct-reads — the planted canvas must not be read");
      assert.equal(
        fallbacks,
        1,
        "MUT:segment-element-direct-reads — a foreign number must fall through to the DOM id arm",
      );
    } finally {
      (globalThis as any).document = originalDocument;
    }
  });
});

test("MUT:segment-canvas-seam — #248's canvas counter lands on bit 31 through the segment table", () => {
  // #248 merged first and this branch is rebased onto it: `nextCanvasContext` is a
  // real counter and its row in `COUNTER_SEGMENTS` (`canvas`) seeds it. The
  // arithmetic has to land on EXACTLY the value #248 writes by hand in its own
  // initialiser (`seed | CANVAS_CONTEXT_HANDLE_BIT`), or the segment table turns
  // that counter into a behavioural change. Both sides are computed for a range
  // of instance ids.
  // MUT:segment-canvas-seam
  const CANVAS_CONTEXT_HANDLE_BIT = 1n << 31n;
  for (const id of [1n, 2n, 7n, 42n, 4095n]) {
    const seed = id << 32n;
    assert.equal(
      segmentBase(seed, "canvas"),
      seed | CANVAS_CONTEXT_HANDLE_BIT,
      `MUT:segment-canvas-seam — segmentBase(seed,"canvas") must equal #248's seed | bit31 for id ${id}`,
    );
    // … and it really is reported as slice 16 by the same reader the guards use.
    assert.equal(
      handleSegment(segmentBase(seed, "canvas")),
      HANDLE_SEGMENTS.canvas,
      "MUT:segment-canvas-seam — a canvas handle must report segment 16",
    );
    assert.equal(HANDLE_SEGMENTS.canvas, 16n, "MUT:segment-canvas-seam — the canvas slice must stay 16");
  }

  // The dispose side: a counter in the canvas segment resets INTO the canvas
  // segment, not to the bare seed. The assertion is about the value
  // `dispose()` writes, which is this same `segmentBase` call (the live
  // counter itself is checked by `canvas-adapters.test.ts` on a disposed instance).
  const instance = createInstance();
  try {
    const canvasReset = segmentBase(instance.seed, "canvas");
    assert.notEqual(
      canvasReset,
      instance.seed,
      "MUT:segment-canvas-seam — the canvas counter must not reset to the bare seed",
    );
    assert.equal(
      handleSegment(canvasReset),
      HANDLE_SEGMENTS.canvas,
      "MUT:segment-canvas-seam — the canvas reset value must land back in slice 16",
    );
  } finally {
    disposeInstance(instance);
  }
});

test("MUT:segment-canvas-arm-all-copies — all four lookups answer a canvas handle with #248's sentence", () => {
  // #248 puts canvas draw-context handles in bit 31 and pins their refusal:
  // `Element handle N not found`. This branch added the segment guard to the same
  // four functions, so the ORDER of the two arms is a contract, not a detail:
  // bit 31 first (that message), segment guard second (its own message). With the
  // arms swapped or one copy missing, the same canvas number answers differently
  // depending on which function the guest reaches — and nothing else notices,
  // because bit-31 numbers are also "wrong segment" for the element slice.
  //
  // So this test feeds ONE number to all four copies and requires the exact two
  // sentences, per copy. MUT:segment-canvas-arm-all-copies
  withFreshInstance((instance) => {
    const canvas = instance.seed | (1n << 31n);
    const elementRefusal = `Element handle ${canvas} not found`;
    const nodeRefusal = `Node handle ${canvas} not found`;

    const calls: Array<[string, () => unknown, string]> = [
      ["globalThis.__lookupElement", () => globalThis.__lookupElement(canvas), elementRefusal],
      ["helpers.lookupElement (twin)", () => moduleLookupElement(canvas), elementRefusal],
      ["globalThis.__lookupNode", () => globalThis.__lookupNode(canvas), nodeRefusal],
      ["helpers.lookupNode (twin)", () => moduleLookupNode(canvas), nodeRefusal],
    ];
    for (const [label, call, expected] of calls) {
      assert.throws(
        call,
        (error: Error) => error.message === expected,
        `MUT:segment-canvas-arm-all-copies — ${label} must refuse a bit-31 handle as "${expected}"`,
      );
    }

    // And the number really is a foreign-segment number too, so "wrong segment"
    // would have been the ready-made wrong answer if the arms were swapped.
    assert.notEqual(
      handleSegment(canvas),
      HANDLE_SEGMENTS.element,
      "MUT:segment-canvas-arm-all-copies — the canvas number must not be in the element slice",
    );
  });
});

test("the document table has no counter of its own (reported, not invented)", () => {
  // `__documentHandles` is the one per-instance handle table with NO `__next*`
  // counter: nothing in this runtime mints a document handle, and the only
  // caller (`tairitsu-web`'s `mount_vnode_to_app`) passes the literal `0`,
  // which `nonElementParentNode.getElementById` answers with the page document.
  // Giving it a segment would have to cover `0n` — the element/node slice — so
  // it is recorded here as the deliberate exception instead.
  withFreshInstance((instance) => {
    assert.equal(
      Object.keys(instance.counters).some((name) => /document/i.test(name)),
      false,
      "a document counter appeared: give it a segment and delete this note",
    );
    // The table itself still has to exist for the delegate contract
    // (`installGlobalDelegates` defines `__documentHandles` on every instance).
    assert.ok(
      instance.tables.documentHandles instanceof Map,
      "the document table must still exist for the delegate contract",
    );
  });
});
