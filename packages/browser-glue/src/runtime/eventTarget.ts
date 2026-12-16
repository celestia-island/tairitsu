import { lookupIn } from "./handleSegments.ts";
import { installGlobalDelegates } from "./instance.ts";

// W4: listener/event tables belong to the current instance (see instance.ts).
installGlobalDelegates();

// Install the per-instance delegates for the event tables (W4)
// Event handles

// Re-entrancy guard: track which (element, eventType) pairs are currently being dispatched
// to WASM to prevent infinite recursion when a handler triggers the same event type.

/**
 * Report a failed `result<_, string>` import the way jco 1.42 reads one.
 *
 * The two ops below are declared as results in `_handwritten.wit`
 * (`add-event-listener: func(…) -> result<u64, string>` and
 * `remove-event-listener: func(…) -> result<_, string>`). jco lowers an
 * import's result from two places, and this is the contract a runtime adapter
 * has to keep:
 *
 *   ret = typeof hostRet == "object" && hostRet && (hostRet.tag === "ok" || hostRet.tag === "err")
 *     ? hostRet                                   // explicit `{tag: "ok"|"err", val}`
 *     : { tag: "ok", val: hostRet };              // the RETURN VALUE is the ok payload
 *
 * and, on `case "ok"`, `val` is converted with `toUint64(...)` = `BigInt(...)` for a
 * `result<u64, _>`. So a host failure signalled by RETURNING its message is not an
 * error at all to jco — it is an ok payload, and `BigInt("Error adding event
 * listener: …")` throws `Cannot convert Error adding event listener: … to a
 * BigInt` from inside the trap.
 *
 * The error direction is a THROW, and jco's `getErrorPayload` decides what the
 * guest sees:
 *
 *   if (error && hasOwnProperty.call(error, "payload")) return error.payload;
 *   if (error instanceof Error) throw error;   // a bare Error is a trap, not an err
 *   return error;
 *
 * hence the `payload` own property below (plus the `Error` itself, so the host
 * console still shows a stack). A bare `throw new Error(message)` would have
 * turned a recoverable guest error into a component trap — the other half of
 * what this helper is for.
 */
function resultError(message: string, cause: unknown): Error {
  const payload = `${message}: ${cause}`;
  const error = new Error(payload);
  (error as Error & { payload: string }).payload = payload;
  return error;
}

export const eventTarget_exports = {
  /**
   * Add an event listener to an element. `result<u64, string>`.
   * @param target Handle to the element
   * @param eventType Event type (e.g., "click", "input")
   * @param useCapture Whether to use capture phase
   * @returns Handle to the listener; a failure throws (see `resultError`)
   */
  addEventListener(target: bigint, eventType: string, useCapture: boolean): bigint {
    try {
      const element = globalThis.__lookupElement(target);

      const listener = function (event: Event) {
        if (globalThis.__wasmExports) {
          const callbacks = globalThis.__wasmExports["tairitsu-browser:full/event-callbacks@0.2.0"];
          if (callbacks) {
            // Re-entrancy guard: skip WASM dispatch if already handling this event on this element
            const dispatchKey = `${target}:${eventType}`;
            if (globalThis.__dispatchingEvents.has(dispatchKey)) {
              return;
            }
            globalThis.__dispatchingEvents.add(dispatchKey);
            try {
              const eventHandle = globalThis.__nextEventHandle++;
              globalThis.__eventHandles.set(eventHandle, event);

              let listenerId = 0n;
              const cached = (globalThis as any).__listenerByElement?.get(element)?.get(eventType); // ts-escape-ok: retires with L40
              if (cached) {
                listenerId = cached;
              } else {
                for (const [id, info] of globalThis.__listenerHandles) {
                  if (info.element === element && info.type === eventType) {
                    listenerId = id;
                    break;
                  }
                }
              }

              if (listenerId !== 0n) {
                const evtType = event.type;
                try {
                  if (
                    evtType === "mouseenter" ||
                    evtType === "mouseleave" ||
                    evtType === "mousemove" ||
                    evtType === "mousedown" ||
                    evtType === "mouseup" ||
                    evtType === "click" ||
                    evtType === "dblclick" ||
                    evtType === "mouseover" ||
                    evtType === "mouseout" ||
                    evtType === "contextmenu" ||
                    evtType === "wheel"
                  ) {
                    const me = event as MouseEvent;
                    callbacks.onMouseEvent(listenerId, eventHandle, {
                      clientX: me.clientX,
                      clientY: me.clientY,
                      offsetX: me.offsetX,
                      offsetY: me.offsetY,
                      button: me.button || 0,
                      buttons: me.buttons || 0,
                      ctrlKey: me.ctrlKey || false,
                      shiftKey: me.shiftKey || false,
                      altKey: me.altKey || false,
                      metaKey: me.metaKey || false,
                    });
                  } else if (
                    evtType === "keydown" ||
                    evtType === "keyup" ||
                    evtType === "keypress"
                  ) {
                    const ke = event as KeyboardEvent;
                    callbacks.onKeyboardEvent(listenerId, eventHandle, {
                      key: ke.key || "",
                      code: ke.code || "",
                      keyCode: ke.keyCode || 0,
                      ctrlKey: ke.ctrlKey || false,
                      shiftKey: ke.shiftKey || false,
                      altKey: ke.altKey || false,
                      metaKey: ke.metaKey || false,
                      repeat: ke.repeat || false,
                    });
                  } else if (
                    evtType === "focus" ||
                    evtType === "blur" ||
                    evtType === "focusin" ||
                    evtType === "focusout"
                  ) {
                    callbacks.onFocusEvent(listenerId, eventHandle, {
                      relatedTarget: undefined,
                    });
                  } else if (evtType === "input" || evtType === "change") {
                    const ie = event as InputEvent;
                    callbacks.onInputEvent(listenerId, eventHandle, {
                      data: ie.data,
                      inputType: ie.inputType || "",
                    });
                  } else {
                    callbacks.onGenericEvent(listenerId, eventHandle, evtType);
                  }
                } catch (e) {
                  console.error("[tairitsu-glue] event dispatch error:", e);
                }
              }
            } finally {
              globalThis.__dispatchingEvents.delete(dispatchKey);
            }
          }
        }
      };

      element.addEventListener(eventType, listener, useCapture);
      // W4: the listener belongs to this instance; dispose() removes it.
      globalThis.__TAIRITSU_CURRENT__().reclaimables.listeners.add({
        target: element,
        type: eventType,
        handler: listener,
        options: useCapture,
      });

      // Store the listener for later reference
      const handle = (globalThis as any).__nextListenerHandle++ as unknown as bigint; // ts-escape-ok: retires with L40
      // The capture flag rides along: `remove-event-listener` is WIT-2-parameter
      // and does not carry it, but the DOM matches listeners on (type, fn, capture),
      // so a capture listener could never be detached without it.
      (globalThis as any).__listenerHandles.set(handle, { // ts-escape-ok: retires with L40
        element,
        type: eventType,
        listener,
        capture: useCapture,
      });

      // Maintain a reverse index for O(1) listener lookup by element+type
      if (!(globalThis as any).__listenerByElement) { // ts-escape-ok: retires with L40
        (globalThis as any).__listenerByElement = new Map(); // ts-escape-ok: retires with L40
      }
      let byType = (globalThis as any).__listenerByElement.get(element); // ts-escape-ok: retires with L40
      if (!byType) {
        byType = new Map();
        (globalThis as any).__listenerByElement.set(element, byType); // ts-escape-ok: retires with L40
      }
      byType.set(eventType, handle);

      return handle;
    } catch (error) {
      throw resultError("Error adding event listener", error);
    }
  },

  /**
   * Remove an event listener from an element. `result<_, string>`: an ok value
   * is `undefined`, a failure throws (see `resultError`).
   *
   * `_handwritten.wit` declares TWO parameters —
   * `remove-event-listener: func(target: u64, listener-id: u64)` — and jco calls
   * it with exactly those two. This used to declare
   * `(target, eventType, listenerHandle)`: `listenerHandle` was always
   * `undefined`, the match below never found anything, and the call reported
   * **ok** while nothing was detached — a silent no-op dressed as success. The
   * event type and the handler are the host's own bookkeeping in
   * `__listenerHandles`, so they are read back from the id, not passed.
   *
   * A missing / foreign listener id is an `err`, not an ok: the guest asked for
   * a detachment that did not happen.
   * @param target Handle to the element
   * @param listenerId Handle to the listener, as returned by `addEventListener`
   */
  removeEventListener(target: bigint, listenerId: bigint): void {
    try {
      const element = globalThis.__lookupElement(target);
      // Listener ids are minted into the LISTENER segment (issue #249), so an
      // element / event / node-list number is refused here rather than being
      // reported as "not tracked" — the two refusals mean different things
      // (wrong table vs an id this host never issued), and the guest's error
      // message has to say which. MUT:segment-listener-guard
      const listenerInfo = lookupIn(globalThis.__listenerHandles, listenerId, "listener");
      if (!listenerInfo) {
        throw new Error("listener " + listenerId + " is not tracked by this host");
      }
      if (listenerInfo.element !== element) {
        throw new Error(
          "listener " + listenerId + " was not registered on this element",
        );
      }
      element.removeEventListener(
        listenerInfo.type,
        listenerInfo.listener,
        listenerInfo.capture,
      );
      globalThis.__listenerHandles.delete(listenerId);
      const byType = (globalThis as any).__listenerByElement?.get(element); // ts-escape-ok: retires with L40
      if (byType && byType.get(listenerInfo.type) === listenerId) {
        byType.delete(listenerInfo.type);
        if (byType.size === 0) (globalThis as any).__listenerByElement.delete(element); // ts-escape-ok: retires with L40
      }
    } catch (error) {
      throw resultError("Error removing event listener", error);
    }
  },
  preventDefault(event: bigint): void {
    const ev = lookupIn(globalThis.__eventHandles, event, "event");
    if (ev) ev.preventDefault();
  },
  stopPropagation(event: bigint): void {
    const ev = lookupIn(globalThis.__eventHandles, event, "event");
    if (ev) ev.stopPropagation();
  },
};
