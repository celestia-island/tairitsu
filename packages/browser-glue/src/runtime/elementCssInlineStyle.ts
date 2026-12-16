import { lookupIn } from "./handleSegments.ts";
import { installGlobalDelegates } from "./instance.ts";

installGlobalDelegates();

globalThis.__storeCssStyleDeclaration = function (obj: CSSStyleDeclaration | null) {
  if (!obj) return undefined;
  const handle = globalThis.__nextCssStyleDeclarationHandle++;
  globalThis.__cssStyleDeclarationHandles.set(handle, obj);
  return handle;
};

globalThis.__lookupCssStyleDeclaration = function (handle: bigint) {
  // A number from another table's segment is refused before the read (issue
  // #249): every counter used to start at the same seed, so this lookup would
  // answer whatever an element / node-list / media-query handle happened to be
  // — a CSSStyleDeclaration, or an object whose methods then throw inside a
  // CSS op. MUT:segment-css-lookup-guard
  const obj = lookupIn(globalThis.__cssStyleDeclarationHandles, handle, "cssStyleDeclaration");
  if (!obj) {
    throw new Error("CSSStyleDeclaration handle " + handle + " not found");
  }
  return obj;
};

export const elementCssInlineStyle_exports = {
  getStyle(self: bigint) {
    const el = globalThis.__lookupElement(self);
    const style = el.style;
    return globalThis.__storeCssStyleDeclaration(style);
  },
};
