/**
 * The WebGL table, and the identity rule the `webgl` interface shares with the
 * canvas 2D path (`canvasShared.ts`).
 *
 * One table holds every host object the interface hands out — the context and
 * the shader / program / buffer / uniform-location objects a context mints —
 * because one WIT interface reaches all of them and a guest holds them all as
 * the same `object-handle` width. The table lives in its OWN segment of the
 * handle space (`HANDLE_SEGMENTS.webgl` = 17, the first free slice above the
 * bit-31-clean band — 16 is canvas; the element/node/canvas readers test the slice, not the
 * bit, so a bit-31 slice is safe), so a number the element or canvas-2D tables
 * minted is refused before any table is read, and `__lookupElement` refuses ours.
 *
 * Identity reuse goes through `__nodeIdentity` (object -> the last handle a
 * store gave it), restricted to handles from THIS table's own segment — every
 * store (`helpers.ts`, `canvasShared.ts`, this file) only reuses a handle from
 * its own slice and mints (then re-registers itself) when it finds another
 * domain's number. A repeated `get-context` for the same canvas and kind
 * answers the same number (the DOM holds one context per kind; the guest
 * caches by the raw number), as long as no other domain stored the same object
 * in between (real GL objects never are).
 */

import { HANDLE_SEGMENTS, handleSegment, lookupIn } from "./handleSegments";

/** The GL members the `webgl` adapter drives, spelled structurally (not lib.dom's
 *  WebGL2RenderingContext: that one carries types these ops never touch). */
export interface WebGLContextHost {
  clearColor(red: number, green: number, blue: number, alpha: number): void;
  clear(mask: number): void;
  viewport(x: number, y: number, width: number, height: number): void;
  getError(): number;
  isContextLost(): boolean;
  createShader(type: number): unknown;
  shaderSource(shader: unknown, source: string): void;
  compileShader(shader: unknown): void;
  getShaderParameter(shader: unknown, pname: number): unknown;
  getShaderInfoLog(shader: unknown): string | null;
  deleteShader(shader: unknown): void;
  createProgram(): unknown;
  attachShader(program: unknown, shader: unknown): void;
  linkProgram(program: unknown): void;
  getProgramParameter(program: unknown, pname: number): unknown;
  getProgramInfoLog(program: unknown): string | null;
  useProgram(program: unknown): void;
  deleteProgram(program: unknown): void;
  getAttribLocation(program: unknown, name: string): number;
  getUniformLocation(program: unknown, name: string): unknown;
  createBuffer(): unknown;
  bindBuffer(target: number, buffer: unknown): void;
  bufferData(target: number, data: ArrayBufferView, usage: number): void;
  enableVertexAttribArray(index: number): void;
  vertexAttribPointer(
    index: number,
    size: number,
    type: number,
    normalized: boolean,
    stride: number,
    offset: number,
  ): void;
  uniform1f(location: unknown, x: number): void;
  uniform2f(location: unknown, x: number, y: number): void;
  uniform3f(location: unknown, x: number, y: number, z: number): void;
  uniform4f(location: unknown, x: number, y: number, z: number, w: number): void;
  uniform1i(location: unknown, x: number): void;
  drawArrays(mode: number, first: number, count: number): void;
  drawElements(mode: number, count: number, type: number, offset: number): void;
  readPixels(
    x: number,
    y: number,
    width: number,
    height: number,
    format: number,
    type: number,
    pixels: ArrayBufferView,
  ): void;
  // -- WebGL 2: the rest of what a lit scene needs. Only the vertex arrays and
  // the instanced draws are WebGL2RenderingContext-only; the rest exist on a
  // `webgl` context too, which is why every WebGL 2 op goes through
  // `requireWebgl2` rather than trusting the method to be absent.
  activeTexture(unit: number): void;
  createTexture(): unknown;
  bindTexture(target: number, texture: unknown): void;
  texParameteri(target: number, pname: number, param: number): void;
  texImage2D(
    target: number,
    level: number,
    internalformat: number,
    width: number,
    height: number,
    border: number,
    format: number,
    type: number,
    pixels: ArrayBufferView | null,
  ): void;
  generateMipmap(target: number): void;
  deleteTexture(texture: unknown): void;
  createVertexArray(): unknown;
  bindVertexArray(array: unknown): void;
  deleteVertexArray(array: unknown): void;
  deleteBuffer(buffer: unknown): void;
  uniformMatrix4fv(location: unknown, transpose: boolean, data: Float32Array): void;
  uniformMatrix3fv(location: unknown, transpose: boolean, data: Float32Array): void;
  uniform2i(location: unknown, x: number, y: number): void;
  uniform3i(location: unknown, x: number, y: number, z: number): void;
  enable(cap: number): void;
  disable(cap: number): void;
  depthFunc(func: number): void;
  cullFace(mode: number): void;
  blendFunc(sfactor: number, dfactor: number): void;
  clearDepth(depth: number): void;
  createFramebuffer(): unknown;
  bindFramebuffer(target: number, framebuffer: unknown): void;
  framebufferTexture2D(
    target: number,
    attachment: number,
    textarget: number,
    texture: unknown,
    level: number,
  ): void;
  checkFramebufferStatus(target: number): number;
  deleteFramebuffer(framebuffer: unknown): void;
  drawElementsInstanced(mode: number, count: number, type: number, offset: number, instances: number): void;
  drawArraysInstanced(mode: number, first: number, count: number, instances: number): void;
  getParameter(pname: number): unknown;
}

/**
 * Mint (or re-use) the handle for a WebGL context or GL object.
 *
 * Re-use only a handle from THIS table's segment: `__nodeIdentity` is shared
 * with the element / node / canvas stores, and a handle first minted by one of
 * those is refused by `lookupWebglObject` — answering it here would hand the
 * guest a number no `webgl` op can resolve.
 */
export function storeWebglObject(object: unknown): bigint {
  const key = object as object;
  const known = globalThis.__nodeIdentity.get(key);
  if (known !== undefined && handleSegment(known) === HANDLE_SEGMENTS.webgl) {
    // The forward entry is present: within a live instance nothing removes a
    // single table entry (dispose clears whole tables and replaces
    // `nodeIdentity` wholesale, so a hit can only name a handle this instance
    // minted and still holds).
    return known;
  }
  const handle = globalThis.__nextWebglObject++;
  globalThis.__webglObjectHandles.set(handle, object);
  globalThis.__nodeIdentity.set(key, handle);
  return handle;
}

/**
 * The handle a minting op answers when the DOM answered `null` — a creation
 * failure (measured: a LOST context still returns objects, so loss is never the
 * null path).
 * `0n` sits in the element segment, so `lookupWebglObject` refuses it by
 * segment with its own sentence: loud at the next use, never a live object.
 */
export const WEBGL_NO_OBJECT: bigint = 0n;

/**
 * Resolve a WebGL object handle, throwing when it is not live in this instance.
 *
 * Two refusals with distinct messages, like every other guarded reader: the
 * segment guard's own sentence, then this table's miss.
 */
export function lookupWebglObject(handle: bigint): unknown {
  const object = lookupIn(globalThis.__webglObjectHandles, handle, "webgl");
  // `== null`: a direct `storeWebglObject(null)` does NOT refuse — it writes
  // the row and advances the counter first, then throws from the WeakMap key
  // (`Invalid value used as weak map key`), leaving a null row behind. This
  // reader is what refuses it; with `=== undefined` the null came back as a
  // "found" object and reached a DOM call as a TypeError far from the cause
  // (tairitsu #265 S3).
  if (object == null) {
    throw new Error("WebGL handle " + handle + " not found");
  }
  return object;
}

/**
 * Which generation a context is: 1 for `webgl`, 2 for `webgl2`. Recorded at
 * `get-context` and read by every WebGL 2 op — because 26 of the 31 methods
 * the WebGL 2 half uses EXIST on a WebGL 1 context (the DOM grew them there
 * too), so a WebGL 2 call on a WebGL 1 context does not throw; it runs with
 * WebGL 1 semantics and the WebGL 2 formats answer a GL error nobody reads.
 * The guard is what makes "one interface, two generations" true: the guest
 * learns at the call.
 */
const contextGeneration = new WeakMap<object, 1 | 2>();

/** Record that `context` is a `webgl` (1) or `webgl2` (2) context. */
export function noteContextGeneration(context: object, generation: 1 | 2): void {
  contextGeneration.set(context, generation);
}

/**
 * Refuse a WebGL 2 op on a WebGL 1 context, with the op named. The message
 * says what the guest should have done (`get-context` with kind 1).
 */
export function requireWebgl2(self: bigint, op: string): WebGLContextHost {
  const context = lookupWebglContext(self);
  if (contextGeneration.get(context as object) !== 2) {
    throw new Error(
      "webgl." + op + " needs a webgl2 context; this one is webgl (get-context with kind 1)",
    );
  }
  return context;
}

/** Resolve a WebGL CONTEXT handle: the `self` of every op. */
export function lookupWebglContext(self: bigint): WebGLContextHost {
  const context = lookupWebglObject(self);
  if (typeof (context as WebGLContextHost).clearColor !== "function") {
    throw new Error("WebGL handle " + self + " is not a context");
  }
  return context as WebGLContextHost;
}
