/**
 * `tairitsu-browser:full/webgl` glue — the host side of the handwritten WebGL
 * subset (`packages/browser-worlds/wit/handwritten/webgl.wit`).
 *
 * Why the interface is handwritten and not generated: the WebIDL generator maps
 * `GLfloat` to `u64` (issue #216, A1 probe report D6), so every colour channel,
 * clip-space coordinate and uniform value with a fraction could not cross. Here
 * the floats are `f32` on the wire and plain JS numbers in this adapter.
 *
 * Every op forwards VERBATIM: the guest passes GL constants as numbers (the
 * Rust side names them once in `tairitsu_vdom::webgl::gl`) and this adapter never
 * substitutes its own — except where the WIT fixes a DOM argument that has only
 * one sensible value in this subset (`FLOAT` vertex attribs, `RGBA` /
 * `UNSIGNED_BYTE` readback), and those are stated on the op.
 *
 * Handles: contexts and the objects they mint live in ONE table in their own
 * segment (`webglShared.ts`). A minting op whose DOM call answers `null` (a
 * creation failure — measured: a LOST context still returns objects) answers
 * `WEBGL_NO_OBJECT`, which the next op refuses by segment — loud, never a live
 * wrong object.
 */

import { lookupWebglContext, lookupWebglObject, storeWebglObject, WEBGL_NO_OBJECT } from "./webglShared";

/** The DOM strings `get-context` names by number: 0 = webgl, 1 = webgl2. */
const CONTEXT_KINDS: Readonly<Record<number, string>> = { 0: "webgl", 1: "webgl2" };

/** `read-pixels-rgba-u8` fixes the format and type; these are their GL values. */
const RGBA = 0x1908;
const UNSIGNED_BYTE = 0x1401;
/** `vertex-attrib-pointer` fixes the client-array type to FLOAT. */
const FLOAT = 0x1406;

/** A `list<f32>` / `list<u16>` as jco hands it over (a typed array, or an array). */
function f32Array(data: ArrayLike<number>): Float32Array {
  return data instanceof Float32Array ? data : new Float32Array(data);
}
function u16Array(data: ArrayLike<number>): Uint16Array {
  return data instanceof Uint16Array ? data : new Uint16Array(data);
}

/** `option<string>` of the DOM's `string | null`: null answers undefined. */
function optionalString(value: unknown): string | undefined {
  return value === null || value === undefined ? undefined : String(value);
}

/** `option<bool>` of a GL status query: null answers undefined, else the truth of the value. */
function optionalBool(value: unknown): boolean | undefined {
  return value === null || value === undefined ? undefined : Boolean(value);
}

/** A minting op's answer: the object's handle, or the loud none for a null mint. */
function mint(object: unknown): bigint {
  return object === null || object === undefined ? WEBGL_NO_OBJECT : storeWebglObject(object);
}

export const webgl_exports = {
  /**
   * `get-context(canvas, kind)` — the door into the interface. The canvas must
   * be a live element handle (a foreign or dead handle makes `__lookupElement`
   * throw, like every other element-taking op); the kind is 0 (`webgl`) / 1
   * (`webgl2`), any other kind answers `none` before the DOM is touched. A
   * second call for the same canvas and kind answers the SAME handle.
   */
  getContext(canvas: bigint, kind: number): bigint | undefined {
    const contextType = CONTEXT_KINDS[kind];
    if (contextType === undefined) return undefined;
    const element = globalThis.__lookupElement(canvas);
    if (typeof (element as HTMLCanvasElement).getContext !== "function") return undefined;
    const context = (element as HTMLCanvasElement).getContext(contextType);
    if (!context) return undefined;
    return storeWebglObject(context);
  },

  // -- framebuffer ---------------------------------------------------------

  clearColor(self: bigint, red: number, green: number, blue: number, alpha: number): void {
    lookupWebglContext(self).clearColor(red, green, blue, alpha);
  },
  clear(self: bigint, mask: number): void {
    lookupWebglContext(self).clear(mask);
  },
  viewport(self: bigint, x: number, y: number, width: number, height: number): void {
    lookupWebglContext(self).viewport(x, y, width, height);
  },
  getError(self: bigint): number {
    return lookupWebglContext(self).getError();
  },
  isContextLost(self: bigint): boolean {
    return lookupWebglContext(self).isContextLost();
  },

  // -- shaders and programs -----------------------------------------------

  createShader(self: bigint, kind: number): bigint {
    return mint(lookupWebglContext(self).createShader(kind));
  },
  shaderSource(self: bigint, shader: bigint, source: string): void {
    lookupWebglContext(self).shaderSource(lookupWebglObject(shader), source);
  },
  compileShader(self: bigint, shader: bigint): void {
    lookupWebglContext(self).compileShader(lookupWebglObject(shader));
  },
  getShaderParameter(self: bigint, shader: bigint, pname: number): boolean | undefined {
    return optionalBool(lookupWebglContext(self).getShaderParameter(lookupWebglObject(shader), pname));
  },
  getShaderInfoLog(self: bigint, shader: bigint): string | undefined {
    return optionalString(lookupWebglContext(self).getShaderInfoLog(lookupWebglObject(shader)));
  },
  deleteShader(self: bigint, shader: bigint): void {
    lookupWebglContext(self).deleteShader(lookupWebglObject(shader));
  },
  createProgram(self: bigint): bigint {
    return mint(lookupWebglContext(self).createProgram());
  },
  attachShader(self: bigint, program: bigint, shader: bigint): void {
    const gl = lookupWebglContext(self);
    gl.attachShader(lookupWebglObject(program), lookupWebglObject(shader));
  },
  linkProgram(self: bigint, program: bigint): void {
    lookupWebglContext(self).linkProgram(lookupWebglObject(program));
  },
  getProgramParameter(self: bigint, program: bigint, pname: number): boolean | undefined {
    return optionalBool(lookupWebglContext(self).getProgramParameter(lookupWebglObject(program), pname));
  },
  getProgramInfoLog(self: bigint, program: bigint): string | undefined {
    return optionalString(lookupWebglContext(self).getProgramInfoLog(lookupWebglObject(program)));
  },
  useProgram(self: bigint, program: bigint): void {
    lookupWebglContext(self).useProgram(lookupWebglObject(program));
  },
  deleteProgram(self: bigint, program: bigint): void {
    lookupWebglContext(self).deleteProgram(lookupWebglObject(program));
  },
  getAttribLocation(self: bigint, program: bigint, name: string): number {
    return lookupWebglContext(self).getAttribLocation(lookupWebglObject(program), name);
  },
  getUniformLocation(self: bigint, program: bigint, name: string): bigint | undefined {
    const location = lookupWebglContext(self).getUniformLocation(lookupWebglObject(program), name);
    return location === null || location === undefined ? undefined : storeWebglObject(location);
  },

  // -- buffers and attributes ----------------------------------------------

  createBuffer(self: bigint): bigint {
    return mint(lookupWebglContext(self).createBuffer());
  },
  bindBuffer(self: bigint, target: number, buffer: bigint): void {
    lookupWebglContext(self).bindBuffer(target, lookupWebglObject(buffer));
  },
  bufferDataF32(self: bigint, target: number, data: ArrayLike<number>, usage: number): void {
    lookupWebglContext(self).bufferData(target, f32Array(data), usage);
  },
  bufferDataU16(self: bigint, target: number, data: ArrayLike<number>, usage: number): void {
    lookupWebglContext(self).bufferData(target, u16Array(data), usage);
  },
  enableVertexAttribArray(self: bigint, index: number): void {
    lookupWebglContext(self).enableVertexAttribArray(index);
  },
  vertexAttribPointer(
    self: bigint,
    index: number,
    size: number,
    normalized: boolean,
    stride: number,
    offset: number,
  ): void {
    // The WIT fixes the DOM's type argument to FLOAT (the only client-array
    // type this subset uploads), so it is passed here, not by the guest.
    lookupWebglContext(self).vertexAttribPointer(index, size, FLOAT, normalized, stride, offset);
  },

  // -- uniforms and drawing ------------------------------------------------

  uniform1f(self: bigint, location: bigint, x: number): void {
    lookupWebglContext(self).uniform1f(lookupWebglObject(location), x);
  },
  uniform2f(self: bigint, location: bigint, x: number, y: number): void {
    lookupWebglContext(self).uniform2f(lookupWebglObject(location), x, y);
  },
  uniform3f(self: bigint, location: bigint, x: number, y: number, z: number): void {
    lookupWebglContext(self).uniform3f(lookupWebglObject(location), x, y, z);
  },
  uniform4f(self: bigint, location: bigint, x: number, y: number, z: number, w: number): void {
    lookupWebglContext(self).uniform4f(lookupWebglObject(location), x, y, z, w);
  },
  uniform1i(self: bigint, location: bigint, x: number): void {
    lookupWebglContext(self).uniform1i(lookupWebglObject(location), x);
  },
  drawArrays(self: bigint, mode: number, first: number, count: number): void {
    lookupWebglContext(self).drawArrays(mode, first, count);
  },
  drawElements(self: bigint, mode: number, count: number, indexType: number, offset: number): void {
    lookupWebglContext(self).drawElements(mode, count, indexType, offset);
  },

  readPixelsRgbaU8(self: bigint, x: number, y: number, width: number, height: number): Uint8Array {
    // The WIT contract is width * height * 4 bytes. A negative size cannot name
    // a rectangle: throw rather than clamp the buffer while forwarding the raw
    // arguments to the DOM (the two would disagree on the same call). A zero
    // width or height is a legal empty rectangle.
    if (width < 0 || height < 0) {
      throw new Error("webgl.read-pixels-rgba-u8: negative size " + width + "x" + height + " is not a rectangle");
    }
    const pixels = new Uint8Array(width * height * 4);
    lookupWebglContext(self).readPixels(x, y, width, height, RGBA, UNSIGNED_BYTE, pixels);
    return pixels;
  },
};
