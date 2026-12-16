import { lookupIn } from "./handleSegments.ts";

/**
 * Read one `__elementHandles` entry, refusing a number another table minted.
 *
 * This table is segment 0 (`handleSegments.ts`) and doubles as the runtime's
 * generic host-object store, so every legitimate entry here passes the guard
 * unchanged; only a number from another table's slice is refused.
 */
function elementOf(handle: bigint) {
  return lookupIn(globalThis.__elementHandles, handle, "element");
}

export const element_exports = {
  setAttribute(self: bigint, qualifiedName: string, value: string) {
    const name =
      typeof qualifiedName === "string" && qualifiedName.startsWith("r#")
        ? qualifiedName.slice(2)
        : qualifiedName;
    globalThis.__lookupElement(self).setAttribute(name, value);
  },
  removeAttribute(self: bigint, qualifiedName: string) {
    const name =
      typeof qualifiedName === "string" && qualifiedName.startsWith("r#")
        ? qualifiedName.slice(2)
        : qualifiedName;
    globalThis.__lookupElement(self).removeAttribute(name);
  },
  getBoundingClientRect(element: bigint) {
    // Segment-guarded read (issue #249): before the per-table segments every
    // counter started at the instance seed, so `getBoundingClientRect` fed a
    // node-list handle answered `{0,0,0,0}` — a wrong-table HIT that looked
    // exactly like "this element has no box". The guard refuses it instead.
    // MUT:segment-element-direct-reads
    const el = elementOf(element);
    if (!el) {
      return { x: 0, y: 0, width: 0, height: 0 };
    }
    const rect = el.getBoundingClientRect();
    return { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
  },
  setInnerHtml(self: bigint, html: string) {
    const el = globalThis.__lookupElement(self);
    const sanitizer = document.createElement("div");
    sanitizer.innerHTML = html;
    const scripts = sanitizer.querySelectorAll("script");
    scripts.forEach((s) => s.remove());
    el.innerHTML = sanitizer.innerHTML;
  },
  getAttribute(self: bigint, name: string) {
    return globalThis.__lookupElement(self).getAttribute(name);
  },
  getTagName(self: bigint) {
    return globalThis.__lookupElement(self).tagName || "";
  },
  getClassList(self: bigint) {
    const el = globalThis.__lookupElement(self);
    const classList = el.classList;
    if (!classList) return self;
    const handle = globalThis.__nextHandle++;
    globalThis.__elementHandles.set(handle, classList);
    return handle;
  },
  getClientHeight(self: bigint) {
    return globalThis.__lookupElement(self).clientHeight || 0;
  },
  getScrollHeight(self: bigint) {
    return globalThis.__lookupElement(self).scrollHeight || 0;
  },
  getScrollTop(self: bigint) {
    return globalThis.__lookupElement(self).scrollTop || 0;
  },
  setScrollTop(self: bigint, value: number) {
    globalThis.__lookupElement(self).scrollTop = value;
  },
};
