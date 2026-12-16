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
const { lookupElement: moduleLookupElement } = await import("../src/runtime/helpers.ts");
const { segmentBase } = await import("../src/runtime/handleSegments.ts");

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
    // Present so a mutation that swaps the two ops dies on the namespace
    // assertion below (the wrong method answers, the recorded namespace does not)
    // instead of on a missing-function TypeError. Anchor: MUT:d2-document-create-element-ns.
    createElement(qualifiedName: string) {
      calls.push(["<createElement>", qualifiedName]);
      return { nodeType: 1, namespaceURI: "http://www.w3.org/1999/xhtml", tagName: qualifiedName };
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
// D8 / S1 — the remove half: WIT takes TWO parameters and must really detach
// ---------------------------------------------------------------------------
test("MUT:remove-event-listener-detaches — the WIT-arity call detaches the listener it names", () => {
  // `_handwritten.wit`: `remove-event-listener: func(target: u64, listener-id: u64)`,
  // and jco passes exactly those two. The implementation used to declare a third
  // `eventType` parameter, so the id arrived as `undefined`, nothing matched, and
  // every call answered **ok** while the DOM listener stayed attached.
  const attached: Array<[string, unknown, unknown]> = [];
  const detached: Array<[string, unknown, unknown]> = [];
  const element = {
    nodeType: 1,
    addEventListener(type: string, handler: unknown, capture: unknown) {
      attached.push([type, handler, capture]);
    },
    removeEventListener(type: string, handler: unknown, capture: unknown) {
      detached.push([type, handler, capture]);
    },
  };
  const handle = globalThis.__storeElement(element);

  const listener = eventTarget_exports.addEventListener(handle, "click", true);
  assert.equal(typeof listener, "bigint", "add-event-listener's ok value is a handle");
  assert.equal(attached.length, 1);

  eventTarget_exports.removeEventListener(handle, listener);

  // MUT:remove-event-listener-detaches — the DOM detachment must use the SAME
  // (type, handler, capture) triple the listener was added with: the type and the
  // handler come from the host's own table, the capture flag was stored at add
  // time because the WIT call does not carry it.
  assert.deepEqual(
    detached,
    [attached[0]],
    "MUT:remove-event-listener-detaches — remove must detach exactly the listener add attached",
  );
  assert.equal(
    globalThis.__listenerHandles.has(listener),
    false,
    "MUT:remove-event-listener-detaches — the host's listener record must be dropped too",
  );
});

test("MUT:remove-event-listener-err-not-ok — an unknown or foreign listener id is an err, not a silent ok", () => {
  // jco reads an import's `result` from the return value (ok) and from what the
  // function throws (`error.payload` = err). A removal that did not happen is a
  // failure, and it must travel as the err arm.
  const getErrorPayload = (error: unknown) =>
    error && Object.prototype.hasOwnProperty.call(error, "payload")
      ? (error as { payload: unknown }).payload
      : error;

  const element = { nodeType: 1, addEventListener() {}, removeEventListener() {} };
  const other = { nodeType: 1, addEventListener() {}, removeEventListener() {} };
  const handle = globalThis.__storeElement(element);
  const otherHandle = globalThis.__storeElement(other);

  // (a) an id this host never minted. Anchor: MUT:remove-event-listener-err-not-ok.
  let unknown: unknown;
  try {
    eventTarget_exports.removeEventListener(handle, 0xdead_beefn);
  } catch (error) {
    unknown = error;
  }
  assert.equal(
    typeof getErrorPayload(unknown),
    "string",
    "MUT:remove-event-listener-err-not-ok — an untracked listener-id must be an err payload",
  );

  // (b) an id that exists, but was registered on ANOTHER element
  const foreign = eventTarget_exports.addEventListener(otherHandle, "click", false);
  let mismatch: unknown;
  try {
    eventTarget_exports.removeEventListener(handle, foreign);
  } catch (error) {
    mismatch = error;
  }
  assert.equal(
    typeof getErrorPayload(mismatch),
    "string",
    "MUT:remove-event-listener-err-not-ok — a listener of another element must be an err payload",
  );
});

test("MUT:wit-arity-matches-implementation — the implemented arity equals the WIT declaration", () => {
  // jco calls an import with exactly the declared parameter list. `Function.length`
  // is compared here against the WIT's declared parameter count, including
  // trailing optional parameters: an omitted TRAILING argument is legal, an
  // EXTRA parameter is not. This is a hard-coded row set (the three adapters
  // below), not a scan: a fourth adapter with a wrong arity is caught by nothing
  // here. Anchor: MUT:wit-arity-matches-implementation.
  assert.deepEqual(
    [
      ["event-target.add-event-listener", 3, eventTarget_exports.addEventListener.length],
      ["event-target.remove-event-listener", 2, eventTarget_exports.removeEventListener.length],
      ["document.create-element-ns", 3, exportsOf("document").createElementNs.length],
    ],
    [
      ["event-target.add-event-listener", 3, 3],
      ["event-target.remove-event-listener", 2, 2],
      ["document.create-element-ns", 3, 3],
    ],
    "MUT:wit-arity-matches-implementation — a runtime adapter's parameter count must equal the WIT's",
  );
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

test("MUT:element-lookup-copies-agree — the two lookupElement copies answer identically", () => {
  // helpers.ts carries TWO implementations of the same contract: the
  // globalThis.__lookupElement the generated glue modules call, and a module-level
  // lookupElement export ("kept in step so the two can never disagree"). Nothing
  // forced that: relaxing ONLY the module-level copy to accept a text node survived
  // the whole suite, because nothing calls it. Both are driven here with the same
  // handles — an element, the non-element types the host can mint (text,
  // comment) plus document and fragment as defence in depth, and an unknown
  // handle — and the refusal has to be the same refusal.
  // Anchor: MUT:element-lookup-copies-agree.
  const elementHandle = globalThis.__storeElement({ nodeType: 1, tagName: "DIV" });
  const textHandle = globalThis.__storeNode({ nodeType: 3, data: "x" });
  // Each fixture carries the properties its real node type carries, so a guard
  // that special-cases a bare { nodeType } object cannot tell the fixture from
  // a genuine document / fragment.
  const commentHandle = globalThis.__storeNode({ nodeType: 8, data: "c", length: 1 });
  const documentHandle = globalThis.__storeNode({ nodeType: 9, nodeName: "#document", childNodes: [] });
  const fragmentHandle = globalThis.__storeNode({ nodeType: 11, nodeName: "#document-fragment", childNodes: [] });
  // A number no handle of this instance names, but still in the element/node
  // SEGMENT: a sentinel outside the slice would be refused by the segment guard
  // and the equality below would stop testing what it names (both copies still
  // agree, but on the wrong refusal). `0xfeed_facen` is `>= 2^27`, i.e.
  // segment 31 — see `handleSegments.ts`.
  const missingHandle = 0x07fe_facen;
  // A handle from ANOTHER table's segment — the node-list slice. Both copies
  // must refuse it with the segment sentence, not with the "not found" shape
  // they use for an in-segment miss: deleting either copy's `requireSegment`
  // leaves the other cases below green, because those all live in the
  // element/node slice and a missing guard simply falls through to "not found".
  // MUT:segment-element-twin-guard
  const foreignHandle = segmentBase(0n, "nodeList") + 1n;

  assert.equal(
    moduleLookupElement(elementHandle),
    globalThis.__lookupElement(elementHandle),
    "MUT:element-lookup-copies-agree — both copies must resolve an element handle to the same object",
  );

  const cases: Array<[string, bigint]> = [
    ["a text handle", textHandle],
    ["a comment handle", commentHandle],
    ["a document handle", documentHandle],
    ["a fragment handle", fragmentHandle],
    ["an unknown handle", missingHandle],
  ];
  // The foreign-segment handle is judged separately: its expected refusal is the
  // SEGMENT sentence (not "Element handle N not found"), and it is the only case
  // here that reaches `requireSegment` at all.
  {
    const expected = `handle ${foreignHandle} is not an element/node handle (wrong segment)`;
    const outcome = (lookup: (h: bigint) => unknown) => {
      try {
        return { resolved: lookup(foreignHandle) };
      } catch (error) {
        return { refused: (error as Error).message };
      }
    };
    assert.deepEqual(
      outcome(moduleLookupElement),
      { refused: expected },
      "MUT:segment-element-twin-guard — the module copy must refuse a foreign-segment handle by segment",
    );
    assert.deepEqual(
      outcome(globalThis.__lookupElement),
      { refused: expected },
      "MUT:segment-element-twin-guard — the global copy must refuse a foreign-segment handle by segment",
    );
  }
  for (const [label, handle] of cases) {
    const outcome = (lookup: (h: bigint) => unknown) => {
      try {
        return { resolved: lookup(handle) };
      } catch (error) {
        return { refused: String(error) };
      }
    };
    const moduleSide = outcome(moduleLookupElement);
    const globalSide = outcome(globalThis.__lookupElement);
    assert.deepEqual(
      moduleSide,
      globalSide,
      "MUT:element-lookup-copies-agree — " + label + " must be answered the same way by both copies",
    );
    assert.deepEqual(
      moduleSide,
      { refused: "Error: Element handle " + handle + " not found" },
      "MUT:element-lookup-copies-agree — " + label + " is not an element and must stay a loud refusal",
    );
  }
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
  // Not stored anywhere, and inside the element/node slice of the handle space
  // so the failure is the lookup's own "not found" — the number the assert below
  // names. MUT:d8-result-error-is-thrown-with-payload
  const missing = 0x07ad_beefn;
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

  // The ok arm keeps its meaning: a handle, never a message. Anchor: MUT:d8-result-error-is-thrown-with-payload.
  const element = { nodeType: 1, addEventListener() {} };
  const handle = globalThis.__storeElement(element);
  const listener = eventTarget_exports.addEventListener(handle, "click", false);
  assert.equal(
    typeof listener,
    "bigint",
    "MUT:d8-result-error-is-thrown-with-payload — ok carries the listener handle of result<u64, string>",
  );
});
