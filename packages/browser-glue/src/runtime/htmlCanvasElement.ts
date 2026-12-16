/**
 * `tairitsu-browser:full/html-canvas-element` glue.
 *
 * Load-bearing: `tairitsu-web` reaches the whole canvas path through this
 * interface (`wit_platform.rs`, `CanvasOps::get_canvas_context` ->
 * `html_canvas_element::get_context`), so a component that draws a QR code or
 * any canvas surface imports it unconditionally. Until this module existed the
 * registry wired none of it, so instantiation failed before any canvas op ran.
 *
 * Handles are `HTMLCanvasElement` entries in the shared `__elementHandles` table
 * (see `document.ts` / `helpers.ts`), exactly like every other element interface
 * in this directory — the same table `document.create-element` writes, so a
 * canvas reached from the vdom and one returned by `query-selector` are the
 * SAME handle.
 *
 * Coverage: six of the eight declared ops. Two are pinned gaps (issue #237),
 * and both are exported all the same — the WIT declares them, so jco resolves
 * them at instantiate — but they throw `not-implemented: … #237`:
 *
 *   * `transfer-control-to-offscreen` returns an `OffscreenCanvas`, a handle
 *     type this runtime has no table for;
 *   * `to-blob` takes a guest callback id and the composed world declares no
 *     canvas blob-callback export to answer it through.
 *
 * Each throws rather than handing the guest a number that resolves to nothing.
 */

import { storeCanvasContext } from "./canvasShared";

/** The host-side element behind an `html-canvas-element-handle`. */
function canvasOf(self: bigint): HTMLCanvasElement {
  return globalThis.__lookupElement(self) as HTMLCanvasElement;
}

/**
 * The ONE context id this host can serve.
 *
 * Only `2d` maps onto a host object that `canvas-rect` and
 * `canvas-fill-stroke-styles` can drive — every other type (`webgl`,
 * `webgl2`, `bitmaprenderer`) is a different mixin set with no `fillRect`, so
 * storing one would hand the two other adapters an object whose methods do not
 * exist. Those answer `none`, not a handle.
 *
 * Case is folded because `getContext` is case-SENSITIVE: the guest passes
 * `context_type` through from `CanvasOps` (a `&str` this repo does not
 * hard-code), and `"2D"` would otherwise come back as a silent `none` — a canvas
 * that draws nothing and reports no error anywhere.
 */
function normaliseContextId(contextId: string): "2d" | null {
  const id = String(contextId).trim().toLowerCase();
  return id === "2d" ? "2d" : null;
}

export const htmlCanvasElement_exports = {
  // -- dimensions ----------------------------------------------------------
  getWidth(self: bigint): number {
    return canvasOf(self).width;
  },
  setWidth(self: bigint, value: number) {
    canvasOf(self).width = value;
  },
  getHeight(self: bigint): number {
    return canvasOf(self).height;
  },
  setHeight(self: bigint, value: number) {
    canvasOf(self).height = value;
  },

  // -- rendering context ---------------------------------------------------
  /**
   * `getContext(contextId, options)` — the entry point of the canvas host path.
   *
   * The handle it mints is a CANVAS CONTEXT, and `canvas-rect` /
   * `canvas-fill-stroke-styles` take it as their `self`; `canvasShared.ts` owns
   * that table.
   *
   * `options` is declared `option<string>` and is forwarded to nothing: the DOM
   * takes a ContextAttributes object, and a string has no faithful mapping onto
   * it (the guest passes `None` today). It is not dropped silently — a non-empty
   * options string is refused below, because a canvas created with the wrong
   * attributes is a wrong value, not a best effort.
   *
   * An unsupported id answers `none`, which is what the DOM does — it does not
   * throw and it does not mint a handle.
   */
  getContext(self: bigint, contextId: string, options: string | undefined): bigint | undefined {
    // A ContextAttributes object cannot be built from a string, and a canvas
    // created with the wrong attributes is a wrong VALUE — refuse it, do not
    // quietly ignore it. `undefined` (the `none` the guest passes today) is the
    // default-attributes path.
    if (options !== undefined && options !== "") {
      throw new Error(
        "not-implemented: html-canvas-element.get-context cannot map options " +
          JSON.stringify(options) +
          " onto DOM ContextAttributes yet (issue #237: the WIT models options as a string)",
      );
    }
    const id = normaliseContextId(contextId);
    if (id === null) return undefined;
    const context = canvasOf(self).getContext(id);
    if (!context) return undefined;
    return storeCanvasContext(context);
  },

  // -- serialisation -------------------------------------------------------
  /**
   * `toDataURL(type, quality)`.
   *
   * `quality` is declared `option<string>` but the DOM takes a number: the value
   * crosses as text and is parsed, so a caller passing `"0.9"` gets 0.9 and a
   * caller passing none gets the browser default (`NaN` is ignored by the DOM
   * for the same reason `undefined` is).
   */
  toDataUrl(self: bigint, type: string | undefined, quality: string | undefined): string {
    const parsed = quality === undefined || quality === "" ? undefined : Number(quality);
    return canvasOf(self).toDataURL(type ?? undefined, parsed);
  },

  /**
   * `toBlob(callback, type, quality)`.
   *
   * `callback` is an opaque guest id, and this slice has no `blob-callbacks`
   * world export to answer it through (no WIT interface declares one — the
   * composed world has no canvas callback block at all). Dropping the callback
   * silently would be the defect this repo keeps finding, so the op refuses.
   */
  toBlob(
    _self: bigint,
    _callback: bigint,
    _type: string | undefined,
    _quality: string | undefined,
  ): void {
    throw new Error(
      "not-implemented: html-canvas-element.to-blob has no host implementation yet " +
        "(issue #237: the world declares no canvas blob-callback export to answer the " +
        "guest id through)",
    );
  },

  // -- pinned gap (issue #237) ---------------------------------------------
  transferControlToOffscreen(_self: bigint): bigint {
    throw new Error(
      "not-implemented: html-canvas-element.transfer-control-to-offscreen has no host " +
        "implementation yet (issue #237: OffscreenCanvas is a handle type this runtime " +
        "has no table for)",
    );
  },
};
