import { lookupIn } from "./handleSegments.ts";

/**
 * Resolve a resize-observer entry handle, refusing a foreign segment.
 *
 * Entry handles live in their OWN segment (issue #249). Every table used to
 * start its counter at the instance seed, so the first entry handle was also
 * the first element handle: `get-content-rect` on an ELEMENT minted a DOMRect
 * from `element.contentRect` (a box of zeros) instead of failing, and
 * `__lookupElement(entryHandle)` answered the root element.
 *
 * `undefined` stays this module's "no such entry" answer; the wrong-segment
 * refusal is a throw, so a pin can tell the guard from a table miss.
 */
function entryOf(self: bigint) {
  return lookupIn(globalThis.__resizeObserverEntryHandles, self, "resizeObserverEntry");
}

export const resizeObserverEntry_exports = {
  getTarget(self: bigint) {
    if (!globalThis.__resizeObserverEntryHandles) return 0n;
    const entry = entryOf(self);
    if (!entry) return 0n;
    return globalThis.__storeElement(entry.target);
  },
  getContentRect(self: bigint) {
    if (!globalThis.__resizeObserverEntryHandles) return 0n;
    const entry = entryOf(self);
    if (!entry) return 0n;
    const handle = globalThis.__nextDomRectHandle++;
    globalThis.__domRectHandles.set(handle, entry.contentRect);
    return handle;
  },
  getBorderBoxSize(self: bigint) {
    if (!globalThis.__resizeObserverEntryHandles) return [];
    const entry = entryOf(self);
    if (!entry) return [];
    return [...entry.borderBoxSize].map(function (size) {
      const handle = globalThis.__nextResizeObserverSizeHandle++;
      globalThis.__resizeObserverSizeHandles.set(handle, size);
      return handle;
    });
  },
  getContentBoxSize(self: bigint) {
    if (!globalThis.__resizeObserverEntryHandles) return [];
    const entry = entryOf(self);
    if (!entry) return [];
    return [...entry.contentBoxSize].map(function (size) {
      const handle = globalThis.__nextResizeObserverSizeHandle++;
      globalThis.__resizeObserverSizeHandles.set(handle, size);
      return handle;
    });
  },
};
