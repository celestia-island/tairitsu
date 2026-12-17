/**
 * Handle SEGMENTS: one slice of the handle number space per table (issue #249).
 *
 * Every per-instance counter used to start at the instance's `seed`
 * (`id << 32n`), so the FIRST element handle, the FIRST node-list handle, the
 * FIRST DOMRect handle … were all the same NUMBER: one fresh instance minted
 * `seed` ten times over. A handle is an opaque number to the guest, so
 * `__lookupElement(nodeListHandle)` answered the root element instead of
 * failing, and every reader that guessed the wrong table resolved to a live
 * object of another type.
 *
 * The fix is a segment per table. Counter #k starts at
 * `seed + k * TABLE_SEGMENT_STRIDE` instead of `seed`, so no two tables can
 * mint the same number, and a reader that calls `requireSegment` / `lookupIn`
 * refuses a number from another table's slice before it reads its table. The
 * guard is what makes the refusal structural: a foreign number is refused even
 * if the table happens to hold an entry under it, so "the table already has it"
 * can never be the reason a wrong-table read succeeds.
 *
 * "A reader that calls it" is exact, not a hedge: the guard is per call site, and
 * this file does not make every reader call it.
 *
 * Guarded today (each pinned in `test/handle-segments.test.ts`): the four
 * element/node lookups (`__lookupElement` / `__lookupNode` in `helpers.ts` and
 * both module twins), the CSS / node-list / media-query / mutation-record /
 * resize-observer / event / listener readers, `nonElementParentNode
 * .getElementById`, and the `__elementHandles` reads in `element.ts`,
 * `observers.ts` and `platformHelpers.ts` (those funnel through the
 * `elementOf` / `elementOfId` chokepoints).
 *
 * NOT guarded, deliberately, because they never consume a guest handle: the
 * reverse-index builders `elementReverse.ts` (it walks `__elementHandles` to
 * build the object → handle index) and `node.getParentElement` (it walks the
 * table to answer which handle names a node it already resolved). A reader
 * added without the guard is not covered by this module — the test matrix is
 * what notices, and only for the readers listed in it.
 *
 * TWO different refusals, deliberately:
 *   * wrong segment — `handle N is not a <table> handle (wrong segment)`, the
 *     guard's own message;
 *   * table miss    — the reader's existing `… handle N not found`.
 * A single message would make a pin unable to tell "the guard fired" from "the
 * table was empty", and deleting the guard would keep the suite green.
 *
 * Bit budget. `seed` is `id << 32n`, so an instance owns the low 32 bits.
 * This module takes bits 27–31 for the segment id (5 bits = 32 slices) and gives
 * each slice `2^27 = 134,217,728` numbers for its counter. Slices 0–9 (the ten
 * counters this runtime mints from) end at `10 * 2^27 = 1,342,177,280 < 2^31`,
 * so they never touch bit 31. Bit 31 is the canvas draw-context bit issue #248
 * introduced (`CANVAS_CONTEXT_HANDLE_BIT`, listed here as `canvas: 16n` so one
 * table of segments describes both changes). It is the HIGH BIT of the 5-bit
 * segment id, so EVERY id 16–31 sets it while only slice 16 is the canvas
 * segment itself; the 2^31 budget therefore holds for every segment EXCEPT
 * ids 16–31. See `test/handle-segments.test.ts`'s
 * `MUT:segment-covers-every-counter`, which asserts the exception explicitly
 * instead of excluding it silently.
 *
 * ALLOCATION TABLE (the registry for the slices this module does NOT own, and
 * for ids 17–31, which all set handle bit 31). The element/node and canvas
 * readers used to test that bit to recognise a canvas context, which is why
 * 17–31 were forbidden; they test the slice now, so the ids are allocable. The
 * npm mirror package (`packages/npm/celestia-tairitsu-web-glue`) was allocated
 * its own rows in the bit-31-clean band WHILE that bit test still stood (#251 /
 * #254): shared rows 10–14 and the mirror-private sub-segment 15:
 *
 *   0–9   runtime tables            `HANDLE_SEGMENTS` below
 *   10–14 mirror-local tables       NOT here; `MIRROR_SEGMENTS` in the mirror
 *   15    mirror-private tables     NOT here; `MIRROR_SEGMENTS.private` (#254),
 *                                   sub-sliced 2^18 per table by `privateTableBase`
 *   16    canvas / bit 31           `CANVAS_CONTEXT_HANDLE_BIT`
 *   17    webgl objects             `HANDLE_SEGMENTS.webgl` (the WebGL interface)
 *   18–31 free ids, BIT 31 SET      allocable the same way 17 was (see below)
 *
 * 15 was the last bit-31-clean id, so 17–31 are the only ids left. They all set
 * handle bit 31 — which is why they used to be forbidden: the element/node and
 * canvas readers tested THAT BIT to recognise a canvas context. They now test the
 * SLICE (`handleSegment(handle) === HANDLE_SEGMENTS.canvas` in `helpers.ts` /
 * `canvasShared.ts`), so a number minted in 17–31 is refused with the ordinary
 * wrong-segment sentence instead of being mistaken for a canvas context. A new
 * table takes 18, then 19, … — never a used id, and never below 16 (that band
 * is full). The mirror's
 * `packages/npm/celestia-tairitsu-web-glue/test/handle-segments.test.ts`
 * `MUT:mirror-segments-avoid-bit31` pins its own rows stay bit-31-clean.
 *
 * Overflow of one counter is a real, bounded failure mode and worth stating
 * exactly: a counter that mints its whole slice's worth of handles (134M) wraps
 * into the NEXT slice's numbers. The reader for the ORIGINAL table then refuses
 * those numbers as the wrong segment (loud), but the reader of the NEXT table
 * accepts them, because to it they ARE in-segment — it simply finds no entry
 * and answers its own miss. So the boundary turns a silent cross-table HIT into
 * a miss plus a wrong-segment refusal, not into a universal refusal. 134M
 * handles of one kind in one instance is the precondition; nothing here raises
 * or detects it.
 */

/** The slice of the number space one handle table mints its handles from. */
export const HANDLE_SEGMENTS = {
  /**
   * `__elementHandles` and the node/text/document tables, which share ONE
   * counter (`__nextHandle`). It is one slice because an Element is a Node and
   * `__lookupElement` / `__lookupNode` resolve across those tables on purpose
   * (`helpers.ts`): a node-first element keeps the number the node domain gave
   * it, so the two domains cannot be two slices without breaking that identity.
   */
  element: 0n,
  nodeList: 1n,
  mutationRecord: 2n,
  resizeObserverEntry: 3n,
  resizeObserverSize: 4n,
  /** `__domRectHandles`: a counter, a minting site, and (today) no reader. */
  domRect: 5n,
  cssStyleDeclaration: 6n,
  mediaQueryList: 7n,
  listener: 8n,
  event: 9n,
  /**
   * Slice 16 is bit 31, the slice #248's `CANVAS_CONTEXT_HANDLE_BIT` already
   * puts canvas draw-context handles in. Listed here — not as a counter this PR
   * mints — so the segment table is ONE description of the handle space and the
   * two changes cannot drift. #248 owns the counter (`nextCanvasContext`); this
   * entry is what its `COUNTER_SEGMENTS` row will resolve to after the rebase
   * (merge order: #248 first, then this PR rebased — see the PR body).
   */
  canvas: 16n,
  /**
   * `__webglObjectHandles` (`webglShared.ts`): WebGL contexts and the objects
   * they mint (shader / program / buffer / uniform location), one table for the
   * whole `webgl` interface. The first id above the bit-31-clean band THAT WAS
   * STILL FREE (16 is `canvas`); see the
   * allocation table above for why that is safe.
   */
  webgl: 17n,
} as const;

/** The names a segment can be referred to by. */
export type HandleSegmentName = keyof typeof HANDLE_SEGMENTS;

/**
 * Bits 27–31 of a handle carry its segment id. Kept as the single source of
 * the number below: `TABLE_SEGMENT_STRIDE` is `1n << SEGMENT_SHIFT`, so the two
 * cannot drift.
 */
const SEGMENT_SHIFT = 27n;

/** Five bits, i.e. the 32 slices that fit below `seed`'s own bit 32. */
const SEGMENT_MASK = 0x1fn;

/** How many numbers one segment spans. */
export const TABLE_SEGMENT_STRIDE: bigint = 1n << SEGMENT_SHIFT;

/**
 * The table name each segment's refusals use, article included so the message
 * reads as a sentence: `handle 134217729 is not a node-list handle (wrong
 * segment)`. The article lives HERE rather than in the template because English
 * articles are not derivable from a table name ("an element", "a node-list").
 */
const SEGMENT_LABEL: Record<HandleSegmentName, string> = {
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
};

/**
 * The first number a counter seeded from `seed` mints in `segment`.
 *
 * `segment` 0 is the bare seed, so the element/node slice is unchanged from
 * before this change.
 */
export function segmentBase(seed: bigint, segment: HandleSegmentName): bigint {
  return seed + HANDLE_SEGMENTS[segment] * TABLE_SEGMENT_STRIDE;
}

/**
 * The segment id a handle number was minted in.
 *
 * Seed-independent by construction: `seed` is `id << 32n`, and this reads bits
 * 27–31, which the id never reaches. A number that no table minted (a bare
 * `1n` from a fixture, say) reports segment 0 — the element/node slice — which
 * is why `__lookupElement` keeps accepting raw small numbers that tests plant
 * straight into the tables.
 */
export function handleSegment(handle: bigint): bigint {
  return (handle >> SEGMENT_SHIFT) & SEGMENT_MASK;
}

/**
 * Refuse a handle that was minted by another table.
 *
 * Throws its own message, never the reader's "not found": the two refusals
 * name different facts, and a pin that could not tell them apart would stay
 * green with the guard deleted (the table miss still fires).
 */
export function requireSegment(handle: bigint, segment: HandleSegmentName): void {
  if (handleSegment(handle) !== HANDLE_SEGMENTS[segment]) {
    throw new Error(
      `handle ${handle} is not ${SEGMENT_LABEL[segment]} handle (wrong segment)`,
    );
  }
}

/**
 * Read one entry of a per-instance handle table, refusing foreign segments.
 *
 * The segment check comes FIRST and the table read second, so a foreign number
 * is never looked up: `table.get(foreignHandle)` cannot be the path that
 * answers, even when the table holds an entry under that number.
 *
 * `undefined` means "the table has no entry for a handle from this segment" —
 * the caller keeps its own `… handle N not found` message (some readers answer
 * a default instead, which is their contract, not this helper's).
 */
export function lookupIn<T>(
  table: Map<bigint, T> | undefined,
  handle: bigint,
  segment: HandleSegmentName,
): T | undefined {
  requireSegment(handle, segment);
  return table?.get(handle);
}
