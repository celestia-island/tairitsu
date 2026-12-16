import { existingElementHandle } from "./elementReverse";
import { lookupIn } from "./handleSegments.ts";

/**
 * The host-side DOM event behind an `event-handle`.
 *
 * Event handles live in their OWN segment (issue #249): every table used to
 * start its counter at the instance seed, so the first event handle was also
 * the first element handle and `get-event-type(elementHandle)` answered the
 * event table's entry for that number (or `""` from a table miss that looked
 * exactly like a legitimate "unknown event"). The segment check refuses a
 * foreign number with its own message before the table is read.
 */
function eventOf(eventHandle: bigint) {
  return lookupIn(globalThis.__eventHandles, eventHandle, "event");
}

export const event_exports = {
  getCurrentTarget(eventHandle: bigint): bigint | undefined {
    const ev = eventOf(eventHandle);
    if (!ev || !ev.currentTarget) return undefined;
    return existingElementHandle(ev.currentTarget);
  },

  getTarget(eventHandle: bigint): bigint | undefined {
    const ev = eventOf(eventHandle);
    if (!ev || !ev.target) return undefined;
    return existingElementHandle(ev.target);
  },

  getEventType(eventHandle: bigint): string {
    const ev = eventOf(eventHandle);
    return ev ? ev.type : "";
  },

  getSrcElement(eventHandle: bigint): bigint | undefined {
    const ev = eventOf(eventHandle);
    if (!ev || !(ev as any).srcElement) return undefined; // ts-escape-ok: retires with L40
    return existingElementHandle((ev as any).srcElement); // ts-escape-ok: retires with L40
  },

  getEventPhase(eventHandle: bigint): number {
    const ev = eventOf(eventHandle);
    return ev ? ev.eventPhase : 0;
  },

  eventStopPropagation(eventHandle: bigint): void {
    const ev = eventOf(eventHandle);
    if (ev) ev.stopPropagation();
  },

  stopImmediatePropagation(eventHandle: bigint): void {
    const ev = eventOf(eventHandle);
    if (ev) ev.stopImmediatePropagation();
  },

  getBubbles(eventHandle: bigint): boolean {
    const ev = eventOf(eventHandle);
    return ev ? ev.bubbles : false;
  },

  getCancelable(eventHandle: bigint): boolean {
    const ev = eventOf(eventHandle);
    return ev ? ev.cancelable : false;
  },

  getDefaultPrevented(eventHandle: bigint): boolean {
    const ev = eventOf(eventHandle);
    return ev ? ev.defaultPrevented : false;
  },

  getTimeStamp(eventHandle: bigint): number {
    const ev = eventOf(eventHandle);
    return ev ? ev.timeStamp : 0;
  },

  getIsTrusted(eventHandle: bigint): boolean {
    const ev = eventOf(eventHandle);
    return ev ? ev.isTrusted : false;
  },

  getCancelBubble(eventHandle: bigint): boolean {
    const ev = eventOf(eventHandle);
    return ev ? !!(ev as any).cancelBubble : false; // ts-escape-ok: retires with L40
  },

  setCancelBubble(eventHandle: bigint, value: boolean): void {
    const ev = eventOf(eventHandle);
    if (ev) (ev as any).cancelBubble = value; // ts-escape-ok: retires with L40
  },

  composedPath(eventHandle: bigint): bigint[] {
    const ev = eventOf(eventHandle);
    if (!ev) return [];
    return ev
      .composedPath()
      .map((t: EventTarget) => existingElementHandle(t))
      .filter((h: bigint | undefined): h is bigint => h !== undefined);
  },
};
