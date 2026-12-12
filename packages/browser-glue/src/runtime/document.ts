/**
 * `@tairitsu-glue/document` — the Document operations the page lane reaches.
 *
 * Only the ops the framework itself calls are wired; the rest of the Document
 * surface has no host implementation yet and is pinned as a known gap by
 * `scripts/check_wit_ops.py` (`wit-op-allow.tsv`).
 */
export const document_exports = {
  createElement(localName: string) {
    const el = document.createElement(localName);
    return globalThis.__storeElement(el);
  },
  /**
   * `createElementNs` — WIT
   * `create-element-ns: func(namespace: option<string>, qualified-name: string, options: option<string>) -> u64`.
   *
   * Load-bearing: `tairitsu-web` creates every SVG-only tag through this op
   * (`wit_platform.rs`, `svg_namespace_for` → `create_element_ns(Some(ns), …)`),
   * so every `rsx`-drawn icon imports it. Without it the wrapper module failed
   * to load at all: "does not provide an export named createElementNs".
   *
   * `namespace` is a WIT `option<string>`, i.e. `undefined` for `none` here
   * (this runtime's `option<T>` convention — see `htmlInputElement.ts`). `none`
   * means the NULL namespace in the DOM, not the XHTML one, so it is passed
   * straight through: a stand-in that substituted XHTML would silently claim a
   * namespace the guest did not ask for. `options` is ignored exactly as
   * `createElement` ignores it (the auto-generated WIT models
   * `ElementCreationOptions` as `option<string>`, tairitsu-web always passes
   * `none`, and inventing a JSON envelope for it would be a format no producer
   * writes).
   */
  createElementNs(
    namespace: string | undefined,
    qualifiedName: string,
    _options: string | undefined,
  ) {
    // `_options` is declared ONLY so the implementation's arity equals the WIT's
    // (a mismatch is what silently broke `remove-event-listener`; the pin is
    // `MUT:wit-arity-matches-implementation` in test/page-lane-adapters.test.ts).
    // It is deliberately unused: tairitsu-web passes `none` and there is no
    // decoded format to forward.
    const el = document.createElementNS(namespace ?? null, qualifiedName);
    return globalThis.__storeElement(el);
  },
  createTextNode(data: string) {
    const text = document.createTextNode(data);
    return globalThis.__storeText(text);
  },
  getBody() {
    return globalThis.__storeElement(document.body);
  },
};
