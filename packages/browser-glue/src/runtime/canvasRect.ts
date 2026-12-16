/**
 * `tairitsu-browser:full/canvas-rect` glue.
 *
 * The `self` is a canvas DRAW CONTEXT handle, not an element: the guest reaches
 * these ops from `CanvasContext` (`wit_platform.rs`'s `canvas_fill_rect` /
 * `canvas_clear_rect`, both called with the handle `get-context` returned).
 * `canvasShared.ts` owns that table and the identity rule behind it.
 *
 * Coverage: all three ops the WIT declares. There is nothing to leave out —
 * every one is a straight `CanvasRenderingContext2D` call with four `f64`s — so
 * the whole interface is wired and the op gate sees no allowance for it.
 */

import { lookupCanvasContext } from "./canvasShared";

export const canvasRect_exports = {
  clearRect(self: bigint, x: number, y: number, w: number, h: number) {
    lookupCanvasContext(self).clearRect(x, y, w, h);
  },
  fillRect(self: bigint, x: number, y: number, w: number, h: number) {
    lookupCanvasContext(self).fillRect(x, y, w, h);
  },
  strokeRect(self: bigint, x: number, y: number, w: number, h: number) {
    lookupCanvasContext(self).strokeRect(x, y, w, h);
  },
};
