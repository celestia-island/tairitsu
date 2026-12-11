/**
 * Page-lane adapters: the three host gaps that stopped a component built with
 * `tairitsu-web` from booting, re-rendering, and reporting a host failure.
 *
 * Measured in a real browser by the A1 probe (.agents report
 * `ui-stack-restructure-20261211/A1-PROBE.md` §3); each test names the defect it
 * pins and carries a `MUT:` anchor so the PR's mutation table can point at a
 * literal assertion. Run with `npm run test` (node's type stripping over the
 * whole `test` directory), or this file alone:
 *
 *   node --experimental-strip-types --test test/page-lane-adapters.test.ts
 *
 * The runtime sources are imported for real (not reconstructed): `helpers.ts`
 * installs the handle tables and the two lookups, `registry.ts` is the object the
 * page hands to jco, and the per-op assertions go through it.
 */

import assert from "node:assert/strict";
import { register } from "node:module";
import test from "node:test";

// The runtime sources use bundler-style extensionless imports; the hook teaches
// node's resolver the same trick, so the imports below resolve to the real
// source files.
register("./ts-resolve-hook.ts", import.meta.url);

// Real handle tables + `__storeElement` / `__storeNode` / `__lookupElement` /
// `__lookupNode` (the copy the generated glue modules call).
await import("../src/runtime/helpers.ts");

const { INTERFACES } = await import("../src/runtime/registry.ts");
const { node_exports } = await import("../src/runtime/node.ts");
const { nodeList_exports } = await import("../src/runtime/nodeList.ts");
const { element_exports } = await import("../src/runtime/element.ts");
const { eventTarget_exports } = await import("../src/runtime/eventTarget.ts");

/** The registered glue object for one interface. */
function exportsOf(name: string): Record<string, (...args: never[]) => unknown> {
  const iface = INTERFACES[`@tairitsu-glue/${name}`];
  assert.ok(iface, `the registry must wire "@tairitsu-glue/${name}"`);
  return iface as Record<string, (...args: never[]) => unknown>;
}

// ---------------------------------------------------------------------------
// D1 — the `html-option-element` adapter tairitsu-web imports unconditionally
// ---------------------------------------------------------------------------
test("MUT:d1-option-selected-property — option adapters live in the element table and write the live property", () => {
  // tairitsu-web reaches an option's selectedness only through this interface
  // (`wit_platform.rs`: `apply_live_write` -> `html_option_element::set_selected`),
  // and the handle it passes is an element handle from `document.createElement`.
  const attributes: Array<[string, string]> = [];
  const option = {
    nodeType: 1,
    tagName: "OPTION",
    selected: false,
    defaultSelected: false,
    disabled: false,
    label: "Second",
    value: "b",
    text: "B",
    index: 2,
    setAttribute: (name: string, value: string) => attributes.push([name, value]),
  };
  const handle = globalThis.__storeElement(option);
  assert.equal(typeof handle, "bigint", "the option must live in __elementHandles");

  const option_exports = exportsOf("html-option-element");
  option_exports.setSelected(handle, true);

  // MUT:d1-option-selected-property — the selectedness is the live PROPERTY:
  // the `selected` attribute only sets the default, so an adapter that wrote the
  // attribute (or that was absent, leaving the boot to reject the capability)
  // leaves a user-deselected option unselected.
  assert.equal(
    option.selected,
    true,
    "MUT:d1-option-selected-property — set-selected must assign the element's `selected` property",
  );
  assert.deepEqual(
    attributes,
    [],
    "MUT:d1-option-selected-property — the attribute is the default, never the live value",
  );
  assert.equal(option_exports.getSelected(handle), true, "get-selected must read the same property");

  // The rest of the surface maps straight onto the element, so a wrong table or
  // a renamed op would show up here rather than on a page.
  option_exports.setValue(handle, "c");
  option_exports.setLabel(handle, "Third");
  option_exports.setText(handle, "C");
  option_exports.setDisabled(handle, true);
  assert.deepEqual(
    [option.value, option.label, option.text, option.disabled, option_exports.getIndex(handle)],
    ["c", "Third", "C", true, 2],
  );
});

// ---------------------------------------------------------------------------
// D2 — `document.createElementNs`, the only way tairitsu-web creates SVG tags
// ---------------------------------------------------------------------------
test("MUT:d2-document-create-element-ns — createElementNs stores an element handle in the asked-for namespace", () => {
  const calls: Array<[string | null, string]> = [];
  const saved = (globalThis as { document?: unknown }).document;
  (globalThis as { document?: unknown }).document = {
    createElementNS(namespace: string | null, qualifiedName: string) {
      calls.push([namespace, qualifiedName]);
      return { nodeType: 1, namespaceURI: namespace, tagName: qualifiedName };
    },
  };
  try {
    const document_exports = exportsOf("document");
    assert.equal(typeof document_exports.createElementNs, "function", "no createElementNs export");

    // WIT `create-element-ns(namespace: option<string>, qualified-name, options)`.
    // tairitsu-web calls it with `Some(svg ns)` for every rsx-drawn icon.
    const svg = document_exports.createElementNs(
      "http://www.w3.org/2000/svg",
      "path",
    ) as bigint;

    // MUT:d2-document-create-element-ns — the namespace and the qualified name
    // must reach `document.createElementNS` unchanged, and the result must be a
    // handle in the shared element table (the element ops resolve it later).
    assert.deepEqual(
      calls,
      [["http://www.w3.org/2000/svg", "path"]],
      "MUT:d2-document-create-element-ns — create-element-ns must call document.createElementNS(namespace, qualifiedName)",
    );
    assert.equal(globalThis.__lookupElement(svg).tagName, "path", "the result must be an element handle");

    // WIT `none` for the namespace is the DOM's NULL namespace. Substituting the
    // XHTML namespace would claim a namespace the guest did not ask for.
    document_exports.createElementNs(undefined, "div");
    assert.deepEqual(calls[1], [null, "div"], "MUT:d2-document-create-element-ns — none must stay null");
  } finally {
    if (saved === undefined) delete (globalThis as { document?: unknown }).document;
    else (globalThis as { document?: unknown }).document = saved;
  }
});

// ---------------------------------------------------------------------------
// D3 — tairitsu-web re-resolves an element through a NODE handle
// ---------------------------------------------------------------------------
test("MUT:d3-element-lookup-falls-back-to-node-table — the patch path's node handle resolves as an element", () => {
  // The exact route tairitsu-web's `apply_patches` takes to a child element:
  //   node.getChildNodes -> node-list.item -> element.setAttribute
  // `item` mints a NODE handle for whatever it returns (`runtime/nodeList.ts`),
  // an element included, while `__lookupElement` used to consult the element
  // table only. Every re-render died there.
  const child = {
    nodeType: 1,
    tagName: "SPAN",
    attributes: {} as Record<string, string>,
    setAttribute(name: string, value: string) {
      this.attributes[name] = value;
    },
  };
  const parent = {
    nodeType: 1,
    childNodes: { length: 1, item: (index: number) => (index === 0 ? child : null) },
  };

  const parentHandle = globalThis.__storeElement(parent);
  const listHandle = node_exports.getChildNodes(parentHandle);
  const childHandle = nodeList_exports.item(listHandle, 0);
  assert.equal(typeof childHandle, "bigint", "node-list.item returns a node handle");

  // MUT:d3-element-lookup-falls-back-to-node-table — the mirrored lookup is the
  // fix: `__lookupNode` has always fallen back to the element table, and
  // `__lookupElement` must accept an element reached through the node table.
  element_exports.setAttribute(childHandle, "data-patched", "1");
  assert.equal(
    child.attributes["data-patched"],
    "1",
    "MUT:d3-element-lookup-falls-back-to-node-table — an element handle minted by node-list.item must resolve in __lookupElement",
  );

  // The fallback must not become a blanket "any node is an element": a text
  // handle still has to fail loudly, or a wrong handle would silently read a
  // wrong object's properties.
  const textHandle = globalThis.__storeNode({ nodeType: 3, data: "x" });
  assert.throws(
    () => globalThis.__lookupElement(textHandle),
    /Element handle .* not found/,
    "MUT:d3-element-lookup-falls-back-to-node-table — only nodeType 1 may resolve as an element",
  );
});

// ---------------------------------------------------------------------------
// D8 — a failing `result<_, string>` import must throw a `payload`, not return
// ---------------------------------------------------------------------------
test("MUT:d8-result-error-is-thrown-with-payload — a failed event-target import throws an err payload", () => {
  // jco 1.42 lowers an import's `result<T, E>` from the RETURN VALUE (wrapped as
  // `ok`) and from what the function THROWS (`getErrorPayload`, reproduced
  // verbatim below). Returning the message therefore made it the `ok` payload of
  // `result<u64, string>` and `toUint64` (= `BigInt`) threw
  // "Cannot convert Error adding event listener: … to a BigInt" inside the trap.
  const getErrorPayload = (hasOwnProperty: (key: string) => boolean, error: unknown) => {
    if (error && hasOwnProperty.call(error, "payload")) {
      return (error as { payload: unknown }).payload;
    }
    if (error instanceof Error) throw error;
    return error;
  };
  const missing = 0xdead_beefn; // never stored: the lookup fails
  let thrown: unknown;
  try {
    eventTarget_exports.addEventListener(missing, "click", false);
  } catch (error) {
    thrown = error;
  }

  // MUT:d8-result-error-is-thrown-with-payload — `result<u64, string>`: an error
  // is signalled by THROWING, never by returning the message as the ok value.
  assert.ok(thrown instanceof Error, "MUT:d8-result-error-is-thrown-with-payload — a failure must throw");
  // MUT:d8-result-error-is-thrown-with-payload — and it must own a `payload`:
  // jco re-throws a bare `Error` as a component TRAP instead of encoding the
  // `err` arm, so a plain `throw new Error(message)` is not enough either.
  const payload = getErrorPayload(
    (key) => Object.prototype.hasOwnProperty.call(thrown as object, key),
    thrown,
  );
  assert.equal(
    typeof payload,
    "string",
    "MUT:d8-result-error-is-thrown-with-payload — the thrown value must own a `payload` string",
  );
  assert.match(payload as string, /Element handle .* not found/);

  // The ok arm keeps its meaning: a handle, never a message.
  const element = { nodeType: 1, addEventListener() {} };
  const handle = globalThis.__storeElement(element);
  const listener = eventTarget_exports.addEventListener(handle, "click", false);
  assert.equal(
    typeof listener,
    "bigint",
    "MUT:d8-result-error-is-thrown-with-payload — ok carries the listener handle of result<u64, string>",
  );
});
