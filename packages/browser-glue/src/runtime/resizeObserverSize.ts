import { lookupIn } from "./handleSegments.ts";

/**
 * Resolve a resize-observer SIZE handle, refusing a foreign segment.
 *
 * Size handles are minted by `resizeObserverEntry.getBorderBoxSize` /
 * `getContentBoxSize` into their OWN segment (issue #249). Before the segments
 * the first size handle equalled the first element handle, so
 * `get-inline-size` on an element read `element.inlineSize` (undefined → 0) and
 * the mismatch was invisible.
 */
function sizeOf(self: bigint) {
  return lookupIn(globalThis.__resizeObserverSizeHandles, self, "resizeObserverSize");
}

export const resizeObserverSize_exports = {
  getInlineSize(self: bigint) {
    if (!globalThis.__resizeObserverSizeHandles) return 0;
    const size = sizeOf(self);
    return size ? size.inlineSize : 0;
  },
  getBlockSize(self: bigint) {
    if (!globalThis.__resizeObserverSizeHandles) return 0;
    const size = sizeOf(self);
    return size ? size.blockSize : 0;
  },
};
