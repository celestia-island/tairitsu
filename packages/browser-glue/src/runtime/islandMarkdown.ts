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

/** The installed module, or `undefined` when this host has none. */
function installed(): IslandModule | undefined {
  const modules = globalThis.__TAIRITSU_ISLAND_MODULES__;
  if (!modules) return undefined;
  const candidate = modules.get(ISLAND_PACKAGE);
  // A module NAMESPACE is an object; a callable module is a function. Both are
  // "installed" — whether it is USABLE is decided by the `render` check in the
  // caller, so a wrong shape reports "installed but exports no render()" instead
  // of lying that nothing was installed.
  if (candidate === null || candidate === undefined) return undefined;
  if (typeof candidate !== "object" && typeof candidate !== "function") return undefined;
  return candidate as IslandModule;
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
    try {
      // The island's HTML goes back VERBATIM. The adapter is not a second
      // sanitiser: it would be a policy the island's own review does not cover.
      return { tag: "ok", val: String(island.render(src)) };
    } catch (error) {
      return { tag: "err", val: error instanceof Error ? error.message : String(error) };
    }
  },
};
