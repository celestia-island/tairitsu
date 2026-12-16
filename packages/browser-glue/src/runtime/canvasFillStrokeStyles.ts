/**
 * `tairitsu-browser:full/canvas-fill-stroke-styles` glue.
 *
 * Four of the eight ops are wired and four throw `not-implemented`. The guest
 * drives ONE of the four today — `wit_platform.rs`'s `canvas_set_fill_style`
 * calls `set-fill-style` with the handle `get-context` returned. The other
 * three (`set-stroke-style` and the two getters) are the same string-valued
 * property and are wired with it. The gradients and the pattern are the
 * generative half of the interface, and this slice has no opaque handle table
 * for a `CanvasGradient` / `CanvasPattern` to cross on — the guest would receive
 * a number that resolves to nothing. They fail loudly instead of returning a
 * number that looks usable.
 *
 * `get-*-style` reads the context's current `strokeStyle` / `fillStyle` back
 * as the string it holds. The DOM property also accepts a `CanvasGradient` or
 * `CanvasPattern`, but no path in this slice can put one there — the four
 * creators above refuse — so what the getter reads is the string the matching
 * setter wrote.
 */

import { lookupCanvasContext } from "./canvasShared";

/** One refusal, so every unimplemented member names the same gap. */
function notImplemented(op: string): never {
  throw new Error(
    "not-implemented: canvas-fill-stroke-styles." +
      op +
      " has no host implementation yet (issue #237: the opaque CanvasGradient / " +
      "CanvasPattern handle tables are not wired)",
  );
}

export const canvasFillStrokeStyles_exports = {
  // -- wired ---------------------------------------------------------------
  getStrokeStyle(self: bigint): string {
    return lookupCanvasContext(self).strokeStyle;
  },
  setStrokeStyle(self: bigint, value: string) {
    lookupCanvasContext(self).strokeStyle = value;
  },
  getFillStyle(self: bigint): string {
    return lookupCanvasContext(self).fillStyle;
  },
  setFillStyle(self: bigint, value: string) {
    lookupCanvasContext(self).fillStyle = value;
  },

  // -- pinned gap (issue #237) ---------------------------------------------
  //
  // Declared parameter lists are spelled out IN FULL even though every one of
  // these throws: jco passes every declared argument positionally, so a
  // one-parameter stub would be recorded as dropping the rest, which is the
  // `event-target.remove-event-listener` defect one op over. `check_wit_arity.py`
  // compares these counts against the WIT and stays green on the full lists.
  createLinearGradient(
    _self: bigint,
    _x0: number,
    _y0: number,
    _x1: number,
    _y1: number,
  ): bigint {
    return notImplemented("create-linear-gradient");
  },
  createRadialGradient(
    _self: bigint,
    _x0: number,
    _y0: number,
    _r0: number,
    _x1: number,
    _y1: number,
    _r1: number,
  ): bigint {
    return notImplemented("create-radial-gradient");
  },
  createConicGradient(_self: bigint, _startAngle: number, _x: number, _y: number): bigint {
    return notImplemented("create-conic-gradient");
  },
  createPattern(_self: bigint, _image: bigint, _repetition: string): bigint | undefined {
    return notImplemented("create-pattern");
  },
};
