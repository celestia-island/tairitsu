/**
 * Node identity: one DOM node object, one handle, for the life of the instance.
 *
 * Every behaviour claim in this file carries a mutation id, and the PR's
 * mutation table carries the same ids with the verdict each one produced:
 * MUT:identity-node-handle-stable, MUT:identity-element-domain-shares-table,
 * MUT:identity-table-bounded, MUT:identity-handles-still-resolve,
 * MUT:identity-text-store-reuses, MUT:identity-guard-removed,
 * MUT:identity-both-copies-agree, MUT:identity-survives-detach,
 * MUT:identity-element-not-registered, MUT:identity-null-never-stored,
 * MUT:identity-dropped-with-instance.
 *
 * The twelve `MUT:identity-…` ids below split into two kinds worth naming:
 * the ARTIFACT pins (the `globalThis` copies, which is what `dist/runtime.js`
 * calls) and the SOURCE-SYMMETRY pins on the module-export twins, which esbuild
 * tree-shakes out of the bundle (evidence: the built `dist/runtime.js` carries
 * `globalThis.__storeElement = function` once and `function storeElement(` zero
 * times). The twins are still pinned, because a future bundler that keeps them
 * must not ship a second, divergent contract.
 *
 * Both defects this file pins were measured in a real browser by the A1 probe
 * (`.agents` report `ui-stack-restructure-20261211/A1-PROBE.md` §3); #220 landed
 * the other five (D1–D3, D8) and recorded these two as residuals:
 *
 *   D4 / #214 — one 1000-row text update costs 8104 glue calls, and the walk
 *               behind it minted ~2000 handles that no handle table could ever
 *               hit again;
 *   D5 / #215 — the guest's listener de-dup (`wit_platform.rs`,
 *               `ELEMENT_LISTENERS` keyed by the RAW handle) never matched a key
 *               across re-renders, so `remove_event_listener` never ran and
 *               listeners piled up until the main thread livelocked.
 *
 * (The ids above anchor this paragraph too: the reverse table below is what
 * MUT:identity-node-handle-stable removes, and MUT:identity-table-bounded counts.)
 *
 * Root cause, both: `helpers.ts`'s `__storeNode` was a handle→node table with
 * no reverse table, so the same DOM node answered with a fresh handle every
 * time a walk reached it (`node-list.item`, `node.get-first-child`, the
 * mutation/resize bridges). The fix is `__nodeIdentity`: a per-instance
 * `WeakMap` from the node OBJECT to the one handle it has.
 *
 * Every test below is a named control for one property of that table, and each
 * negative control the PR reports is a mutation of this file's subject
 * (`src/runtime/helpers.ts`), run against these tests. Run with:
 *
 *   node --experimental-strip-types --test test/node-identity.test.ts
 *
 * The runtime sources are imported for real, not reconstructed: `helpers.ts`
 * installs the tables (both of its copies — see the "both copies" test below),
 * `node.ts` and `nodeList.ts` are the two walk entry points, and the lookups
 * under test are the ones the emitted glue modules call.
 */

import assert from "node:assert/strict";
import { register } from "node:module";
import test from "node:test";

// The runtime sources use bundler-style extensionless imports, so the resolver
// needs the same hook the other suites register before anything is imported.
register("./ts-resolve-hook.ts", import.meta.url);

// Both copies of the store/lookup contract: the module-exports below and the
// `globalThis.__*` install the emitted glue modules call.
const {
  lookupElement: moduleLookupElement,
  lookupNode: moduleLookupNode,
  storeElement: moduleStoreElement,
  storeNode: moduleStoreNode,
  storeText: moduleStoreText,
} = await import("../src/runtime/helpers.ts");

const { node_exports } = await import("../src/runtime/node.ts");
const { element_exports } = await import("../src/runtime/element.ts");
const { nodeList_exports } = await import("../src/runtime/nodeList.ts");
const { createInstance, disposeInstance, setCurrentInstance, withInstance } = await import(
  "../src/runtime/instance.ts"
);

/** The shape both walk adapters need from a DOM node. */
interface FakeNode {
  nodeType: number;
  nodeName: string;
  tagName?: string;
  childNodes: { length: number; item(index: number): FakeNode | null };
  firstChild: FakeNode | null;
  parentElement: FakeNode | null;
  parentNode: FakeNode | null;
}

/** A fake DOM node. `childNodes.item` is the only accessor `nodeList.item` uses. */
function makeNode(nodeType: number, name: string, children: FakeNode[] = []): FakeNode {
  return {
    nodeType,
    nodeName: name,
    tagName: nodeType === 1 ? name : undefined,
    childNodes: {
      length: children.length,
      item: (index: number) => children[index] ?? null,
    },
    firstChild: children[0] ?? null,
    parentElement: null,
    parentNode: null,
  };
}

function makeText(data: string): FakeNode {
  return makeNode(3, "#text", []);
}

/**
 * A fixed tree: `root` (DIV) > `a`, `b` (both SPAN, same tag) > one text child
 * each. Five DISTINCT nodes, and the same-tag siblings are what the "keyed by
 * the object, not by tag" control turns on.
 */
function makeTree() {
  const textA = makeText("a");
  const textB = makeText("b");
  const a = makeNode(1, "SPAN", [textA]);
  const b = makeNode(1, "SPAN", [textB]);
  const root = makeNode(1, "DIV", [a, b]);
  return { root, a, b, textA, textB };
}

/** A fake element with the live child-list operations the DOM provides. */
function makeMutableElement(name: string) {
  const children: FakeNode[] = [];
  const element = {
    nodeType: 1,
    nodeName: name,
    tagName: name,
    parentNode: null as FakeNode | null,
    get childNodes() {
      return { length: children.length, item: (index: number) => children[index] ?? null };
    },
    get firstChild() {
      return children[0] ?? null;
    },
    get parentElement() {
      const parent = element.parentNode;
      return parent && parent.nodeType === 1 ? parent : null;
    },
    getBoundingClientRect() {
      return { x: 5, y: 7, width: 11, height: 13 };
    },
    appendChildNode(node: FakeNode) {
      children.push(node);
      node.parentNode = element as unknown as FakeNode;
      return node;
    },
    removeChild(node: FakeNode) {
      const index = children.indexOf(node);
      if (index < 0) throw new Error("removeChild: not a child");
      children.splice(index, 1);
      node.parentNode = null;
      return node;
    },
    insertBefore(node: FakeNode, reference: FakeNode | null) {
      const index = reference === null ? children.length : children.indexOf(reference);
      if (index < 0) throw new Error("insertBefore: reference is not a child");
      children.splice(index, 0, node);
      node.parentNode = element as unknown as FakeNode;
      return node;
    },
  };
  return element;
}

/** Walk every node of the tree once, through the REAL adapters. */
function walkTree(rootHandle: bigint): bigint[] {
  const handles: bigint[] = [rootHandle];
  const list = node_exports.getChildNodes(rootHandle);
  const length = nodeList_exports.getLength(list);
  for (let index = 0; index < length; index += 1) {
    const child = nodeList_exports.item(list, index);
    assert.equal(typeof child, "bigint", "node-list.item must answer a node handle");
    handles.push(child as bigint);
    const inner = node_exports.getChildNodes(child as bigint);
    for (let innerIndex = 0; innerIndex < nodeList_exports.getLength(inner); innerIndex += 1) {
      handles.push(nodeList_exports.item(inner, innerIndex) as bigint);
    }
  }
  return handles;
}

// ---------------------------------------------------------------------------
// 1 — identity: the same DOM node answers the same handle, every time
// MUT:identity-node-handle-stable anchors every assertion in this block.
// ---------------------------------------------------------------------------
test("MUT:identity-node-handle-stable — one node object, one handle across every walk", () => {
  const { root, a, b, textA } = makeTree();
  const rootHandle = globalThis.__storeNode(root) as bigint;
  assert.equal(typeof rootHandle, "bigint", "the root must be stored as a node");

  const list = node_exports.getChildNodes(rootHandle);

  // (1) The same child, addressed by index twice: same bigint. This is the
  // walk `tairitsu-web`'s patch path repeats per re-render (`get_child_at` ->
  // `getChildNodes` + `item`), so it is the D4/D5 hammer.
  const first = nodeList_exports.item(list, 0) as bigint;
  const firstAgain = nodeList_exports.item(list, 0) as bigint;
  assert.equal(
    first,
    firstAgain,
    "MUT:identity-node-handle-stable — node-list.item must answer the same handle for the same node",
  );

  // (2) Two different adapters, same node: `node.get-first-child` and
  // `node-list.item(…, 0)` are both how a walker reaches child 0.
  const viaNode = node_exports.getFirstChild(rootHandle) as bigint;
  assert.equal(
    viaNode,
    first,
    "MUT:identity-node-handle-stable — node.get-first-child and node-list.item must agree on the handle",
  );

  // (3) Identity is per OBJECT, not per tag: the two SPAN siblings keep two
  // handles. MUT:identity-node-handle-stable (keyed by `nodeName`) collapses
  // them to one number.
  const second = nodeList_exports.item(list, 1) as bigint;
  assert.notEqual(
    second,
    first,
    "MUT:identity-node-handle-stable — two distinct nodes with the same tag must keep two handles",
  );
  assert.equal(globalThis.__lookupNode(first), a);
  assert.equal(globalThis.__lookupNode(second), b);

  // (4) Nested walks agree too, including for a TEXT child.
  const innerList = node_exports.getChildNodes(first);
  const textHandle = nodeList_exports.item(innerList, 0) as bigint;
  const textAgain = nodeList_exports.item(node_exports.getChildNodes(first), 0) as bigint;
  assert.equal(textHandle, textAgain, "a text child keeps its handle across walks");
  assert.equal(globalThis.__lookupNode(textHandle), textA);

  // (5) A node re-fetched through a DIFFERENT child list is still the same
  // object, so it keeps its handle. The real `removeChild` -> `insertBefore`
  // round trip through these same adapters is driven by
  // MUT:identity-survives-detach below.
  root.childNodes = {
    length: 2,
    item: (index: number) => (index === 0 ? (b as FakeNode) : index === 1 ? (a as FakeNode) : null),
  };
  const reordered = node_exports.getChildNodes(rootHandle);
  assert.equal(
    nodeList_exports.item(reordered, 1),
    first,
    "MUT:identity-node-handle-stable — a re-fetched node must keep its handle",
  );

  // (6) null is not a node: no identity, no handle — and, in particular, no
  // reuse of some shared "null handle". Preserved as-is: WIT `option<u64>`
  // carriers (`get-previous-sibling`) spell none as `undefined`.
  const sizeBefore = globalThis.__nodeHandles.size;
  const nextBefore = globalThis.__nextHandle;
  assert.equal(globalThis.__storeNode(null), undefined, "null must mint no handle");
  assert.equal(globalThis.__storeNode(null), undefined, "null must mint no handle, every time");
  assert.equal(globalThis.__storeNode(undefined), undefined, "undefined must mint no handle");
  assert.equal(
    globalThis.__nodeHandles.size,
    sizeBefore,
    "MUT:identity-null-never-stored — null must not enter the handle table",
  );
  assert.equal(globalThis.__nextHandle, nextBefore, "null must not consume a handle number");
});

// ---------------------------------------------------------------------------
// 1b — the element domain answers with the same number (the listener key)
// MUT:identity-element-domain-shares-table is the mutation this block pins.
// ---------------------------------------------------------------------------
test("MUT:identity-element-domain-shares-table — an element has ONE number, whichever adapter reached it", () => {
  // The guest's listener de-dup is keyed by the raw handle
  // (`wit_platform.rs`, `ELEMENT_LISTENERS: HashMap<(u64, String), u64>`). A
  // mount-time listener is attached on the handle `document.create-element`
  // minted; every later patch reaches the same element through
  // `node-list.item`. If those were two numbers, the de-dup could not remove
  // what the first render attached: live listeners went 1 -> 2 and stayed at 2,
  // and each click fired the handler twice (A1 probe rig; the run is in the
  // PR's probe section, and MUT:identity-element-domain-shares-table is the pin).
  const { a } = makeTree();

  const elementHandle = globalThis.__storeElement(a) as bigint;
  assert.equal(typeof elementHandle, "bigint", "create-element mints a handle");
  assert.equal(
    globalThis.__elementHandles.get(elementHandle),
    a,
    "the element domain still records the handle in __elementHandles",
  );

  // The SAME object reached through the node adapter answers with the same
  // number, in both copies.
  assert.equal(
    globalThis.__storeNode(a),
    elementHandle,
    "MUT:identity-element-domain-shares-table — node adapter must reuse the element handle",
  );
  assert.equal(moduleStoreNode(a), elementHandle, "the module copy agrees");
  assert.equal(moduleStoreElement(a), elementHandle, "the module element copy agrees");
  assert.equal(globalThis.__storeElement(a), elementHandle, "a re-store keeps the number");

  // Both lookups resolve it: the handle lives in ONE table and names the same
  // DOM object (MUT:identity-element-domain-shares-table re-breaks this).
  assert.equal(globalThis.__lookupElement(elementHandle), a);
  assert.equal(globalThis.__lookupNode(elementHandle), a);
  assert.equal(moduleLookupElement(elementHandle), a);
  assert.equal(moduleLookupNode(elementHandle), a);

  // Node-first is the mirror case: the number is minted in the node table, and
  // the element adapter reuses it (both lookups already fall back across the
  // domains — that is #220's symmetric-lookup contract, not new behaviour).
  const { b } = makeTree();
  const nodeFirst = globalThis.__storeNode(b) as bigint;
  assert.equal(
    globalThis.__storeElement(b),
    nodeFirst,
    "MUT:identity-element-domain-shares-table — element adapter must reuse a node-first handle",
  );
  // Round-2 S1: the element table must ALSO name that number. 27 readers
  // outside helpers.ts read `__elementHandles` directly and have no
  // cross-domain fallback, so an unregistered hit made them answer `undefined`.
  assert.equal(
    globalThis.__elementHandles.has(nodeFirst),
    true,
    "MUT:identity-element-not-registered — an element hit must be registered in the element table",
  );
  assert.equal(globalThis.__lookupElement(nodeFirst), b, "…and the element lookup still resolves it");
});

// ---------------------------------------------------------------------------
// 1c — a node-first element stays readable by the element adapters
// ---------------------------------------------------------------------------
test("MUT:identity-element-not-registered — node-first elements keep the element readers working", () => {
  // Round-2 S1, the regression this pins: `__storeElement`'s identity hit used
  // to return the node-domain number WITHOUT putting it in `__elementHandles`.
  // 27 readers outside helpers.ts read that table directly — `element.ts:17`
  // (`getBoundingClientRect`), `observers.ts:4`, and 25 in `platformHelpers.ts`
  // (e.g. the `platformHelpers.ts:106`/`:151` contenteditable arms) — so they answered
  // `undefined`: a rect of {0,0,0,0} where master answered the real one, and a
  // no-op where an op used to run. MUT:identity-element-not-registered drops
  // the registration and reds this test.
  const parent = makeMutableElement("UL");
  const child = makeMutableElement("LI");
  parent.appendChildNode(child);

  // The walk reaches the child first, so the NUMBER is minted by the node domain.
  const childHandle = globalThis.__storeNode(child) as bigint;
  assert.equal(
    globalThis.__elementHandles.has(childHandle),
    false,
    "before any element op the number lives in the node table only",
  );

  // An element op stores it, then a DIRECT-read op consumes the same number.
  assert.equal(globalThis.__storeElement(child), childHandle, "one object, one number");
  const rect = element_exports.getBoundingClientRect(childHandle);
  assert.deepEqual(
    [rect.x, rect.y, rect.width, rect.height],
    [5, 7, 11, 13],
    "MUT:identity-element-not-registered — getBoundingClientRect must read the element, not answer {0,0,0,0}",
  );

  // `node.getParentElement` walks `__elementHandles` to name the parent, so it
  // needs the parent's number registered too.
  const parentHandle = globalThis.__storeNode(parent) as bigint;
  assert.equal(globalThis.__storeElement(parent), parentHandle, "the parent is the same number in both domains");
  assert.equal(
    node_exports.getParentElement(childHandle),
    parentHandle,
    "MUT:identity-element-not-registered — getParentElement must find the parent it just walked to",
  );
});

// ---------------------------------------------------------------------------
// 2 — growth: the handle→node table is bounded by the DISTINCT nodes
// ---------------------------------------------------------------------------
test("MUT:identity-table-bounded — N walks of a fixed tree mint distinct-node handles, not N × nodes", () => {
  const WALKS = 25;
  // A fresh instance gives the pin an empty table to count from (`createInstance`
  // is the same entry point the boot template uses).
  const instance = createInstance();
  const previous = setCurrentInstance(instance);
  try {
    const { root } = makeTree();
    const rootHandle = globalThis.__storeNode(root) as bigint;
    assert.equal(globalThis.__nodeHandles.size, 1, "storing the root is one handle");

    for (let walk = 0; walk < WALKS; walk += 1) walkTree(rootHandle);

    // root + a + b + one text child each = FIVE distinct nodes. Without the
    // reverse table this walk mints 1 + 25 × 4 = 101 handles and the table is
    // 101 entries deep; the bound is the fixture, not the number of walks.
    assert.equal(
      globalThis.__nodeHandles.size,
      5,
      "MUT:identity-table-bounded — after " +
        WALKS +
        " walks the node table holds the 5 distinct nodes, not " +
        (1 + WALKS * 4),
    );
    assert.equal(
      globalThis.__textHandles.size,
      0,
      "MUT:identity-table-bounded — nodes reached through the node domain stay in the node table",
    );
  } finally {
    setCurrentInstance(previous);
    disposeInstance(instance);
  }
});

// ---------------------------------------------------------------------------
// 3 — lookup: every handle ever minted still resolves, through both copies
// ---------------------------------------------------------------------------
test("MUT:identity-handles-still-resolve — every handle a walk returned resolves in both lookups", async () => {
  const { root, a, b, textA, textB } = makeTree();
  const rootHandle = globalThis.__storeNode(root) as bigint;
  const handles = walkTree(rootHandle);
  const handlesAgain = walkTree(rootHandle);

  // Same walk, same handles, in order — the walk itself is now idempotent.
  assert.deepEqual(
    handlesAgain,
    handles,
    "MUT:identity-handles-still-resolve — a second walk must return the same handles in the same order",
  );

  const expected: Array<[bigint, FakeNode]> = [
    [rootHandle, root],
    [handles[1], a],
    [handles[2], textA],
    [handles[3], b],
    [handles[4], textB],
  ];
  for (const [handle, node] of expected) {
    assert.equal(globalThis.__lookupNode(handle), node, "global __lookupNode must resolve " + node.nodeName);
    assert.equal(moduleLookupNode(handle), node, "the module-export lookupNode must resolve " + node.nodeName);
    if (node.nodeType === 1) {
      assert.equal(globalThis.__lookupElement(handle), node, "global __lookupElement must resolve " + node.nodeName);
      assert.equal(moduleLookupElement(handle), node, "the module-export lookupElement must resolve " + node.nodeName);
    } else {
      // A text handle is a NODE handle only; the element lookup stays a loud
      // refusal (the D3 contract), not a silent "any node is an element".
      const refusal = "Element handle " + handle + " not found";
      assert.throws(() => globalThis.__lookupElement(handle), (error: Error) => error.message === refusal);
      assert.throws(() => moduleLookupElement(handle), (error: Error) => error.message === refusal);
    }
  }

  // A canvas-segment number is refused by BOTH copies, live entry or not: the
  // module twin used to skip the segment check the global copy carries, so the
  // two disagreed exactly where the canvas table begins.
  // MUT:canvas-segment-guard-element-twin
  {
    const { CANVAS_CONTEXT_HANDLE_BIT } = await import("../src/runtime/instance.ts");
    const { a: plantedNode } = makeTree();
    const planted = globalThis.__storeElement(plantedNode) as bigint;
    const inCanvasSegment = planted | CANVAS_CONTEXT_HANDLE_BIT;
    globalThis.__elementHandles.set(inCanvasSegment, plantedNode);
    try {
      for (const lookup of [globalThis.__lookupElement, moduleLookupElement]) {
        assert.throws(
          () => lookup(inCanvasSegment),
          (error: Error) => error.message === "Element handle " + inCanvasSegment + " not found",
          "MUT:canvas-segment-guard-element-twin — both lookupElement copies must refuse the canvas segment",
        );
      }
    } finally {
      globalThis.__elementHandles.delete(inCanvasSegment);
    }
  }
});

// ---------------------------------------------------------------------------
// 4 — both copies: the global install and the module exports agree
// ---------------------------------------------------------------------------
test("MUT:segment-node-twin-guard — both lookupNode copies refuse a foreign-segment handle", async () => {
  // `helpers.ts` carries TWO `lookupNode` implementations (the `globalThis` install
  // the emitted glue calls, and the module export). Neither refused a number from
  // another table's slice until this test existed: a foreign handle simply missed
  // both node tables and produced the ordinary "Node handle N not found", which
  // looks exactly like a stale handle. The segment sentence is what tells them
  // apart, so deleting either copy's `requireSegment` reds this test.
  // MUT:segment-node-twin-guard
  const { segmentBase } = await import("../src/runtime/handleSegments.ts");
  const { currentInstance } = await import("../src/runtime/instance.ts");
  const foreign = segmentBase(currentInstance().seed, "nodeList") + 1n;
  const expected = `handle ${foreign} is not an element/node handle (wrong segment)`;
  assert.throws(
    () => globalThis.__lookupNode(foreign),
    (error: Error) => error.message === expected,
    "MUT:segment-node-twin-guard — the global copy must refuse a foreign-segment handle by segment",
  );
  assert.throws(
    () => moduleLookupNode(foreign),
    (error: Error) => error.message === expected,
    "MUT:segment-node-twin-guard — the module copy must refuse a foreign-segment handle by segment",
  );
});

test("MUT:identity-both-copies-agree — the two helpers.ts copies answer with one handle", () => {
  // helpers.ts carries the same contract twice: the `globalThis.__*` install
  // (what the shipped glue calls — the only copy that survives in
  // `dist/runtime.js`) and the module exports (source-level symmetry, for tests
  // that import this module directly and for a future bundler that keeps them;
  // esbuild tree-shakes the twins out of the bundle). Fixing only one leaves the
  // other minting a fresh handle per call, and MUT:identity-both-copies-agree is
  // that mutation — so both are driven here. This test pins SCHEMA symmetry, not
  // artifact behaviour: the artifact half is pinned by the `globalThis` drives
  // throughout this file.
  const { root, textA } = makeTree();

  // Same instance, same node: both copies must return the SAME handle.
  const viaGlobal = globalThis.__storeNode(root) as bigint;
  const viaModule = moduleStoreNode(root) as bigint;
  assert.equal(
    viaModule,
    viaGlobal,
    "MUT:identity-both-copies-agree — the module storeNode must reuse the handle the global storeNode minted",
  );

  // …and each copy on its own must not mint a second handle on a re-store.
  assert.equal(globalThis.__storeNode(root), viaGlobal, "the global copy must reuse its own handle");
  assert.equal(moduleStoreNode(root), viaGlobal, "the module copy must reuse the handle it saw");

  // The text domain shares the one identity table, so a Text node reached by
  // either op answers with one handle (a text node is a node).
  const textViaText = globalThis.__storeText(textA) as bigint;
  assert.equal(moduleStoreText(textA), textViaText, "both storeText copies must agree");
  assert.equal(
    globalThis.__storeNode(textA),
    textViaText,
    "MUT:identity-both-copies-agree — create-text-node and the first walk must agree on a text node's handle",
  );
  assert.equal(moduleStoreNode(textA), textViaText, "the module copy agrees too");

  // Per-instance: identity is scoped like every other table (W4), so the SAME
  // node gets a different handle in another instance and the two cannot cross
  // (MUT:identity-both-copies-agree covers the same-instance half).
  const other = createInstance();
  try {
    const foreign = withInstance(other, () => globalThis.__storeNode(root) as bigint);
    assert.notEqual(foreign, viaGlobal, "MUT:identity-both-copies-agree — handles must be per instance");
    assert.equal(withInstance(other, () => globalThis.__lookupNode(foreign)), root);
    assert.throws(
      () => globalThis.__lookupNode(foreign),
      /Node handle .* not found/,
      "MUT:identity-both-copies-agree — another instance's handle must not resolve here",
    );
  } finally {
    disposeInstance(other);
  }
});

// ---------------------------------------------------------------------------
// 4b — each __storeText copy re-reads the table on its own
// ---------------------------------------------------------------------------
test("MUT:identity-text-store-reuses — each __storeText copy reuses a text handle it minted", () => {
  // The both-copies test above starts from the GLOBAL copy, so it cannot tell
  // whether the module copy (or the global one) re-reads the table at all: the
  // first call mints and every later call hits whichever copy was fixed.
  // MUT:identity-text-store-reuses is "delete the identity read from ONE
  // __storeText copy", and it reds here because each copy is driven twice on
  // its own object.
  const { textA, textB } = makeTree();

  const viaGlobal = globalThis.__storeText(textA) as bigint;
  assert.equal(
    globalThis.__storeText(textA),
    viaGlobal,
    "MUT:identity-text-store-reuses — the global copy must reuse its own text handle",
  );

  const viaModule = moduleStoreText(textB) as bigint;
  assert.equal(
    moduleStoreText(textB),
    viaModule,
    "MUT:identity-text-store-reuses — the module copy must reuse its own text handle",
  );

  // …and the copies agree on an object the OTHER one minted.
  // The module copy's own element registration, on an object it mints itself:
  // the shipped bundle never runs this line, so this is the source-symmetry pin
  // (MUT:identity-element-not-registered deletes it and reds here).
  const { a: nodeFirstOnly } = makeTree();
  const nodeFirstHandle = globalThis.__storeNode(nodeFirstOnly) as bigint;
  assert.equal(moduleStoreElement(nodeFirstOnly), nodeFirstHandle, "the module element copy reuses the node-first number");
  assert.equal(
    globalThis.__elementHandles.get(nodeFirstHandle),
    nodeFirstOnly,
    "the module element copy registers the hit in the element table too",
  );

  assert.equal(globalThis.__storeText(textB), viaModule, "the global copy must see the module's text handle");
  assert.equal(moduleStoreText(textA), viaGlobal, "the module copy must see the global's text handle");
  assert.equal(globalThis.__storeNode(textA), viaGlobal, "the node adapter agrees with the text adapter");
  assert.equal(moduleStoreNode(textB), viaModule, "…in the module copy too");
});

// ---------------------------------------------------------------------------
// 4c — the WeakMap key guard: primitives keep the pre-change path
// ---------------------------------------------------------------------------
test("MUT:identity-guard-removed — a primitive into __storeText mints, never throws", () => {
  // `cssStyleDeclaration.ts` calls `__storeText` with STRINGS: `item()` returns a
  // property NAME and `removeProperty()` the old VALUE. A WeakMap cannot hold a
  // primitive key, so `isIdentityKey` (helpers.ts) sends those calls down the
  // pre-change fresh-handle path. MUT:identity-guard-removed turns the guard
  // into `return true`, and the mutated tree throws
  // "Invalid value used as weak map key" from inside that CSS read — this test
  // is the pin.
  const before = globalThis.__nextHandle;
  const first = globalThis.__storeText("color" as unknown as Text);
  const second = globalThis.__storeText("color" as unknown as Text);
  assert.equal(
    typeof first,
    "bigint",
    "MUT:identity-guard-removed — a primitive must still mint a handle, not throw",
  );
  assert.equal(typeof second, "bigint");
  assert.notEqual(first, second, "a primitive has no identity: every call mints (the pre-change path)");
  assert.equal(globalThis.__nextHandle - before, 2n, "one handle per primitive call");

  // The module copy carries the same guard.
  assert.equal(
    typeof moduleStoreText("color" as unknown as Text),
    "bigint",
    "MUT:identity-guard-removed — the module copy needs the guard too",
  );
});

// ---------------------------------------------------------------------------
// 4d — a real removeChild -> insertBefore round trip keeps the handle
// ---------------------------------------------------------------------------
test("MUT:identity-survives-detach — a detached then re-inserted node keeps its handle", () => {
  // The reorder proxy in test 1 changes the child list's order without touching
  // the DOM operations. This test drives the REAL adapters — node.removeChild
  // and node.insertBefore — against a fixture that maintains a live children
  // array the way the DOM does (node has no DOM, so the fixture is the tree;
  // the adapters, the handle tables and both lookups are the real ones).
  // MUT:identity-node-handle-stable is the mutation that breaks it (a fresh
  // handle on every store, so the re-fetched child comes back as a new number).
  const parent = makeMutableElement("UL");
  const child = makeMutableElement("LI");
  const sibling = makeMutableElement("LI");
  parent.appendChildNode(child);
  parent.appendChildNode(sibling);

  const parentHandle = globalThis.__storeElement(parent) as bigint;
  const childHandle = nodeList_exports.item(node_exports.getChildNodes(parentHandle), 0) as bigint;
  assert.equal(globalThis.__lookupNode(childHandle), child);

  const sizeBefore = globalThis.__nodeHandles.size;
  const removed = node_exports.removeChild(parentHandle, childHandle) as bigint;
  assert.equal(removed, childHandle, "removeChild returns the removed node's own handle");
  assert.equal(child.parentNode, null, "the fixture really detached the node");

  const reinserted = node_exports.insertBefore(parentHandle, childHandle, undefined) as bigint;
  assert.equal(reinserted, childHandle, "insertBefore returns the inserted node's own handle");
  assert.equal(child.parentNode, parent, "the fixture really re-inserted the node");

  const after = nodeList_exports.item(node_exports.getChildNodes(parentHandle), 1) as bigint;
  assert.equal(
    after,
    childHandle,
    "MUT:identity-survives-detach — a detached and re-inserted node keeps its handle",
  );
  assert.equal(globalThis.__nodeHandles.size, sizeBefore, "the round trip minted no handle");
});

// ---------------------------------------------------------------------------
// 5 — dispose: a disposed instance must not answer from a stale identity table
// ---------------------------------------------------------------------------
test("MUT:identity-dropped-with-instance — dispose replaces the reverse table", () => {
  const instance = createInstance();
  const previous = setCurrentInstance(instance);
  const { root } = makeTree();
  let before!: bigint;
  try {
    before = globalThis.__storeNode(root) as bigint;
    assert.equal(globalThis.__storeNode(root), before, "identity holds while the instance lives");
  } finally {
    setCurrentInstance(previous);
  }
  disposeInstance(instance);

  // The forward tables were cleared, so the old handle must not resolve…
  assert.throws(
    () => withInstance(instance, () => globalThis.__lookupNode(before)),
    /Node handle .* not found/,
    "a disposed instance's handle must stop resolving",
  );
  // …and a store AFTER dispose must MINT (registering a forward entry), not
  // answer from the old reverse table: a WeakMap cannot be cleared, so dispose
  // has to replace it. The counter resets to the instance's seed on dispose
  // (`instance.ts`), so the number itself may repeat — what must not repeat is
  // a handle with no forward entry behind it.
  const minted = withInstance(instance, () => globalThis.__storeNode(root) as bigint);
  assert.equal(
    instance.tables.nodeHandles.get(minted),
    root,
    "MUT:identity-dropped-with-instance — a post-dispose store must re-register the node, not reuse a dropped handle",
  );
  assert.equal(withInstance(instance, () => globalThis.__lookupNode(minted)), root);
});
