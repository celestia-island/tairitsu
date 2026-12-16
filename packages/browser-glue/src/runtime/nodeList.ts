// `node-list` — host side of the WIT interface of the same name.
//
// The list objects are minted by `node.get-child-nodes`, `parent-node
// .query-selector-all` and `mutation-record`'s node-list getters, and live in
// the per-instance `__nodeListHandles` table in their OWN segment
// (`handleSegments.ts`, issue #249). Before the segments every table started at
// the instance seed, so the FIRST node-list handle was numerically the FIRST
// element handle and `nodeList_exports.getLength(elementHandle)` answered a
// DOM Node's `.length` while `__lookupElement(nodeListHandle)` answered the
// root element. Both directions are refused here and in `helpers.ts`.

import { lookupIn } from "./handleSegments.ts";

/** Resolve a node-list handle, refusing a number minted by another table. */
function requireNodeList(self: bigint) {
  const list = lookupIn(globalThis.__nodeListHandles, self, "nodeList");
  if (!list) {
    // Distinct from the wrong-segment refusal above: this one means "this
    // segment's table has no such entry" (stale, disposed, or never minted).
    throw new Error("NodeList handle " + self + " not found");
  }
  return list;
}

export const nodeList_exports = {
  getLength(self: bigint) {
    return requireNodeList(self).length;
  },

  item(self: bigint, index: number) {
    const list = requireNodeList(self);
    const result = list.item(index);
    if (result === null) return undefined;
    return globalThis.__storeNode(result);
  },
};
