/**
 * The canvas draw-context table, and the one identity rule the whole canvas
 * host path shares.
 *
 * A canvas holds ONE rendering context per context type, and every `getContext`
 * call for a live type returns that same object. So `html-canvas-element`,
 * `canvas-rect` and `canvas-fill-stroke-styles` are three WIT interfaces over
 * ONE host object: `get-context` mints the handle, and `fill-rect` /
 * `clear-rect` / `set-fill-style` receive it back as their `self`.
 *
 * That multi-interface reach is why the context cannot ride
 * `__elementHandles`: 27 readers `get` that table DIRECTLY (`element.ts:17`,
 * `observers.ts:4`, and 25 in `platformHelpers.ts` — the count the
 * `27 readers` comment in `helpers.ts` carries) and would answer a
 * Element (`getBoundingClientRect` -> {0,0,0,0}, contenteditable ops -> a silent
 * no-op). A dedicated table keeps every element lookup honest and still resolves
 * across all three adapters.
 *
 * Per instance, like every other handle table (W4): a destroyed instance's
 * contexts stop resolving, and the counter is seeded from the instance id so two
 * instances never mint the same number for different objects.
 *
 * The counter lives in its OWN segment of the handle space (`HANDLE_SEGMENTS.canvas`,
 * the slice equal to `CANVAS_CONTEXT_HANDLE_BIT` — `instance.ts`). Every counter that starts at
 * `seed` mints the same number for its first object, so before the bit the
 * FIRST context handle was numerically the FIRST element handle: measured in
 * one fresh instance, `__lookupElement(contextHandle)` answered the root
 * element and `canvas-rect.fill-rect(rootElementHandle, …)` drove the canvas.
 * `lookupCanvasContext` also refuses a handle from the element segment, and
 * `__lookupElement` refuses one from this segment, so neither table can read
 * the other's numbers even if a counter reaches the boundary.
 *
 * Identity is kept in `__nodeIdentity` (object -> the ONE handle it has), this
 * runtime's reverse table for exactly this problem: the guest caches by the raw
 * number (`wit_platform.rs`'s `CanvasContext` is a `u64`), so a repeated
 * `get-context` that minted a fresh number would leave the guest unable to tell
 * two calls apart and would grow the forward table on every render.
 */

import { HANDLE_SEGMENTS, handleSegment } from "./handleSegments";

/**
 * The draw-context members this slice drives, spelled structurally.
 *
 * Deliberately NOT lib.dom's `CanvasRenderingContext2D`: three of these take or
 * return a `CanvasImageSource` / `CanvasGradient` / `CanvasPattern`, and the WIT
 * sides are opaque handles, so an intersection with lib.dom would demand
 * conversions that do not exist.
 */
export interface CanvasContext2D {
  strokeStyle: string;
  fillStyle: string;
  createLinearGradient(x0: number, y0: number, x1: number, y1: number): unknown;
  createRadialGradient(
    x0: number,
    y0: number,
    r0: number,
    x1: number,
    y1: number,
    r1: number,
  ): unknown;
  createConicGradient(startAngle: number, x: number, y: number): unknown;
  createPattern(image: unknown, repetition: string): unknown;
  clearRect(x: number, y: number, w: number, h: number): void;
  fillRect(x: number, y: number, w: number, h: number): void;
  strokeRect(x: number, y: number, w: number, h: number): void;
}

/**
 * Mint (or re-use) the handle for a canvas draw context.
 *
 * Re-use is the point: `fill-rect`, `clear-rect` and `set-fill-style` all name
 * the SAME context, so a second `get-context` must answer with the handle the
 * guest already holds rather than a number naming a second entry.
 */
export function storeCanvasContext(context: unknown): bigint {
  // The counter starts at this instance's `seed | CANVAS_CONTEXT_HANDLE_BIT`
  // (`instance.ts`), so every handle minted here carries the segment bit and
  // never equals an element/node handle number.
  const key = context as object;
  const known = globalThis.__nodeIdentity.get(key);
  // Re-use ONLY a handle from this table's own segment. `__nodeIdentity` is
  // shared with the node / text / element stores, so a context that was first
  // reached through one of those (planted, or a future adapter) already has an
  // ELEMENT-segment number: returning it would hand the guest a handle that
  // `lookupCanvasContext` then refuses by segment — get-context answering a
  // number no canvas op can resolve. MUT:canvas-identity-segment-reuse
  if (known !== undefined && handleSegment(known) === HANDLE_SEGMENTS.canvas) {
    // Re-register the forward entry: the identity table is a WeakMap, and a hit
    // whose forward entry was dropped would answer with a dead handle.
    globalThis.__canvasContextHandles.set(known, context);
    return known;
  }
  const handle = globalThis.__nextCanvasContext++;
  globalThis.__canvasContextHandles.set(handle, context);
  globalThis.__nodeIdentity.set(key, handle);
  return handle;
}

/**
 * Resolve a canvas context handle, throwing when it is not live in this instance.
 *
 * Loud on purpose: a handle that resolved to the wrong table would make a canvas
 * op read as an Element and silently do nothing. A handle from the element
 * segment (or from ANY other slice, bit 31 clear or set — `webgl` is 17) is refused
 * before the table is even read — that is the direction the shared `seed` used
 * to let through.
 */
export function lookupCanvasContext(handle: bigint): CanvasContext2D {
  if (handleSegment(handle) !== HANDLE_SEGMENTS.canvas) {
    // Its own message, distinct from the table miss below: the two refusals
    // name different facts (wrong segment vs no live entry), and a pin that
    // matches only "not found" could not tell the segment guard from the
    // table miss — deleting the guard left the whole suite green.
    throw new Error("handle " + handle + " is not a canvas context handle (wrong segment)");
  }
  const context = globalThis.__canvasContextHandles?.get(handle);
  if (context === undefined) {
    throw new Error("CanvasContext handle " + handle + " not found");
  }
  return context as CanvasContext2D;
}
