/**
 * The globalThis tables this package's ONE type-checked source file reads.
 *
 * Every other `src/glue-*.ts` carries `// @ts-nocheck` (the generated glue is
 * pervasively mismatched with its WIT signatures — `known-live-issues` L40);
 * `glue-node-list.ts` is hand-written and is checked, so the two globals it
 * reaches for are declared here instead of being left as implicit `any` (the
 * three TS7017 errors this package's `tsc --noEmit` used to report).
 *
 * The types are the DOM's, not `any`: `NodeList` is what
 * `node.get-child-nodes` / `parent-node.query-selector-all` store in that table
 * and what `node-list.item` walks, and `__storeNode` is the runtime's
 * store-or-reuse helper. Anything wider would have let the readers call members
 * the DOM does not have.
 */
export {};

declare global {
  var __nodeListHandles: Map<bigint, NodeList> | undefined;
  var __storeNode: (node: Node | null) => bigint | undefined;
}
