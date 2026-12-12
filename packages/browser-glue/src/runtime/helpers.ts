import { installGlobalDelegates } from "./instance.ts";

installGlobalDelegates();

// Initialize global handle tables

// Set globalThis helper functions (for use in generated blob URL modules)
// IMPORTANT: Always access globalThis directly, never cache in local variables
globalThis.__storeElement = function (el: any) { // ts-escape-ok: retires with L40
  if (!el) return undefined;
  const handle = globalThis.__nextHandle++;
  globalThis.__elementHandles.set(handle, el);
  return handle;
};

globalThis.__storeNode = function (node: Node | null) {
  if (!node) return undefined;
  const handle = globalThis.__nextHandle++;
  globalThis.__nodeHandles.set(handle, node);
  return handle;
};

globalThis.__storeText = function (text: Text | null) {
  if (!text) return undefined;
  const handle = globalThis.__nextHandle++;
  globalThis.__textHandles.set(handle, text);
  return handle;
};

globalThis.__lookupElement = function (handle: bigint) {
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
  const node = globalThis.__nodeHandles.get(handle) || globalThis.__textHandles.get(handle);
  if (!node) {
    const el = globalThis.__elementHandles.get(handle);
    if (el) return el;
    throw new Error("Node handle " + handle + " not found");
  }
  return node;
};

// Local function exports for use within runtime modules
export function storeElement(el: any) { // ts-escape-ok: retires with L40
  if (!el) return undefined;
  const handle = globalThis.__nextHandle++;
  globalThis.__elementHandles.set(handle, el);
  return handle;
}

export function storeNode(node: Node | null) {
  if (!node) return undefined;
  const handle = globalThis.__nextHandle++;
  globalThis.__nodeHandles.set(handle, node);
  return handle;
}

export function storeText(text: Text | null) {
  if (!text) return undefined;
  const handle = globalThis.__nextHandle++;
  globalThis.__textHandles.set(handle, text);
  return handle;
}

export function lookupElement(handle: bigint) {
  // Same contract as `globalThis.__lookupElement` above (that one is the copy the
  // generated glue modules see); kept in step so the two can never disagree.
  const el = globalThis.__elementHandles.get(handle);
  if (el) return el;
  const node = globalThis.__nodeHandles.get(handle) || globalThis.__textHandles.get(handle);
  if (node && node.nodeType === 1) return node;
  throw new Error("Element handle " + handle + " not found");
}

export function lookupNode(handle: bigint) {
  const node = globalThis.__nodeHandles.get(handle) || globalThis.__textHandles.get(handle);
  if (!node) {
    const el = globalThis.__elementHandles.get(handle);
    if (el) return el;
    throw new Error("Node handle " + handle + " not found");
  }
  return node;
}
