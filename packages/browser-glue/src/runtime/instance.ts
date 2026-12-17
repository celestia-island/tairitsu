// W4: handle state is PER INSTANCE, not per page.
//
// Before W4 every handle table (`__elementHandles`, `__eventHandles`, the
// `__next*` counters, …) lived on `globalThis` as a mutable Map/Set. Two
// components booted on one page then shared one table: handles crossed
// instances, a destroyed instance left its listeners/observers/timers behind,
// and nothing could be authorized per instance (§0 B1).
//
// The migration keeps the *call sites* unchanged: the glue (and the code
// the build-time glue modules) still writes `globalThis.__elementHandles.set(…)`,
// but those names are now ACCESSOR PROPERTIES that forward to the current
// instance's own tables. Nothing mutable is stored on `globalThis` any more —
// it only holds the pointer to the current instance and the instance registry.
//
// Lifecycle: `createInstance()` → `setCurrentInstance()` → the guest runs →
// `disposeInstance()` clears the tables, the timers, the observers and the
// listeners, so any handle from that instance stops resolving (the existing
// lookups throw "…handle N not found", which is the contract W4 pins).

import { type HandleSegmentName, segmentBase } from "./handleSegments.ts";

/**
 * The bit that puts a canvas draw-context handle in a segment of its own.
 *
 * `seed` is `id << 32n`, so every per-table counter that starts at `seed`
 * mints numbers in the SAME low-32-bit range: the first element handle and the
 * first draw context both came out as `seed`, and the collision was observable
 * in both directions — `__lookupElement(contextHandle)` answered the root
 * element, and `canvas-rect.fillRect(rootElementHandle, …)` drove the canvas.
 *
 * Bit 31 splits the seed's own 2^32 range in two: the element/node counter
 * (bit 31 clear) and the canvas context counter (bit 31 set) cannot mint the
 * same number while either stays under 2^31 handles. `lookupCanvasContext`
 * and `__lookupElement` also refuse a handle from the wrong segment, so the
 * two tables cannot read each other's numbers even if one counter did reach
 * the boundary.
 *
 * After the segment split this bit is `HANDLE_SEGMENTS.canvas` (slice 16): the
 * canvas counter is seeded by `segmentBase(seed, "canvas")`, which equals
 * `seed | CANVAS_CONTEXT_HANDLE_BIT` for every seed — see
 * `MUT:segment-canvas-seam`. The constant stays exported for the tests that
 * pin the bit directly (`webgl.test.ts`, `canvas-adapters.test.ts`,
 * `node-identity.test.ts`; `handle-segments.test.ts` builds its own literal);
 * since #263 the runtime readers (`canvasShared.ts`, `helpers.ts`) test the
 * slice through `handleSegment`, not this bit.
 */
export const CANVAS_CONTEXT_HANDLE_BIT: bigint = 1n << 31n;

/** The mutable tables one instance owns. */
export interface InstanceTables {
  elementHandles: Map<bigint, unknown>;
  documentHandles: Map<bigint, unknown>;
  nodeHandles: Map<bigint, unknown>;
  textHandles: Map<bigint, unknown>;
  mutationRecordHandles: Map<bigint, unknown>;
  resizeObserverEntryHandles: Map<bigint, unknown>;
  resizeObserverSizeHandles: Map<bigint, unknown>;
  domRectHandles: Map<bigint, unknown>;
  nodeListHandles: Map<bigint, unknown>;
  cssStyleDeclarationHandles: Map<bigint, unknown>;
  mediaQueryListHandles: Map<bigint, unknown>;
  // Canvas DRAW CONTEXTS (`canvasShared.ts`): a `CanvasRenderingContext2D` is
  // reached by three WIT interfaces at once (`canvas-rect`,
  // `canvas-fill-stroke-styles`, and the `get-context` that minted it), so it
  // cannot ride the element table without every element reader in
  // `platformHelpers.ts` answering a context as if it were an Element.
  canvasContextHandles: Map<bigint, unknown>;
  // WebGL CONTEXTS AND OBJECTS (`webglShared.ts`): the whole handwritten `webgl`
  // interface — contexts, shaders, programs, buffers, uniform locations — in one
  // table with its own segment, for the same reason the 2D contexts left the
  // element table: an element reader must never answer a GL object as an Element.
  webglObjectHandles: Map<bigint, unknown>;
  // `add-listener` handlers by (list handle → callback id) and the id `onchange`
  // is bound to, so `removeListener` / `dispose` can detach what was attached.
  mediaQueryListListeners: Map<bigint, Map<bigint, (event: MediaQueryListEvent) => void>>;
  mediaQueryListOnchange: Map<bigint, bigint>;
  listenerHandles: Map<bigint, unknown>;
  tairitsuScrollListeners: Map<bigint, unknown>;
  // Page-global indexes that hand handles between instances if they stay
  // shared: the element→handle reverse index and the (element,type)→listener
  // cache used by the dispatch bridge.
  elementReverseMap: Map<unknown, unknown> | undefined;
  listenerByElement: Map<unknown, unknown>;
  tairitsuResizeListeners: Map<bigint, unknown>;
  tairitsuWsCallbacks: Map<bigint, unknown>;
  subEventHandles: WeakMap<object, bigint>;
  // Reverse identity for the node/text DOMAINS: one DOM node OBJECT -> the one
  // handle it has for this instance's lifetime (`helpers.ts`). Keyed by the
  // object, never by tag/nodeName, so two same-tag siblings stay two handles.
  // The forward tables hold the node strongly, so an entry lives exactly as long
  // as a handle that names it.
  nodeIdentity: WeakMap<object, bigint>;
  // Timer / animation / websocket state bags: their ids are handed to the guest,
  // so a shared bag lets one instance cancel another's timer.
  timerState: { timeoutCallbacks: Map<number, number>; intervalCallbacks: Map<number, number>; nextTimeoutId: number };
  animState: { animationCallbacks: Map<number, unknown>; nextAnimationId: number };
  wsState: { nextCallbackId: number };
  eventHandles: Map<bigint, unknown>;
  dispatchingEvents: Set<string>;
}

/** Anything the instance owns that must be undone / cleared on dispose. */
interface Reclaimables {
  timers: Set<ReturnType<typeof globalThis.setTimeout>>;
  intervals: Set<ReturnType<typeof globalThis.setInterval>>;
  frames: Set<number>;
  sockets: Set<{ close(): void }>;
  observers: Set<{ disconnect(): void }>;
  listeners: Set<{
    target: EventTarget;
    type: string;
    handler: EventListener;
    options?: boolean | AddEventListenerOptions;
  }>;
}

export class TairitsuInstance {
  static nextId = 1;

  readonly id: number = TairitsuInstance.nextId++;
  readonly tables: InstanceTables = {
    elementHandles: new Map(),
    documentHandles: new Map(),
    nodeHandles: new Map(),
    textHandles: new Map(),
    mutationRecordHandles: new Map(),
    resizeObserverEntryHandles: new Map(),
    resizeObserverSizeHandles: new Map(),
    domRectHandles: new Map(),
    nodeListHandles: new Map(),
    cssStyleDeclarationHandles: new Map(),
    mediaQueryListHandles: new Map(),
    canvasContextHandles: new Map(),
    webglObjectHandles: new Map(),
    mediaQueryListListeners: new Map(),
    mediaQueryListOnchange: new Map(),
    listenerHandles: new Map(),
    tairitsuScrollListeners: new Map(),
    elementReverseMap: undefined as unknown as Map<unknown, unknown>,
    listenerByElement: new Map(),
    tairitsuResizeListeners: new Map(),
    tairitsuWsCallbacks: new Map(),
    subEventHandles: new WeakMap(),
    nodeIdentity: new WeakMap(),
    timerState: { timeoutCallbacks: new Map(), intervalCallbacks: new Map(), nextTimeoutId: 1 },
    animState: { animationCallbacks: new Map(), nextAnimationId: 1 },
    wsState: { nextCallbackId: 1 },
    eventHandles: new Map(),
    dispatchingEvents: new Set(),
  };

  /**
   * The `__next*` counters, also per instance. `nextHandle` is seeded from the
   * instance id so handle NUMBERS never collide across instances: with a bare
   * per-instance `1n` counter, a handle minted by B would silently resolve to
   * A's object of the same number instead of failing as "not found". Handles
   * stay bigints; the seed is module state, not `globalThis` state.
   */
  readonly seed: bigint = BigInt(this.id) << 32n;
  /**
   * Every counter starts at its OWN table's segment (`handleSegments.ts`), not
   * at the bare seed.
   *
   * With all counters starting at `seed`, the first handle of every table was
   * the SAME number in one instance: `__lookupElement` answered the root element
   * for a node-list handle, and every direct `get` on the wrong table resolved
   * to a live object of another type (issue #249).
   *
   * The whole bag — its KEY SET and every initial value — is generated by
   * `counterSeeds()` from `COUNTER_SEGMENTS` alone. `CounterBag` is the TYPE of
   * that bag and `COUNTER_SEGMENTS` is typed `Record<keyof CounterBag, …>`, so
   * the compiler refuses a counter without a segment and a segment row for a
   * counter the type does not have. Nothing else lists the counters: `dispose()`
   * resets through the same map, so an initialiser and a reset cannot disagree.
   *
   * #248's `nextCanvasContext` is one of those counters now: it starts at
   * `segmentBase(seed, "canvas")` — bit 31, the value that branch wrote by hand.
   */
  counters: CounterBag = counterSeeds(this.seed);

  readonly reclaimables: Reclaimables = {
    timers: new Set(),
    intervals: new Set(),
    frames: new Set(),
    sockets: new Set(),
    observers: new Set(),
    listeners: new Set(),
  };

  /** Set by `disposeInstance`; a disposed instance is never usable again. */
  disposed = false;

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;

    for (const table of Object.values(this.tables)) {
      // WeakMaps cannot be cleared and a lazy table may be absent yet; the
      // instance itself is dropped, so skipping both is the right reclaim.
      if (table && typeof (table as { clear?: () => void }).clear === "function") {
        (table as { clear: () => void }).clear();
      }
    }

    for (const timer of this.reclaimables.timers) globalThis.clearTimeout(timer);
    for (const interval of this.reclaimables.intervals) globalThis.clearInterval(interval);
    for (const frame of this.reclaimables.frames) globalThis.cancelAnimationFrame(frame);
    for (const socket of this.reclaimables.sockets) {
      try {
        socket.close();
      } catch {
        // A socket that already closed must not block the rest of the reclaim.
      }
    }
    for (const observer of this.reclaimables.observers) {
      try {
        observer.disconnect();
      } catch {
        // A disconnect that throws must not block the rest of the reclaim.
      }
    }
    for (const { target, type, handler, options } of this.reclaimables.listeners) {
      try {
        target.removeEventListener(type, handler, options);
      } catch {
        // Same: a stale target must not abort the reclaim.
      }
    }

    this.reclaimables.timers.clear();
    this.reclaimables.intervals.clear();
    this.reclaimables.frames.clear();
    this.reclaimables.sockets.clear();
    this.reclaimables.observers.clear();
    this.reclaimables.listeners.clear();

    // Every counter resets to the instance's own seed, so a disposed instance
    // cannot hand out a number another instance already used — INCLUDING the
    // segment it belongs to. Resetting to the bare seed would put every counter
    // back in the element/node slice and reopen the collision this file's
    // `counters` initialiser closes, but only after the first dispose (the
    // failure shape that survives a suite which never disposes an instance).
    //
    // The canvas counter (#248) resets through the same map: its row is
    // "canvas", so it lands back on bit 31 rather than the bare seed — the case
    // #248 handled with its own ternary, now one line for every counter.
    for (const key of Object.keys(this.counters) as (keyof typeof this.counters)[]) {
      this.counters[key] = segmentBase(this.seed, COUNTER_SEGMENTS[key]);
    }

    // WeakMaps cannot be cleared, so the loop above skips them. The reverse
    // identity table is the one WeakMap whose STALENESS would be observable: a
    // hit would answer with a handle whose forward entry was just dropped above.
    // Replacing it means a disposed instance mints (and then fails as "not
    // found" through the forward tables) instead of reusing a dead number.
    this.tables.nodeIdentity = new WeakMap();

    // The state bags hold ids and callbacks too; clear them with the tables.
    this.tables.timerState.timeoutCallbacks.clear();
    this.tables.timerState.intervalCallbacks.clear();
    this.tables.timerState.nextTimeoutId = 1;
    this.tables.animState.animationCallbacks.clear();
    this.tables.animState.nextAnimationId = 1;
    this.tables.wsState.nextCallbackId = 1;
  }
}

/** Every instance the page has created and not yet disposed. */
const instances = new Set<TairitsuInstance>();
let current: TairitsuInstance | null = null;
/**
 * The instance currently OWNING the page's single global glue surface. W4's
 * explicit contract: one active guest per page. A second `claimGuest` while
 * another instance holds the surface is REFUSED — silently displacing the
 * running component (which is what a bare `setCurrent` did) is a bug, not a
 * behaviour. Per-call instance binding, which would lift this, is W6's input.
 */
let activeGuest: TairitsuInstance | null = null;

export class GuestAlreadyActiveError extends Error {
  constructor(active: TairitsuInstance, requested: TairitsuInstance) {
    super(
      `another component already owns this page's glue surface (instance ${active.id}); ` +
        `refusing to boot instance ${requested.id} over it — dispose the running component first`,
    );
    this.name = "GuestAlreadyActiveError";
  }
}

/** Take the page's glue surface for `instance`; throws if another holds it. */
export function claimGuest(instance: TairitsuInstance): void {
  if (activeGuest && activeGuest !== instance && !activeGuest.disposed) {
    throw new GuestAlreadyActiveError(activeGuest, instance);
  }
  activeGuest = instance;
  current = instance;
}

/** Give the surface back (called by dispose; idempotent). */
export function releaseGuest(instance: TairitsuInstance): void {
  if (activeGuest === instance) {
    activeGuest = null;
    if (current === instance) current = null;
  }
}

export function createInstance(): TairitsuInstance {
  const instance = new TairitsuInstance();
  instances.add(instance);
  return instance;
}

export function currentInstance(): TairitsuInstance {
  if (!current) {
    // A glue call before any instance exists (e.g. a module imported for its
    // side effects) still needs tables; give it the page's default instance.
    current = createInstance();
  }
  return current;
}

export function setCurrentInstance(instance: TairitsuInstance | null): TairitsuInstance | null {
  const previous = current;
  current = instance;
  return previous;
}

/** Run `fn` with `instance` as the current one (restores the previous). */
export function withInstance<T>(instance: TairitsuInstance, fn: () => T): T {
  const previous = setCurrentInstance(instance);
  try {
    return fn();
  } finally {
    setCurrentInstance(previous);
  }
}

/**
 * Dispose one instance. Returns false when it was already gone, so callers can
 * report a double-stop instead of silently succeeding.
 */
export function disposeInstance(instance: TairitsuInstance): boolean {
  if (!instances.delete(instance)) return false;
  if (current === instance) current = null;
  releaseGuest(instance);
  instance.dispose();
  return true;
}

/** The live instances (diagnostics / the isolation test). */
export function listInstances(): TairitsuInstance[] {
  return [...instances];
}

// ── compat surface ─────────────────────────────────────────────────────────
//
// Names the glue and the generated module code keep using. They are defined as
// accessors so a read or a write lands in the CURRENT instance's tables: the
// call sites stay untouched, and `globalThis` holds no mutable handle state.

const TABLE_NAMES = [
  "__elementHandles",
  "__documentHandles",
  "__nodeHandles",
  "__textHandles",
  "__mutationRecordHandles",
  "__resizeObserverEntryHandles",
  "__resizeObserverSizeHandles",
  "__domRectHandles",
  "__nodeListHandles",
  "__cssStyleDeclarationHandles",
  "__mediaQueryListHandles",
  "__canvasContextHandles",
  "__webglObjectHandles",
  "__mediaQueryListListeners",
  "__mediaQueryListOnchange",
  "__listenerHandles",
  "__tairitsuScrollListeners",
  "__elementReverseMap",
  "__listenerByElement",
  "__tairitsuResizeListeners",
  "__tairitsuWsCallbacks",
  "__subEventHandles",
  "__nodeIdentity",
  "__eventHandles",
  "__dispatchingEvents",
] as const;

/**
 * The counters one instance owns — the TYPE of the whole counter bag.
 *
 * Declared so `COUNTER_SEGMENTS` and `counterSeeds()` cannot become two lists:
 * the segment map is `Record<keyof CounterBag, …>` (exhaustive — a counter
 * without a segment does not compile, and a row for a counter this type lacks
 * does not either), and `counterSeeds()` returns exactly this shape.
 *
 * `nextCanvasContext` is #248's counter (that branch has merged): its field,
 * its row below and its `__nextCanvasContext` delegate are all here, so the
 * canvas counter is seeded and reset through this map like every other — no
 * hand-written `seed | CANVAS_CONTEXT_HANDLE_BIT` special case survives.
 */
export interface CounterBag {
  nextHandle: bigint;
  nextMutationRecord: bigint;
  nextResizeObserverEntry: bigint;
  nextResizeObserverSizeHandle: bigint;
  nextDomRectHandle: bigint;
  nextNodeList: bigint;
  nextCssStyleDeclarationHandle: bigint;
  nextMediaQueryListHandle: bigint;
  nextListenerHandle: bigint;
  nextEventHandle: bigint;
  nextCanvasContext: bigint;
  nextWebglObject: bigint;
}

/**
 * Which segment each counter mints in (`handleSegments.ts`).
 *
 * The ONE table the initialiser (`counterSeeds`) and `dispose()` both read, so a
 * counter's start value and its reset value cannot drift apart. Typed against
 * `CounterBag`, so this map and the bag's key set are the same set by
 * construction — the compiler is the reconciliation, not a test.
 */
export const COUNTER_SEGMENTS: Record<keyof CounterBag, HandleSegmentName> = {
  nextHandle: "element",
  nextMutationRecord: "mutationRecord",
  nextResizeObserverEntry: "resizeObserverEntry",
  nextResizeObserverSizeHandle: "resizeObserverSize",
  nextDomRectHandle: "domRect",
  nextNodeList: "nodeList",
  nextCssStyleDeclarationHandle: "cssStyleDeclaration",
  nextMediaQueryListHandle: "mediaQueryList",
  nextListenerHandle: "listener",
  nextEventHandle: "event",
  // #248's counter, in the slice that branch reserves (`HANDLE_SEGMENTS.canvas`).
  nextCanvasContext: "canvas",
  // The `webgl` interface's one table (`webglShared.ts`), in slice 17 — the
  // first free slice above the bit-31-clean band (16 is canvas; safe: the readers test the slice).
  nextWebglObject: "webgl",
};

/**
 * Build the counter bag: every counter, each seeded into its own segment. The
 * ONE place an initial value is written.
 *
 * The key set comes from `COUNTER_SEGMENTS` and the result is checked against
 * `CounterBag` by the return type, so the map, the type and this function are
 * one description. No filter list, and therefore no second hand-written set to
 * fall out of step.
 */
function counterSeeds(seed: bigint): CounterBag {
  const seeds = {} as CounterBag;
  for (const [name, segment] of Object.entries(COUNTER_SEGMENTS)) {
    seeds[name as keyof CounterBag] = segmentBase(seed, segment);
  }
  return seeds;
}

/**
 * The `globalThis.__next*` accessor names.
 *
 * A second list by necessity — the delegate installer needs NAMES, and a runtime
 * loop cannot turn a type into identifiers — so it is reconciled by
 * `test/handle-segments.test.ts` instead of by the compiler: that test asserts
 * `COUNTER_NAMES` is exactly the `__`-prefixed form of `Object.keys`
 * on a live instance's counter bag.
 */
export const COUNTER_NAMES = [
  "__nextHandle",
  "__nextMutationRecord",
  "__nextResizeObserverEntry",
  "__nextResizeObserverSizeHandle",
  "__nextDomRectHandle",
  "__nextNodeList",
  "__nextCssStyleDeclarationHandle",
  "__nextMediaQueryListHandle",
  "__nextCanvasContext",
  "__nextWebglObject",
  "__nextListenerHandle",
  "__nextEventHandle",
] as const;

function defineDelegate(name: string, read: () => unknown, write: (value: unknown) => void): void {
  const descriptor = Object.getOwnPropertyDescriptor(globalThis, name);
  if (descriptor && descriptor.get && descriptor.set) return; // already installed
  Object.defineProperty(globalThis, name, {
    configurable: true,
    enumerable: false,
    get: read,
    set: write,
  });
}

/**
 * Install the compat accessors. Idempotent; called by the modules that used to
 * create the tables (`handles.ts`, `eventTarget.ts`).
 */
/**
 * The current instance, reachable from `globalThis`.
 *
 * W5 removed the stringified module code, so the glue's own functions could now
 * import this directly; the global accessor stays because the build-time ESM
 * modules (`dist/glue/*.js`) delegate through `globalThis.__TAIRITSU_GLUE__` and
 * the registration sites are reachable from both, and because a host that swaps
 * the runtime for one in another realm still needs the indirection.
 */
export function installCurrentAccessor(): void {
  (globalThis as any).__TAIRITSU_CURRENT__ = () => currentInstance(); // ts-escape-ok: retires with L40
}

export function installGlobalDelegates(): void {
  installCurrentAccessor();
  for (const name of TABLE_NAMES) {
    defineDelegate(
      name,
      () => (currentInstance().tables as unknown as Record<string, unknown>)[name.slice(2)],
      // Assigning a table replaces it on the CURRENT instance only, so code
      // that swaps a table wholesale (tests do) keeps its meaning without
      // putting state back on `globalThis`.
      (value) => {
        (currentInstance().tables as unknown as Record<string, unknown>)[name.slice(2)] = value;
      },
    );
  }
  for (const name of COUNTER_NAMES) {
    const key = name.slice("__".length);
    defineDelegate(
      name,
      () => (currentInstance().counters as unknown as Record<string, unknown>)[key],
      (value) => {
        (currentInstance().counters as unknown as Record<string, unknown>)[key] = value;
      },
    );
  }
}

/**
 * Public API for the page / the browser e2e: create, inspect and dispose
 * instances. The W4 isolation test drives exactly these.
 */
export function installInstanceApi(): void {
  installCurrentAccessor();
  (globalThis as any).__TAIRITSU_INSTANCES__ = { // ts-escape-ok: retires with L40
    create: () => createInstance(),
    dispose: (instance: TairitsuInstance) => disposeInstance(instance),
    current: () => currentInstance(),
    setCurrent: (instance: TairitsuInstance | null) => setCurrentInstance(instance),
    withInstance,
    claim: (instance: TairitsuInstance) => claimGuest(instance),
    release: (instance: TairitsuInstance) => releaseGuest(instance),
    active: () => activeGuest,
    list: () => listInstances(),
  };
}