/**
 * `tairitsu-browser:full/html-option-element` glue.
 *
 * Load-bearing for the framework itself: `tairitsu-web` writes an option's live
 * selectedness through it (`wit_platform.rs`, `apply_live_write`'s
 * `html_option_element::set_selected`, which `live_write` reaches from a
 * `selected` attribute write on an `<option>`), so a component built against
 * `tairitsu-web` imports this interface unconditionally. Before this module
 * existed the runtime registry wired none of it and `scripts/emit-glue-esm.ts`
 * emitted no `html-option-element.js` beside the page, so the wrapper's static
 * `import { setSelected } from "../glue/html-option-element.js"` 404'd — and
 * once a stand-in module existed, the boot refused the page with
 *
 *   declares capabilities the host does not provide: html-option-element
 *
 * because `buildImports` builds the import object from this registry alone.
 *
 * Handles are `HTMLOptionElement` entries in the shared `__elementHandles`
 * table (see `document.ts`), exactly like every other element interface in this
 * directory.
 *
 * Coverage: every attribute that maps straight onto the element property. The
 * one that does not, `get-form` (a form is a different element-handle type this
 * runtime has no table for), is deliberately left out and pinned as the known
 * gap by `test/registry-completeness.test.ts` — the same treatment
 * `html-input-element` gives its handle-typed getters — so adding it there
 * without wiring it here (or vice versa) fails the suite.
 */

/** The host-side element behind an `html-option-element-handle`. */
function optionOf(self: bigint) {
  return globalThis.__lookupElement(self);
}

export const htmlOptionElement_exports = {
  // -- boolean attributes --------------------------------------------------
  getDisabled(self: bigint): boolean {
    return Boolean(optionOf(self).disabled);
  },
  setDisabled(self: bigint, value: boolean) {
    optionOf(self).disabled = value;
  },
  getDefaultSelected(self: bigint): boolean {
    return Boolean(optionOf(self).defaultSelected);
  },
  setDefaultSelected(self: bigint, value: boolean) {
    optionOf(self).defaultSelected = value;
  },
  getSelected(self: bigint): boolean {
    return Boolean(optionOf(self).selected);
  },
  /**
   * The live selectedness write tairitsu-web needs.
   *
   * Assigning the property (not the attribute) is the point: the attribute only
   * sets the *default* selectedness, so `setAttribute("selected", …)` leaves a
   * user-deselected option unselected and the model's intent unreachable — the
   * same reason `htmlInputElement.setValue` writes `value` rather than the
   * attribute.
   */
  setSelected(self: bigint, value: boolean) {
    optionOf(self).selected = value;
  },

  // -- string attributes ---------------------------------------------------
  getLabel(self: bigint): string {
    return optionOf(self).label ?? "";
  },
  setLabel(self: bigint, value: string) {
    optionOf(self).label = value;
  },
  getValue(self: bigint): string {
    return optionOf(self).value ?? "";
  },
  setValue(self: bigint, value: string) {
    optionOf(self).value = value;
  },
  getText(self: bigint): string {
    return optionOf(self).text ?? "";
  },
  setText(self: bigint, value: string) {
    optionOf(self).text = value;
  },

  // -- numeric attributes --------------------------------------------------
  /** WIT `get-index` is `s32`; `HTMLOptionElement.index` is a number. */
  getIndex(self: bigint): number {
    return Number(optionOf(self).index ?? 0);
  },
};
