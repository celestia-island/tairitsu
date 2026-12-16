// `non-element-parent-node` — host side of the WIT interface of the same name.
//
// `__documentHandles` is the ONE handle table with no counter of its own:
// nothing in this runtime mints a document handle, and the only caller of
// `get-element-by-id` (`tairitsu-web`'s `mount_vnode_to_app`) passes the
// literal `0`, which this reader answers with the page's real `document`.
// So there is no counter to give it a segment and no minting site to move; the
// handles it accepts are element/node-slice numbers, so what it takes is a
// read-side segment check instead (below). This is this change's own reading of
// the table, not a claim borrowed from issue #249 — see the PR body's
// "Not done" section for the table-by-table list.
import { requireSegment } from "./handleSegments.ts";

export const nonElementParentNode_exports = {
  getElementById(self: bigint, elementId: string) {
    // A DOCUMENT handle is an element/node-slice handle (nothing here mints a
    // document number — see the header), and the segment guard is the only thing
    // that stops a node-list / event number from silently answering as "no such
    // document" and falling through to the page document.
    // `0n` is in the element slice, so the literal-`0` caller keeps working.
    // MUT:segment-element-direct-reads
    requireSegment(self, "element");
    const doc = globalThis.__documentHandles.get(self) || document;
    const el = doc.getElementById(elementId);
    return globalThis.__storeElement(el);
  },
};
