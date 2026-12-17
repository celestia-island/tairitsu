import { HANDLE_SEGMENTS, handleSegment, requireSegment } from "./handleSegments.ts";
import { installGlobalDelegates } from "./instance.ts";

installGlobalDelegates();

// Initialize global handle tables

/**
 * Whether `value` may key the reverse identity table.
 *
 * A WeakMap key has to be an object. Every real DOM node is one, but this
 * runtime's `__storeText` is ALSO called with primitives: the CSS declaration
 * adapter forwards `item()` / `removeProperty()` results (property NAMES and
 * old VALUES — strings) into it (`cssStyleDeclaration.ts`). Those keep today's
 * behaviour exactly — a fresh handle in `__textHandles` — instead of throwing
 * "Invalid value used as weak map key" from inside a CSS read.
 */
function isIdentityKey(value: unknown): value is object {
  return typeof value === "object" && value !== null;
}

// Set globalThis helper functions (for use in generated blob URL modules)
// IMPORTANT: Always access globalThis directly, never cache in local variables
//
// ── Node identity (D4 / #214, D5 / #215) ──────────────────────────────────
//
// `__storeNode` used to be a pure forward table: `__nodeHandles.set(
// __nextHandle++, node)`. Nothing mapped a node BACK to the handle it already
// had, so every walk that reached the same DOM node minted a fresh number for
// it — and `tairitsu-web` walks child lists on every patch:
// `apply_patch` -> `get_child_at` -> `node.getChildNodes` ->
// `node-list.item` (`wit_platform.rs`), `node.get-first-child`, plus the
// mutation/resize callback bridges. Two consequences, both measured by the A1
// probe (report `ui-stack-restructure-20261211/A1-PROBE.md` §3):
//
//   * D4 (#214): a 1000-row text update costs 8104 glue calls and mints ~2000
//     dead handles per render, so neither side can cache by handle;
//   * D5 (#215): the guest's listener de-dup (`wit_platform.rs`'s
//     `ELEMENT_LISTENERS`, keyed by the RAW handle) never matched a key across
//     renders, so `remove_event_listener` never ran, every re-render stacked
//     another DOM listener, and the main thread livelocked.
//
// `__nodeIdentity` is the reverse table that ends that: per instance, keyed by
// the DOM node OBJECT (never by tag, `nodeName`, or any value — two siblings
// with the same tag are two nodes and keep two handles), holding the ONE handle
// that object has for the lifetime of this instance's tables.
//
// Why a WeakMap, and what happens when the forward table names a node the
// reverse table has forgotten: it cannot happen. The forward table that minted
// the handle (`__nodeHandles` / `__textHandles` / `__elementHandles`) holds the
// value STRONGLY, so for as long as a handle resolves, its key is reachable and
// the WeakMap entry is alive. A miss is therefore only possible for a node that
// has no handle yet — i.e. one no lookup could have resolved — and that miss
// mints, exactly like the pre-change path. The reverse direction
// (a WeakMap entry whose forward entry is gone) is what the per-instance
// identity table rules out: both are dropped together when the instance is
// disposed, and `dispose` replaces the WeakMap because it cannot be cleared.
//
// Two node DOMAINS, one identity: `__storeNode` and `__storeText` share this
// table, so a Text node answers with the same handle whether it arrived through
// `create-text-node` or through the first walk that reached it. That is what
// makes a text node's identity total instead of per-op.
//
// The ELEMENT table is in it too, for the same reason one level up: an Element
// is a Node, and two adapters reach one element from different directions
// (`document.create-element` at mount, `node-list.item` in every patch), so a
// per-op identity would keep the mount-time handle and the patch-time handle
// apart. The domain tables keep recording WHICH op minted a handle
// (`__storeNode` writes `__nodeHandles`, `__storeElement` writes
// `__elementHandles`, `callbackValues.ts` owns that contract), but the NUMBER a
// DOM object answers with is one number — and an element handle is registered in
// BOTH tables, because the lookups fall back across domains while the 27 direct
// `__elementHandles.get` readers do not.
globalThis.__storeElement = function (el: any) { // ts-escape-ok: retires with L40
  if (!el) return undefined;
  // Same reverse table as `__storeNode`: an Element IS a Node, and the guest
  // keys "which listener does this element already have" by the raw number
  // (`ELEMENT_LISTENERS` in `wit_platform.rs`), so a mount-time handle from
  // `create-element` and a patch-time handle from `node-list.item` must be the
  // SAME number or the de-dup can never remove what the first render attached.
  // Measured: without this, a re-rendered element keeps exactly one listener
  // nobody can remove (live count 1 -> 2 -> flat at 2, and one click then fires
  // the handler twice); with it the count stays at 1.
  const known = isIdentityKey(el) ? globalThis.__nodeIdentity.get(el) : undefined;
  // The identity hit must come from THIS segment (the element/node slice):
  // `__nodeIdentity` is shared with every other store, so a draw context
  // (canvas segment, bit 31), a WebGL object (segment 17) or any other table's
  // number must not be answered here — re-using it would file the object under
  // the element table and hand the guest a number the 27 direct readers would
  // answer as an Element. MUT:canvas-identity-store-both-ways
  if (known !== undefined && handleSegment(known) === HANDLE_SEGMENTS.element) {
    // One object, one NUMBER — and both tables name it. The number may have
    // been minted by the node/text adapter (an element first reached through
    // `node-list.item`), and 27 readers outside this file read
    // `__elementHandles` DIRECTLY with no cross-domain fallback
    // (`element.ts:17`, `observers.ts:4`, 25 in `platformHelpers.ts`, e.g.
    // `platformHelpers.ts:106`): they
    // would answer `undefined` — `getBoundingClientRect` → {0,0,0,0},
    // contenteditable ops → a no-op, `node.getParentElement`'s scan →
    // undefined. Registering the hit keeps them correct without touching a
    // single one of those readers. (Round-2 review, S1: returning the hit
    // WITHOUT this registration was the regression.)
    globalThis.__elementHandles.set(known, el);
    return known;
  }
  const handle = globalThis.__nextHandle++;
  globalThis.__elementHandles.set(handle, el);
  if (isIdentityKey(el)) globalThis.__nodeIdentity.set(el, handle);
  return handle;
};

globalThis.__storeNode = function (node: Node | null) {
  // `null` is not a node: it has no identity to preserve and no handle to
  // reuse, so this stays exactly what it was — no handle at all. Callers depend
  // on it: WIT `get-previous-sibling` / `get-first-child` are `option<u64>`,
  // and `undefined` is how this runtime spells `none`. Minting a handle here
  // would hand the guest a number that resolves to nothing.
  if (!node) return undefined;
  const known = isIdentityKey(node) ? globalThis.__nodeIdentity.get(node) : undefined;
  // Same segment rule as `__storeElement`: only an element/node-segment
  // number is answered as a node — a canvas context or a WebGL object is not.
  // MUT:canvas-identity-store-both-ways
  if (known !== undefined && handleSegment(known) === HANDLE_SEGMENTS.element) return known;
  const handle = globalThis.__nextHandle++;
  globalThis.__nodeHandles.set(handle, node);
  if (isIdentityKey(node)) globalThis.__nodeIdentity.set(node, handle);
  return handle;
};

globalThis.__storeText = function (text: Text | null) {
  if (!text) return undefined;
  // Same reverse table as `__storeNode`: a Text is a Node, so one object must
  // never answer with two handles just because a different op reached it first —
  // and only an element/node-segment number is reused (a WebGL or canvas handle
  // is not a Text handle).
  const known = isIdentityKey(text) ? globalThis.__nodeIdentity.get(text) : undefined;
  if (known !== undefined && handleSegment(known) === HANDLE_SEGMENTS.element) return known;
  const handle = globalThis.__nextHandle++;
  globalThis.__textHandles.set(handle, text);
  if (isIdentityKey(text)) globalThis.__nodeIdentity.set(text, handle);
  return handle;
};

globalThis.__lookupElement = function (handle: bigint) {
  // TWO arms, in this order, and the order is the contract.
  //
  // First #248's canvas arm: a draw context has a handle in the canvas segment
  // (`HANDLE_SEGMENTS.canvas`, the slice that sets bit 31). It is not an
  // Element, and its number must never answer as one: before the segments the
  // counters' first handles coincided, so this function returned the root element
  // for a context handle. A canvas number is ALSO a foreign segment to the guard
  // below, so putting this arm second would trade #248's pinned sentence for the
  // guard's. The arm tests the SLICE, not bit 31: ids 17–31 set the bit too
  // (`webgl` is 17) and must get the ordinary wrong-segment sentence below.
  if (handleSegment(handle) === HANDLE_SEGMENTS.canvas) {
    throw new Error("Element handle " + handle + " not found");
  }
  // Then the segment guard (issue #249): a number another table minted is refused
  // BEFORE any table is read. Every counter starts in its own slice, and before
  // the segments this lookup answered the ROOT ELEMENT for the first node-list
  // handle of the same instance.
  requireSegment(handle, "element");
  const el = globalThis.__elementHandles.get(handle);
  if (el) return el;
  // Symmetric fallback, the mirror of `__lookupNode`'s below: a handle names a
  // host object, and which table minted it is an implementation detail of the
  // op that produced it. `node-list.item` and `node.get-first-child` mint NODE
  // handles for whatever node they return, an element included, and
  // `tairitsu-web`'s patch path re-resolves elements exactly that way
  // (`getChildNodes` -> `item` -> `element.setAttribute`). Accepting only the
  // element table meant every re-render died here with "Element handle N not
  // found" — and, since that error reached an import typed `result<u64, string>`
  // as a return value, it surfaced as "Cannot convert Error adding event
  // listener: … to a BigInt".
  //
  // Only nodeType 1 qualifies: an ELEMENT handle must never resolve to a text
  // node or a document, and a wrong table entry must stay a loud "not found".
  const node = globalThis.__nodeHandles.get(handle) || globalThis.__textHandles.get(handle);
  if (node && node.nodeType === 1) return node;
  throw new Error("Element handle " + handle + " not found");
};

globalThis.__lookupNode = function (handle: bigint) {
  // The SAME two arms in the SAME order as `__lookupElement` above and as both
  // module twins below: #248's canvas-slice arm first, then the segment guard. All
  // four copies have to answer one canvas handle with one sentence —
  // `Node handle N not found` here, `Element handle N not found` there — or the
  // rebase makes the copies disagree and no test can say which is right.
  // MUT:segment-canvas-arm-all-copies
  if (handleSegment(handle) === HANDLE_SEGMENTS.canvas) {
    throw new Error("Node handle " + handle + " not found");
  }
  // Then the segment guard: node, text, element and document handles are ONE
  // slice on purpose (an Element IS a Node, and `__storeElement` / `__storeNode`
  // share one counter and one identity table — see `handleSegments.ts`).
  requireSegment(handle, "element");
  const node = globalThis.__nodeHandles.get(handle) || globalThis.__textHandles.get(handle);
  if (!node) {
    const el = globalThis.__elementHandles.get(handle);
    if (el) return el;
    throw new Error("Node handle " + handle + " not found");
  }
  return node;
};

// ── The module-export twins of the same four ops ──────────────────────────
//
// These exports are SOURCE-LEVEL symmetry, not an artifact contract. The
// shipped `dist/runtime.js` calls only the `globalThis` copies above, and
// esbuild tree-shakes these four exports out of it: no `src/` module imports
// `./helpers` (the emitted glue delegates through `globalThis.__TAIRITSU_GLUE__`
// and the runtime entry imports this file for side effects only), so the bundle
// carries `globalThis.__storeElement = function` once and
// `function storeElement(` zero times. They exist for tests that import this
// module directly, and for a future bundler or realm that keeps them. Both
// copies carry the reverse identity table through the same per-instance
// delegates; `test/node-identity.test.ts` pins that symmetry copy by copy
// (`MUT:identity-both-copies-agree`, `MUT:identity-text-store-reuses`), while
// the artifact's own behaviour is pinned through the `globalThis` copies.

export function storeElement(el: any) { // ts-escape-ok: retires with L40
  // Twin of `globalThis.__storeElement` above, identity table and the
  // hit registration included.
  if (!el) return undefined;
  const known = isIdentityKey(el) ? globalThis.__nodeIdentity.get(el) : undefined;
  // Same segment rule as the global copy above: this twin can be the FIRST
  // element-domain store to see a draw context (tests import the module
  // directly, and a future realm that keeps the twins would too), so it
  // cannot lean on the global copy having re-pointed the identity table.
  // MUT:canvas-identity-store-both-ways
  if (known !== undefined && handleSegment(known) === HANDLE_SEGMENTS.element) {
    globalThis.__elementHandles.set(known, el);
    return known;
  }
  const handle = globalThis.__nextHandle++;
  globalThis.__elementHandles.set(handle, el);
  if (isIdentityKey(el)) globalThis.__nodeIdentity.set(el, handle);
  return handle;
}

export function storeNode(node: Node | null) {
  // Twin of `globalThis.__storeNode` above, including the `null` contract and
  // the WeakMap key guard.
  if (!node) return undefined;
  const known = isIdentityKey(node) ? globalThis.__nodeIdentity.get(node) : undefined;
  // Same segment rule as the global copy above (MUT:canvas-identity-store-both-ways).
  if (known !== undefined && handleSegment(known) === HANDLE_SEGMENTS.element) return known;
  const handle = globalThis.__nextHandle++;
  globalThis.__nodeHandles.set(handle, node);
  if (isIdentityKey(node)) globalThis.__nodeIdentity.set(node, handle);
  return handle;
}

export function storeText(text: Text | null) {
  if (!text) return undefined;
  const known = isIdentityKey(text) ? globalThis.__nodeIdentity.get(text) : undefined;
  if (known !== undefined && handleSegment(known) === HANDLE_SEGMENTS.element) return known;
  const handle = globalThis.__nextHandle++;
  globalThis.__textHandles.set(handle, text);
  if (isIdentityKey(text)) globalThis.__nodeIdentity.set(text, handle);
  return handle;
}

export function lookupElement(handle: bigint) {
  // Same contract as `globalThis.__lookupElement` above (that one is the copy the
  // generated glue modules see); kept in step so the two can never disagree —
  // both arms included, in the global copy's order: #248's canvas refusal first
  // (MUT:canvas-segment-guard-element-twin), then the segment guard
  // (MUT:segment-element-twin-guard). The two pins it names are both live.
  if (handleSegment(handle) === HANDLE_SEGMENTS.canvas) {
    throw new Error("Element handle " + handle + " not found");
  }
  requireSegment(handle, "element");
  const el = globalThis.__elementHandles.get(handle);
  if (el) return el;
  const node = globalThis.__nodeHandles.get(handle) || globalThis.__textHandles.get(handle);
  if (node && node.nodeType === 1) return node;
  throw new Error("Element handle " + handle + " not found");
}

export function lookupNode(handle: bigint) {
  // Same arm and same guard as the `globalThis` twin above, in the same order
  // (MUT:segment-node-twin-guard).
  if (handleSegment(handle) === HANDLE_SEGMENTS.canvas) {
    throw new Error("Node handle " + handle + " not found");
  }
  requireSegment(handle, "element");
  const node = globalThis.__nodeHandles.get(handle) || globalThis.__textHandles.get(handle);
  if (!node) {
    const el = globalThis.__elementHandles.get(handle);
    if (el) return el;
    throw new Error("Node handle " + handle + " not found");
  }
  return node;
}
