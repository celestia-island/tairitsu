/**
 * Handle SEGMENTS for the npm mirror glue (issue #251, following #249 / #250).
 *
 * `packages/browser-glue` gained per-table handle segments in #250: every counter
 * starts in its own slice of the handle number space and every reader refuses a
 * number another table minted. This package is the pre-compiled CDN mirror of
 * that glue and carries its OWN copies of those readers (`src/glue-*.ts`) plus
 * its own counters — so before this file the mirror had none of it, and
 * `globalThis.__elementHandles.get(x)` answered "whatever is in that slot" for a
 * number some other table minted (issue #251).
 *
 * The two packages read the SAME `globalThis.__elementHandles` / `__eventHandles`
 * / … tables, so the segments cannot be two tables that merely agree today: a
 * mirror slice that disagreed with the runtime slice would make one surface
 * answer what the other refuses. This module therefore IMPORTS the segment
 * table from the runtime (`handleSegments.ts`, zero-dependency; esbuild inlines
 * it into each `dist/<domain>/index.js`) instead of copying it, so the two
 * cannot drift at all. `test/handle-segments.test.mjs` pins the identity of the
 * table object, not just the numbers.
 *
 * The mirror's seed is `0n`, not `id << 32n`: this package has no per-instance
 * runtime (its tables are plain `globalThis` Maps shared by the page), so there
 * is one handle space and the per-table offset is the whole story.
 *
 * TWO different refusals, deliberately, exactly as in the runtime:
 *   * wrong segment — `handle N is not a <table> handle (wrong segment)`, this
 *     module's own message;
 *   * table miss    — each reader's existing "not found" message or default
 *     return, unchanged.
 * A single message would make a pin unable to tell "the guard fired" from "the
 * table was empty", and deleting the guard would leave the suite green.
 */

import {
  HANDLE_SEGMENTS,
  TABLE_SEGMENT_STRIDE,
  handleSegment,
  type HandleSegmentName,
} from "../../../browser-glue/src/runtime/handleSegments.ts";

export { TABLE_SEGMENT_STRIDE, handleSegment, HANDLE_SEGMENTS };
export type { HandleSegmentName };

/**
 * The segment id has FIVE bits of the handle (27–31), and bit 31 of that field is
 * the same bit as #248's `CANVAS_CONTEXT_HANDLE_BIT`. So the ids 16–31 are not
 * free: every one of them sets handle bit 31, and the runtime tests THAT BIT, not
 * the whole slice, to decide a number is a canvas context
 * (`helpers.ts` `__lookupElement` / `__lookupNode`, `canvasShared.ts:109`).
 * A mirror row up there would be answered as canvas — falling past the runtime's
 * wrong-segment guard into a "not found" — which is exactly the confusion the
 * guard exists to remove. Measured: `segmentBase(0n, seg) & CANVAS_CONTEXT_HANDLE_BIT`
 * is non-zero for every id from 16 to 31.
 *
 * The free range is therefore 10–15: above the runtime's ten counters (0–9) and
 * below `canvas` (16). `test/handle-segments.test.mjs` pins that this whole table
 * stays bit-31-clean, so a future row added at 16+ reds the suite.
 *
 * The keys are deliberately NOT the runtime's names (`canvasCtx`, not `canvas`;
 * `mql`, not `mediaQueryList`): these are DIFFERENT globalThis tables than the
 * runtime's `__canvasContextHandles` / `__mediaQueryListHandles`, and #249's
 * invariant is one slice per TABLE, so two tables must not mint the same numbers
 * even when they hold the same kind of object. A mirror-minted handle is refused
 * by every runtime reader as the wrong segment, and those two tables' handles are
 * refused here.
 */
export const MIRROR_SEGMENTS = {
  /** `__canvasCtxHandles`: 2D contexts from `html-canvas-element.get-context`. */
  canvasCtx: 10n,
  /** `__mqlHandles`: `window.matchMedia` results for `media-query-list`. */
  mql: 11n,
  /** `__fileListHandles`: `HTMLInputElement.files`, minted by `getFiles`. */
  fileList: 12n,
  /**
   * `__validityStateHandles`: `HTMLInputElement.validity`, minted by
   * `getValidity`. Kept OUT of the element slice on purpose — the WIT
   * `get-validity` contract flattens a nullable ValidityState to `u64` and uses
   * `0n` (an element-slice number) for "none", so a real handle must not be a
   * number an element could also be named by.
   */
  validityState: 13n,
  /**
   * `__wsConns`: sockets from `platform-helpers.connect-web-socket`. The runtime
   * keeps a socket in `__elementHandles` (`__storeElement`), so this table is
   * THIS package's own and gets a slice of its own rather than joining the
   * element slice — the same `u64` is handed to the guest either way, and a
   * runtime element reader must refuse it.
   *
    * Nothing in this package reads `__wsConns` back (grep: one `.set`, no `.get`),
    * so there is no READER guard site for it; the row exists so the numbers it
    * MINTS cannot collide with a table that has one.
    */
  webSocket: 14n,
  /**
   * The 398 module-private tables of the 20 `glue-*.ts` files that import
   * nothing else (`let _nextX = 1n` + `const _xhandles = new Map()`): ONE
   * segment, sub-sliced per table by `privateTableBase` (issue #254). Before
   * this row every one of those counters started at `1n` — which is also the
   * page's first element handle on this surface (seed `0n`, segment 0), so a
   * private number was answered by every element reader AND by every other
   * private table that had an entry under it.
   *
   * One segment for 398 tables is not a choice: the id is five bits, 17–31
   * set the canvas bit, and 0–14 were taken. See `privateTableBase` below.
   */
  private: 15n,
} as const;

/** The names a segment can be referred to by: the runtime's plus this one's. */
export type MirrorSegmentName = keyof typeof MIRROR_SEGMENTS;
export type SegmentName = HandleSegmentName | MirrorSegmentName;

/**
 * The one segment table this package resolves through: the runtime's rows plus
 * the local ones. Spread, not a copy — a runtime row IS this package's row.
 */
export const SEGMENTS: Record<SegmentName, bigint> = {
  ...HANDLE_SEGMENTS,
  ...MIRROR_SEGMENTS,
} as Record<SegmentName, bigint>;

/**
 * The table name each segment's refusals use, article included so the message
 * reads as a sentence: `handle 134217729 is not a node-list handle (wrong
 * segment)`.
 *
 * The runtime rows repeat the article table in `handleSegments.ts` because that
 * table is not exported. The repetition is pinned, not trusted:
 * `test/handle-segments.test.mjs` feeds one foreign number to the runtime's own
 * `requireSegment` and to this one, per row, and requires the two messages to be
 * EQUAL, so a reworded article on either side reds the suite instead of letting
 * the two surfaces answer the same number differently.
 */
const SEGMENT_LABEL: Record<SegmentName, string> = {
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
  private: "a module-private-table",
};

/**
 * The first number a counter seeded from `seed` mints in `segment`.
 *
 * Same signature and same arithmetic as the runtime's `segmentBase`, over the
 * combined table — this package always passes `0n`. The test pins every runtime
 * row to the runtime function's own answer, so the two surfaces compute one
 * number space.
 */
export function segmentBase(seed: bigint, segment: SegmentName): bigint {
  return seed + SEGMENTS[segment] * TABLE_SEGMENT_STRIDE;
}

/**
 * Refuse a handle that was minted by another table.
 *
 * Throws its own message, never a reader's "not found": the two refusals name
 * different facts, and a pin that could not tell them apart would stay green
 * with the guard deleted (the table miss still fires).
 */
export function requireSegment(handle: bigint, segment: SegmentName): void {
  if (handleSegment(handle) !== SEGMENTS[segment]) {
    throw new Error(
      `handle ${handle} is not ${SEGMENT_LABEL[segment]} handle (wrong segment)`,
    );
  }
}

/**
 * Read one entry of a handle table, refusing foreign segments.
 *
 * The segment check comes FIRST and the table read second, so a foreign number
 * is never looked up: `table.get(foreignHandle)` cannot be the path that
 * answers, even when the table holds an entry under that number.
 *
 * `undefined` means "no entry for a handle from this segment" — the caller keeps
 * its own default return or "not found" message.
 */
export function lookupIn<T>(
  table: Map<bigint, T> | undefined,
  handle: bigint,
  segment: SegmentName,
): T | undefined {
  requireSegment(handle, segment);
  return table?.get(handle);
}

/**
 * Sub-slices of the `private` segment — one per module-private table.
 *
 * WHY sub-slices. The segment id is five bits (27–31) and every id 16–31 sets
 * the canvas bit, so sixteen ids are allocatable: the runtime took 0–9, the
 * mirror's shared rows took 10–14, and `private` took 15. That is ONE segment
 * for 398 private tables, so "one slice per table" (the literal ask of #254)
 * cannot be had in the segment field. What the field cannot separate, the
 * counter's own 2^27 numbers can: each table takes a contiguous
 * `PRIVATE_TABLE_STRIDE`-wide sub-slice of segment 15, named by the same
 * `base + index * stride` arithmetic as `segmentBase`.
 *
 * What this buys, and what it does not. A number from another private table is
 * in THIS table's segment but outside its sub-slice, so the reader's `.get`
 * finds nothing and answers its own miss (`X handle N not found`, `Unknown
 * request ID N`, `null`) — where before it found the other table's object.
 * The private readers carry NO segment guard (they are the generated
 * `@ts-nocheck` glue, ledger L40), so this is a number-space fact, not a
 * structural refusal: a PLANTED entry under a foreign sub-slice would still
 * be answered. Every SHARED reader (runtime and mirror) refuses a private
 * number with its own wrong-segment sentence, because none of them owns
 * segment 15.
 *
 * Overflow, stated exactly as the runtime states its own: a table that mints
 * its whole sub-slice (262,144 handles of one kind on one page) wraps into the
 * NEXT table's sub-slice, and that table answers its own entries for the
 * overflow numbers. The runtime's budget is 2^27 per slice; this one is 2^18,
 * and nothing here raises or detects the wrap.
 *
 * Allocation: 512 sub-slices (2^27 / 2^18); 398 are assigned in `src/glue-*.ts`
 * file-name order and then declaration order. These files have no regeneration
 * channel in this repo: no script under `scripts/` writes this package's
 * `src/` (`generate_browser_glue.py` writes the runtime's
 * `packages/browser-glue/src/glue/*.ts`, a different tree), whatever their
 * `Generated by` header says. So a hand edit back to `1n` is what the
 * `MUT:private-table-source-shape` pin in this package's handle-segments test
 * is for.
 */
const PRIVATE_TABLE_SHIFT = 18n;

/** Numbers per private table: `2^18 = 262,144`. */
export const PRIVATE_TABLE_STRIDE: bigint = 1n << PRIVATE_TABLE_SHIFT;

/** Private tables that fit in the `private` segment: `2^27 / 2^18 = 512`. */
export const PRIVATE_TABLE_COUNT: bigint = TABLE_SEGMENT_STRIDE / PRIVATE_TABLE_STRIDE;

/**
 * The first number private table `index` mints.
 *
 * Runs at module load of every glue file (it is the counter's initialiser), so
 * an index outside `0..PRIVATE_TABLE_COUNT - 1` fails the whole domain bundle
 * loudly instead of minting into bit 31 or into a neighbour's sub-slice.
 */
export function privateTableBase(index: number | bigint): bigint {
  const i = BigInt(index);
  if (i < 0n || i >= PRIVATE_TABLE_COUNT) {
    throw new Error(
      `private table index ${i} is outside the private segment's 0..${PRIVATE_TABLE_COUNT - 1n} sub-slices`,
    );
  }
  return segmentBase(0n, "private") + i * PRIVATE_TABLE_STRIDE;
}
