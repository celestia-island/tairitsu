// `media-query-list` — host side of the WIT interface of the same name.
//
// The list objects are created by `window.match-media` (see `window.ts`) and
// live in the per-instance `__mediaQueryListHandles` table, exactly like every
// other handle in this runtime (W4: a destroyed instance's handles stop
// resolving).
//
// `add-listener` / `remove-listener` are the deprecated `MediaQueryListListener`
// shape WIT declares: `callback` is an opaque id the guest mints, and the host
// answers through the guest's `media-query-list-callbacks` world export
// (`on-change(callback-id, matches)`). That bridge is the same one the resize /
// mutation observers use in `platformHelpers.ts`, so a component that changed
// its media preference is told — it is not expected to poll `matches`.
//
// `onchange` (getter/setter, `u64`) is NOT event-handler machinery: WIT models
// both `add-listener` and `onchange` as callbacks, and the guest's own
// `wit_platform.rs` keeps them in the same callback registry. `set-onchange`
// with `0` therefore clears the slot; a non-zero id is registered as the list's
// single change callback.

import { lookupIn } from "./handleSegments.ts";

/** Thrown when a handle does not name a live MediaQueryList of this instance. */
export function requireMediaQueryList(handle: bigint): MediaQueryList {
  // Segment check first (issue #249): a number another table minted is refused
  // before this table is read, so a stale/foreign handle cannot answer as a
  // list no matter what the table holds. Two refusals, two messages — a
  // "not found" that swallowed the segment one would make the guard untestable.
  // MUT:segment-media-query-guard
  const list = lookupIn(globalThis.__mediaQueryListHandles, handle, "mediaQueryList");
  if (!list) throw new Error("MediaQueryList handle " + handle + " not found");
  return list;
}

/**
 * The guest's `media-query-list-callbacks` export, when the guest provides it.
 *
 * `__wasmExports` is the transpiled wrapper's export namespace, and jco turns
 * the WIT kebab name `on-change` into the JS identifier `onChange` — NOT
 * `on_change`. Verified with `jco types` on a two-parameter
 * `on-change: func(callback-id: u64, matches: bool)` world:
 * `export function onChange(callbackId: bigint, matches: boolean): void;`.
 * The sibling bridges in `platformHelpers.ts` had the same defect: 42 reads were
 * wrong when this change started, `on_mutation` for the WIT func `on-mutate`
 * among them. They now read the jco name and nothing else — a snake fallback was
 * removed tree-wide because jco never emits one, so every `?? on_snake` arm was
 * text that could not run. `scripts/check_wit_ops.py` walks every
 * `__wasmExports[…]?.<prop>` dispatch — including one reached through a helper
 * like `callbacks()` above — so the next wrong name fails a gate instead of
 * quietly dropping a callback.
 */
interface MediaQueryListCallbacks {
  onChange?: (callbackId: bigint, matches: boolean) => void;
}

function callbacks(): MediaQueryListCallbacks | undefined {
  return globalThis.__wasmExports?.["tairitsu-browser:full/media-query-list-callbacks@0.2.0"];
}

/**
 * Report a change to one guest callback id.
 *
 * A throwing guest callback must not escape into the DOM event loop: that would
 * turn one component bug into an unhandled page error on every media flip. It
 * is logged instead, matching the event bridge in `eventTarget.ts`.
 */
export function dispatchChange(callbackId: bigint, matches: boolean): void {
  const guest = callbacks();
  // `onChange` only: jco emits the camelCase of `on-change` and nothing else, so
  // an `?? on_change` arm here would be text that can never run.
  const handler = guest?.onChange;
  if (!handler) return;
  try {
    handler(callbackId, matches);
  } catch (error) {
    console.error("[tairitsu-glue] media-query-list change dispatch error:", error);
  }
}

export const mediaQueryList_exports = {
  getMedia(self: bigint): string {
    return requireMediaQueryList(self).media;
  },

  getMatches(self: bigint): boolean {
    return requireMediaQueryList(self).matches;
  },

  addListener(self: bigint, callback?: bigint): void {
    const list = requireMediaQueryList(self);
    if (callback === undefined) return;
    const callbackId = callback;
    // Re-adding the same id must not stack a second DOM listener: the DOM's
    // `addListener` is set-shaped for an identical listener, and `onchange` is
    // registered through this same path, so a stacked attachment would fire the
    // guest twice and leak one handler past `removeListener` (which can only
    // delete what the map still names).
    const existing = globalThis.__mediaQueryListListeners?.get(self)?.get(callbackId);
    if (existing) list.removeEventListener("change", existing);
    const handler = (event: MediaQueryListEvent) => {
      // The event object is the truth for THIS transition; re-reading
      // `list.matches` here could already describe a later flip.
      dispatchChange(callbackId, event.matches);
    };
    list.addEventListener("change", handler);
    let listeners = globalThis.__mediaQueryListListeners?.get(self);
    if (!listeners) {
      listeners = new Map();
      globalThis.__mediaQueryListListeners?.set(self, listeners);
    }
    listeners.set(callbackId, handler);
    // W4: owned by the instance, removed on dispose.
    //
    // The reclaim entry's IDENTITY is (list, callback id) — a list may carry
    // several distinct listeners at once, so keying on (target, type) alone
    // would collapse them into one entry and leave the extra handler attached
    // past dispose, which is a disposed instance still receiving callbacks.
    // Re-registering the SAME id replaces its entry rather than appending a
    // second one (the set is walked on every dispose).
    const reclaimables = globalThis.__TAIRITSU_CURRENT__?.().reclaimables.listeners;
    if (reclaimables) {
      for (const existingEntry of reclaimables) {
        if (
          existingEntry.target === list &&
          existingEntry.type === "change" &&
          (existingEntry as { callbackId?: bigint }).callbackId === callbackId
        ) {
          reclaimables.delete(existingEntry);
        }
      }
      reclaimables.add({
        target: list,
        type: "change",
        handler: handler as unknown as EventListener,
        options: undefined,
        // Read by dispose() only as an identity tag; `Reclaimables` types the
        // entry structurally, so the extra field rides along.
        callbackId,
      } as { target: EventTarget; type: string; handler: EventListener; options?: boolean });
    }
  },

  removeListener(self: bigint, callback?: bigint): void {
    const list = requireMediaQueryList(self);
    if (callback === undefined) return;
    const listeners = globalThis.__mediaQueryListListeners?.get(self);
    const handler = listeners?.get(callback);
    if (!handler) return;
    list.removeEventListener("change", handler);
    listeners?.delete(callback);
  },

  getOnchange(self: bigint): bigint {
    // Through `requireMediaQueryList` so the SEGMENT guard runs first: this
    // getter answers `0n` (the WIT "unset" value) on a miss, and a foreign
    // number that also read as `0n` would make a wrong-table handle look like a
    // live list with no callback. MUT:segment-media-query-guard
    requireMediaQueryList(self);
    return globalThis.__mediaQueryListOnchange?.get(self) ?? 0n;
  },

  setOnchange(self: bigint, value: bigint): void {
    const list = requireMediaQueryList(self);
    const previous = globalThis.__mediaQueryListOnchange?.get(self);
    if (previous !== undefined && previous !== 0n) {
      mediaQueryList_exports.removeListener(self, previous);
    }
    if (value === 0n) {
      globalThis.__mediaQueryListOnchange?.delete(self);
      return;
    }
    mediaQueryList_exports.addListener(self, value);
    globalThis.__mediaQueryListOnchange?.set(self, value);
  },
};
