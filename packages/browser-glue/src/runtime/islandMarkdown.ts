/**
 * `@tairitsu-glue/island-markdown` — the WIT face of the markdown island.
 *
 * The island itself is a FRAMEWORK-AGNOSTIC JavaScript module
 * (`@tairitsu-island/markdown`) that owns markdown parsing and HTML sanitising.
 * This file is the shim between the WIT import and that module, and nothing
 * else: it carries no markdown, no HTML and no sanitising policy, so the two
 * renderers that will consume the island (a wasm guest through this WIT, and a
 * framework component importing the module directly) cannot drift into two
 * implementations. Adding library semantics here would recreate exactly the
 * duplicate this island exists to delete.
 *
 * WHY A REGISTRY AND NOT AN `import`: WIT `render` is synchronous, so an island
 * has to be resolvable without awaiting a dynamic `import()`. The host installs
 * the module in `globalThis.__TAIRITSU_ISLAND_MODULES__` under the specifier
 * below — the same shape the boot already uses for the WASI shim
 * (`globalThis.__wasiShimModules`, resolved once and read synchronously). A bare
 * static import would instead make the whole glue runtime unloadable on every
 * host that has not installed the island, which is the opposite of a named
 * refusal.
 *
 * WHO WRITES THAT TABLE — this is the half a reader of the adapter alone cannot
 * see, and a read with no writer is a feature that silently never works:
 *
 *   * `packages/packager/src/wasm/boot.template.js` exposes
 *     `globalThis.__TAIRITSU_ISLANDS__.install(…)`, and publishes an empty table
 *     before the wrapper is imported so the read always has a table to consult;
 *   * `packages/npm/tairitsu-host-client/src/index.ts` exports the same
 *     `installIslands()` and its `loadComponent({ islands })` option is the
 *     supported door for a host that loads the component itself.
 *
 * Both normalize to a `Map` keyed by package specifier and drop absent entries,
 * so "not installed" always means the module is really absent. Both accept a
 * `Map` or a plain object, because both are shapes a host reaches for.
 *
 * There is deliberately NO declaration-file channel (`capabilities.islands`): the
 * capability declaration arrives as JSON, JSON cannot carry a function, and a
 * module routed through it would install as `{}` and make this adapter answer
 * "is installed but exports no render()" forever — a permanent err naming the
 * wrong cause. Only doors that can carry CODE install islands.
 *
 * HONEST BOUNDARY: an island is HOST-SIDE JavaScript, not a wasm component, and
 * it is NOT capability-sandboxed. Granting this interface grants the code behind
 * it the page's full rights (network, storage, DOM). What the grant buys is one
 * auditable implementation plus a dependency gate — never isolation.
 */

/** The specifier the island ships under; the hikari half implements this package. */
const ISLAND_PACKAGE = "@tairitsu-island/markdown";

/**
 * jco's `result<string, string>` shape for a host import: an ok arm carries the
 * HTML, an err arm carries the failure text. Same convention as the existing
 * `result<string, string>` ops (`eventTarget.ts` explains the lowering;
 * `packages/npm/celestia-tairitsu-web-glue/src/glue-platform.ts` returns the same
 * `{ tag, val }` object for the file-reader pair).
 */
type IslandResult = { tag: "ok"; val: string } | { tag: "err"; val: string };

/** The one member this adapter calls. Everything else is the island's business. */
interface IslandModule {
  render(src: string): unknown;
}

/**
 * The installed module, or `undefined` when this host has none.
 *
 * Every dereference of the host-provided table happens inside the guard: a host
 * that assigned a plain object (`{}`) or an array to the global — a typo in a
 * host's install path is all it takes — would otherwise throw
 * `modules.get is not a function` out of a wasm import, which is a TRAP: the
 * guest loses the reason entirely. "This host ships no usable island" is a
 * reportable state, so it is reported.
 */
function installed(): IslandModule | undefined {
  try {
    const modules = globalThis.__TAIRITSU_ISLAND_MODULES__;
    if (!modules) return undefined;
    // A `Map` is the normalized shape both installers write, but a host that
    // modelled this on `globalThis.__wasiShimModules` (a plain object literal,
    // see `boot.template.js`) would assign an object — and `.get` on that is a
    // `TypeError` thrown out of a wasm import, i.e. a trap. Read BOTH shapes so
    // the mistake is tolerated instead of becoming an unreadable failure; a value
    // that is neither is reported as "not installed" by the caller.
    let candidate: unknown;
    if (typeof modules.get === "function") {
      candidate = modules.get(ISLAND_PACKAGE);
    } else if (typeof modules === "object") {
      candidate = (modules as unknown as Record<string, unknown>)[ISLAND_PACKAGE];
    } else {
      return undefined;
    }
    // Only two shapes can carry a `render` export: a module NAMESPACE (an object)
    // and a callable module (a function). Anything else installed under the
    // specifier — a string, a number, `null` — is not "a module with the wrong
    // members", it is not a module at all, so it reads as absent and the caller's
    // "is not installed" is the honest answer. An OBJECT or FUNCTION that lacks
    // `render` is different and is reported as such by the caller, because there
    // the install really happened and the diagnosis is "exports no render()".
    if (candidate === null || candidate === undefined) return undefined;
    if (typeof candidate !== "object" && typeof candidate !== "function") return undefined;
    return candidate as IslandModule;
  } catch {
    return undefined;
  }
}

export const islandMarkdown_exports = {
  /**
   * `render(src: string) -> result<string, string>`.
   *
   * ONE parameter, and that count is load-bearing: WIT declares one and jco
   * passes exactly that positionally, so `scripts/check_wit_arity.py` measures
   * `Function.length` here. A second parameter would bind a guest argument to the
   * wrong name and leave it `undefined` (#224). Widen the WIT before widening
   * this signature.
   */
  render(src: string): IslandResult {
    const island = installed();
    if (island === undefined) {
      // `err`, never `ok("")`: an empty success renders as a blank card the
      // guest cannot tell apart from an empty document.
      return { tag: "err", val: `${ISLAND_PACKAGE} is not installed` };
    }
    if (typeof island.render !== "function") {
      return { tag: "err", val: `${ISLAND_PACKAGE} is installed but exports no render()` };
    }
    let html: unknown;
    try {
      html = island.render(src);
    } catch (error) {
      return { tag: "err", val: error instanceof Error ? error.message : String(error) };
    }
    // The WIT return is `result<string, string>`, so a non-string is a contract
    // violation, not something to coerce: `String(undefined)` is "undefined" and
    // `String(42)` is "42", both of which would cross the boundary as a
    // successful render of the literal text. The ok arm is reserved for HTML the
    // island really produced.
    if (typeof html !== "string") {
      return { tag: "err", val: `${ISLAND_PACKAGE} returned ${typeof html}, not a string` };
    }
    // An EMPTY string is a legitimate render (an empty document) and is returned
    // as ok: the guest asked for HTML and that is HTML. The failure cases are all
    // the err arm above, so "empty ok" only ever means "nothing to render".
    //
    // The island's HTML goes back VERBATIM. The adapter is not a second
    // sanitiser: it would be a policy the island's own review does not cover.
    return { tag: "ok", val: html };
  },
};
