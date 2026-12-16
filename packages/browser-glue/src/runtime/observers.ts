
import { lookupIn } from "./handleSegments.ts";

export const observers_exports = {
  getBoundingClientRect(element: bigint) {
    // Segment-guarded read (issue #249): a node-list / event number used to
    // answer `{0,0,0,0}` here, which is indistinguishable from "no box".
    // MUT:segment-element-direct-reads
    const el = lookupIn(globalThis.__elementHandles, element, "element");
    if (!el) {
      return { x: 0, y: 0, width: 0, height: 0 };
    }
    const rect = el.getBoundingClientRect();
    return { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
  },
  observe(self: bigint, target: bigint, options: any) { // ts-escape-ok: retires with L40
    const observer = globalThis.__lookupElement(self);
    const el = globalThis.__lookupElement(target);
    if (observer && el) {
      observer.observe(el, options || { childList: true, subtree: true });
      // W4: reclaimed by dispose().
      globalThis.__TAIRITSU_CURRENT__().reclaimables.observers.add(observer);
    }
  },
};
