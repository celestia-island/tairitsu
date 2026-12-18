/**
 * The WebGL host path: the handwritten `webgl` interface and the one handle
 * table its contexts and GL objects share.
 *
 * Why this file exists: the generated `web-gl-*` interfaces map `GLfloat` to
 * `u64` (issue #216, A1 probe report D6) and are wired nowhere, so a component
 * could never draw through WebGL — `html-canvas-element.get-context` answers
 * `none` for every kind but `2d` on purpose. The handwritten interface keeps
 * the floats (`f32`), and this file pins that its adapter REALLY drives a GL
 * context with fractions intact and that nothing else can be mistaken for one
 * of its handles.
 * MUT: webgl-registry-unregistered
 *
 * Two halves, because either alone is satisfiable by a wrong tree:
 *   1. coverage — every op the composed WIT declares on `webgl` is exported by
 *      the runtime table with the WIT's parameter count, in both directions;
 *   2. behaviour — `get-context` mints a handle in the webgl segment (same
 *      number for the same canvas + kind), every op forwards its arguments
 *      VERBATIM to the context (floats included), and the element / canvas-2D
 *      readers refuse webgl numbers while webgl refuses theirs.
 *
 * Run with: node --experimental-strip-types --test test/webgl.test.ts
 */

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { register } from "node:module";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

register("./ts-resolve-hook.ts", import.meta.url);

const HERE = dirname(fileURLToPath(import.meta.url));
const PKG = join(HERE, "..");
const REPO = join(PKG, "..", "..");
const WIT_FILE = join(REPO, "packages", "browser-worlds", "wit", "composed", "_handwritten.wit");

// Exactly what the page runs, in the order `runtime/index.ts` imports them.
await import(join(PKG, "src", "runtime", "handles.ts"));
const helpers = await import(join(PKG, "src", "runtime", "helpers.ts"));
const { INTERFACES } = await import(join(PKG, "src", "runtime", "registry.ts"));
const { CANVAS_CONTEXT_HANDLE_BIT, createInstance, disposeInstance, withInstance: runWith } = await import(
  join(PKG, "src", "runtime", "instance.ts"),
);
const { HANDLE_SEGMENTS, handleSegment } = await import(join(PKG, "src", "runtime", "handleSegments.ts"));
const { storeCanvasContext } = await import(join(PKG, "src", "runtime", "canvasShared.ts"));
const { WEBGL_NO_OBJECT, storeWebglObject } = await import(join(PKG, "src", "runtime", "webglShared.ts"));

/** The `webgl` interface block of the composed WIT, as text. */
function webglBlock() {
  const text = readFileSync(WIT_FILE, "utf8");
  const start = text.indexOf("interface webgl {");
  assert.notEqual(start, -1, "interface webgl is not in the composed handwritten WIT");
  return text.slice(start, text.indexOf("\n}", start));
}

/** `[name, paramCount]` for every func the `webgl` interface declares (top-level commas only). */
function declaredFunctions() {
  const out: [string, number][] = [];
  for (const match of webglBlock().matchAll(/^\s+([a-z][a-z0-9-]*): func\((.*?)\)(?:\s*->\s*[^;]+)?;/gm)) {
    const params = match[2].trim();
    let depth = 0;
    let count = params === "" ? 0 : 1;
    for (const ch of params) {
      if (ch === "<" || ch === "(") depth += 1;
      else if (ch === ">" || ch === ")") depth -= 1;
      else if (ch === "," && depth === 0) count += 1;
    }
    out.push([match[1], count]);
  }
  return out;
}

// `uniform-1f` <-> `uniform1f`, `buffer-data-f32` <-> `bufferDataF32`: a digit after a
// letter is a word boundary in the kebab name too.
const camel = (name: string) => name.replace(/-([a-z0-9])/g, (_m, c: string) => c.toUpperCase());

function exportsOf() {
  const exported = INTERFACES["@tairitsu-glue/webgl"];
  assert.ok(exported, 'the registry must wire "@tairitsu-glue/webgl" — a WebGL-drawing component cannot instantiate without it');
  return exported;
}

/** The GL values the adapter is allowed to supply itself (the WIT fixes them on the op). */
const GL = { RGBA: 0x1908, UNSIGNED_BYTE: 0x1401, FLOAT: 0x1406 };

interface FakeOptions {
  /** A context string the canvas refuses (answers null). */
  refuseKind?: string;
  /** The context answers null from every minting op (a creation failure; a LOST
   *  context still returns objects in Chromium, so this is the fake's own arm). */
  nullMint?: boolean;
  /** The context answers `undefined` from every minting op — not what a
   *  conforming WebIDL implementation does (a nullable interface return is
   *  `T | null`), but an implementation may, and `mint()` defends against it
   *  (round-10 mutation S3: the arm was dead and unpinned). */
  undefinedMint?: boolean;
  lost?: boolean;
}

/**
 * A fake canvas whose `getContext` answers a recording GL context. Every call is
 * appended to `calls` as `[name, ...args]`; typed arrays are recorded by
 * constructor and values, so a test can assert that a Float32Array — not a
 * plain array — reached the DOM with its values intact.
 */
function fakeWebGLCanvas(opts: FakeOptions = {}) {
  const calls: any[][] = [];
  // `location` is the only shared object left: the three factories mint a
  // FRESH object per call (so a memoised mint is observable), and the fake no
  // longer needs stand-ins for them (s3-adv: `shader`/`program`/`buffer` became
  // unreferenced when the minting changed).
  const objects = {
    location: { tag: "location" },
  };
  let pendingError = 0;
  const record = (name: string) => (...args: unknown[]) => { calls.push([name, ...args]); };
  const gl: Record<string, unknown> = {
    clearColor: record("clearColor"),
    clear: record("clear"),
    viewport: record("viewport"),
    getError() {
      const code = pendingError;
      pendingError = 0;
      return code;
    },
    isContextLost() {
      return !!opts.lost;
    },
    createShader(kind: number) {
      calls.push(["createShader", kind]);
      // A real context mints a NEW object per call; the fake does too, so two
      // shaders are two handles (the identity rule is not what this exercises).
      if (opts.nullMint) return null;
      if (opts.undefinedMint) return undefined;
      return { tag: "shader", kind };
    },
    shaderSource: record("shaderSource"),
    compileShader: record("compileShader"),
    getShaderParameter(...a: unknown[]) {
      calls.push(["getShaderParameter", ...a]);
      return a[1] === 0x8b80 ? false : true;
    },
    getShaderInfoLog(...a: unknown[]) { calls.push(["getShaderInfoLog", ...a]); return null; },
    deleteShader: record("deleteShader"),
    createProgram() {
      calls.push(["createProgram"]);
      // A real context mints a FRESH object per call, so the fake does too —
      // with one shared object a memoised mint would be unobservable and its
      // identity pin hollow (round-9 adversarial S3).
      if (opts.nullMint) return null;
      if (opts.undefinedMint) return undefined;
      return { tag: "program" };
    },
    attachShader: record("attachShader"),
    linkProgram: record("linkProgram"),
    getProgramParameter(...a: unknown[]) {
      calls.push(["getProgramParameter", ...a]);
      return a[1] === 0x8b83;
    },
    getProgramInfoLog(...a: unknown[]) { calls.push(["getProgramInfoLog", ...a]); return "link failed: no varyings"; },
    useProgram: record("useProgram"),
    deleteProgram: record("deleteProgram"),
    getAttribLocation(...a: unknown[]) {
      calls.push(["getAttribLocation", ...a]);
      // Distinct per NAME: with one constant the name would be unobservable in the
      // return, and a hard-coded name would survive (round-3 finding).
      return a[1] === "a_normal" ? 2 : 1;
    },
    getUniformLocation(program: unknown, name: string) {
      calls.push(["getUniformLocation", program, name]);
      return name === "missing" ? null : objects.location;
    },
    createBuffer() {
      calls.push(["createBuffer"]);
      // Fresh per call, as the DOM does (see createProgram above).
      if (opts.nullMint) return null;
      if (opts.undefinedMint) return undefined;
      return { tag: "buffer" };
    },
    bindBuffer: record("bindBuffer"),
    bufferData(target: number, data: ArrayLike<number>, usage: number) {
      calls.push(["bufferData", target, data.constructor.name, Array.from(data), usage]);
    },
    enableVertexAttribArray: record("enableVertexAttribArray"),
    vertexAttribPointer: record("vertexAttribPointer"),
    uniform1f: record("uniform1f"),
    uniform2f: record("uniform2f"),
    uniform3f: record("uniform3f"),
    uniform4f: record("uniform4f"),
    uniform1i: record("uniform1i"),
    drawArrays: record("drawArrays"),
    drawElements: record("drawElements"),
    readPixels(x: number, y: number, w: number, h: number, format: number, type: number, pixels: Uint8Array) {
      calls.push(["readPixels", x, y, w, h, format, type]);
      for (let i = 0; i < w * h * 4; i += 1) pixels[i] = (i * 7) & 0xff;
    },
    // -- WebGL 2: the same record shape, fresh mints for the factories.
    activeTexture: record("activeTexture"),
    createTexture() {
      calls.push(["createTexture"]);
      return opts.nullMint ? null : { tag: "texture" };
    },
    bindTexture: record("bindTexture"),
    texParameteri: record("texParameteri"),
    texImage2D(...a: unknown[]) { calls.push(["texImage2D", ...a]); },
    generateMipmap: record("generateMipmap"),
    deleteTexture: record("deleteTexture"),
    createVertexArray() {
      calls.push(["createVertexArray"]);
      return opts.nullMint ? null : { tag: "vao" };
    },
    bindVertexArray: record("bindVertexArray"),
    deleteVertexArray: record("deleteVertexArray"),
    deleteBuffer: record("deleteBuffer"),
    uniformMatrix4fv(...a: unknown[]) { calls.push(["uniformMatrix4fv", a[0], a[1], Array.from(a[2] as ArrayLike<number>)]); },
    uniformMatrix3fv(...a: unknown[]) { calls.push(["uniformMatrix3fv", a[0], a[1], Array.from(a[2] as ArrayLike<number>)]); },
    uniform2i: record("uniform2i"),
    uniform3i: record("uniform3i"),
    enable: record("enable"),
    disable: record("disable"),
    depthFunc: record("depthFunc"),
    cullFace: record("cullFace"),
    blendFunc: record("blendFunc"),
    clearDepth: record("clearDepth"),
    createFramebuffer() {
      calls.push(["createFramebuffer"]);
      return opts.nullMint ? null : { tag: "fbo" };
    },
    bindFramebuffer: record("bindFramebuffer"),
    framebufferTexture2D: record("framebufferTexture2D"),
    checkFramebufferStatus(...a: unknown[]) { calls.push(["checkFramebufferStatus", ...a]); return 0x8cd5; },
    deleteFramebuffer: record("deleteFramebuffer"),
    drawElementsInstanced: record("drawElementsInstanced"),
    drawArraysInstanced: record("drawArraysInstanced"),
    getParameter(...a: unknown[]) {
      calls.push(["getParameter", ...a]);
      return a[0] === 0x0d33 ? 16384 : a[0] === 0x8dfb ? 1024 : [0, 0, 64, 64];
    },
  };
  const setPendingError = (code: number) => {
    pendingError = code;
  };
  const element = {
    nodeType: 1,
    width: 64,
    height: 64,
    getContext(id: string) {
      calls.push(["getContext", id]);
      if (id === opts.refuseKind) return null;
      return id === "2d" ? {} : gl;
    },
  };
  return { element, gl, objects, calls, setPendingError };
}

/** A fresh instance per test, made CURRENT while the test runs: every table starts
 *  empty and every counter at its seed, and the accessors read that instance. */
function withInstance(run: () => void) {
  const instance = createInstance();
  try {
    runWith(instance, run);
  } finally {
    disposeInstance(instance);
  }
}

// ---------------------------------------------------------------------------
// 1. Coverage: declared === implemented, with the WIT's parameter count.
// ---------------------------------------------------------------------------
test("webgl: the adapter covers the whole WIT interface, with the WIT's arity", () => {
  const declared = declaredFunctions();
  assert.equal(declared.length, 66, "the interface declares 66 ops (35 WebGL 1 + 31 WebGL 2); got " + declared.length);
  const exported = exportsOf() as Record<string, unknown>;
  const wired = Object.keys(exported).sort();
  assert.deepEqual(wired, declared.map(([n]) => camel(n)).sort(), "declared and exported op sets differ");
  for (const [name, params] of declared) {
    const fn = exported[camel(name)] as (...a: unknown[]) => unknown;
    assert.equal(typeof fn, "function", name + " is not a function");
    assert.equal(
      fn.length,
      params,
      `${name}: the adapter takes ${fn.length} parameters, the WIT declares ${params}` +
        " — jco passes every declared argument positionally, so a count that differs binds the guest's values to the wrong names",
    );
  }
});

test("webgl: the registry key is the bare WIT kebab name", () => {
  assert.ok(Object.keys(INTERFACES).includes("@tairitsu-glue/webgl"));
});

test("webgl: the floats stay floats in the WIT (the D6 defect this interface replaces)", () => {
  // The generated `web-gl-rendering-context-base.clear-color` is `(u64, u64, u64, u64)`;
  // the handwritten one must never regress to that shape. Reverting `red: f32` to
  // `u64` in the composed block reds the first assertion below (reviewers ran it
  // as M12/M14/M18 in every round).
  // MUT:webgl-floats-stay-floats
  const block = webglBlock();
  assert.match(block, /clear-color: func\(self: context-handle, red: f32, green: f32, blue: f32, alpha: f32\)/);
  assert.match(block, /buffer-data-f32: func\(self: context-handle, target: u32, data: list<f32>, usage: u32\)/);
  assert.doesNotMatch(block, /uniform-4f: func\([^)]*u64/);
});

// ---------------------------------------------------------------------------
// 2. Behaviour: the door, the table, the segment.
// ---------------------------------------------------------------------------
test("get-context asks the canvas for the named kind and mints a handle in the webgl segment", () => {
  withInstance(() => {
    const glue = exportsOf();
    const { element, gl, calls } = fakeWebGLCanvas();
    const canvas = globalThis.__storeElement(element);
    const ctx = glue.getContext(canvas, 1);
    assert.equal(typeof ctx, "bigint");
    assert.deepEqual(calls, [["getContext", "webgl2"]], "kind 1 is the webgl2 context string");
    assert.equal(globalThis.__webglObjectHandles.get(ctx), gl);
    assert.equal(handleSegment(ctx), HANDLE_SEGMENTS.webgl, "the context lives in the webgl segment");
    // Deliberate literal pin (the segment table's number must not move silently;
    // update both this and HANDLE_SEGMENTS together if it ever does).
    assert.equal(handleSegment(ctx), 17n, "webgl is the first free slice above the bit-31-clean band");
    // Bit 31 is set on a webgl number (every id from 16 up sets it), and that is
    // fine: the element/node/canvas readers test the SLICE, not the bit.
    assert.notEqual(ctx & CANVAS_CONTEXT_HANDLE_BIT, 0n, "a webgl number carries bit 31");
    assert.notEqual(handleSegment(ctx), HANDLE_SEGMENTS.canvas, "…but is not the canvas slice");

    const other = fakeWebGLCanvas();
    const otherCanvas = globalThis.__storeElement(other.element);
    const webgl1 = glue.getContext(otherCanvas, 0);
    assert.deepEqual(other.calls, [["getContext", "webgl"]], "kind 0 is the webgl context string");
    assert.notEqual(webgl1, ctx, "two canvases, two contexts, two numbers");
  });
});

test("get-context answers the SAME handle for the same canvas and kind", () => {
  withInstance(() => {
    const glue = exportsOf();
    const { element, calls } = fakeWebGLCanvas();
    const canvas = globalThis.__storeElement(element);
    const first = glue.getContext(canvas, 1);
    const again = glue.getContext(canvas, 1);
    assert.equal(first, again, "a canvas holds one context per kind; the guest caches by the raw number");
    assert.equal(globalThis.__webglObjectHandles.size, 1);
    assert.equal(calls.length, 2);
  });
});

test("get-context answers none for an unknown kind before the DOM is touched, and for a refused context", () => {
  withInstance(() => {
    const glue = exportsOf();
    const { element, calls } = fakeWebGLCanvas({ refuseKind: "webgl" });
    const canvas = globalThis.__storeElement(element);
    assert.equal(glue.getContext(canvas, 2), undefined, "kind 2 is not a context string");
    assert.equal(glue.getContext(canvas, -1), undefined);
    assert.deepEqual(calls, [], "an unknown kind must not reach the element");
    assert.equal(glue.getContext(canvas, 0), undefined, "the DOM answered null for webgl");
    assert.deepEqual(calls, [["getContext", "webgl"]]);
    assert.equal(globalThis.__webglObjectHandles.size, 0, "a refused context mints nothing");
  });
});

test("get-context answers none for an element that is not a canvas", () => {
  withInstance(() => {
    const glue = exportsOf();
    const div = globalThis.__storeElement({ nodeType: 1, tagName: "DIV" });
    assert.equal(glue.getContext(div, 1), undefined);
  });
});

test("a webgl number is refused by the element and canvas-2D readers, and theirs by webgl", () => {
  withInstance(() => {
    const glue = exportsOf();
    const { element } = fakeWebGLCanvas();
    const canvas = globalThis.__storeElement(element);
    const ctx = glue.getContext(canvas, 1);
    // The element reader refuses a webgl number (its own sentence, not a table miss).
    assert.throws(() => globalThis.__lookupElement(ctx), /wrong segment/);
    // The webgl reader refuses an element number, a canvas-2D context number ...
    assert.throws(() => glue.clear(canvas, 0x4000), /wrong segment/, "an element handle must not drive a GL context");
    const twoD = storeCanvasContext({ fillStyle: "", strokeStyle: "" });
    assert.throws(() => glue.clear(twoD, 0x4000), /wrong segment/, "a 2D context handle must not drive a GL context");
    // ... and a webgl-segment number nobody minted is a table miss.
    const unminted = (ctx & ~((1n << 27n) - 1n)) + 1000000n;
    assert.equal(handleSegment(unminted), HANDLE_SEGMENTS.webgl);
    assert.throws(() => glue.clear(unminted, 0x4000), /not found/);
  });
});

// MUT:canvas-identity-reuse-refuses-webgl — the canvas-2D store's reuse guard
// tests the SLICE, not bit 31: a GL object the webgl table reached first already
// carries a webgl-segment number (17, bit 31 SET), and the canvas store must mint
// a fresh canvas number rather than adopt it — otherwise the guest would hold a
// "canvas context" handle that every canvas-2D op refuses by segment (the
// usable-looking dead-handle class). Unreachable through a real DOM (a 2D
// getContext never returns a GL object); pinned here like the six element/node/
// text guards. Reverting the guard to the pre-PR bit-31 test reds this.
test("the canvas-2D store does not adopt a webgl-stored object (slice, not bit 31)", () => {
  withInstance(() => {
    const glObject = { tag: "program" };
    const glHandle = storeWebglObject(glObject);
    assert.equal(handleSegment(glHandle), HANDLE_SEGMENTS.webgl);
    assert.equal(handleSegment(glHandle) === HANDLE_SEGMENTS.canvas, false);
    const asCanvas = storeCanvasContext(glObject as unknown as CanvasRenderingContext2D);
    assert.notEqual(asCanvas, glHandle, "the canvas store minted its own number");
    assert.equal(handleSegment(asCanvas), HANDLE_SEGMENTS.canvas);
    // The shared identity table is last-writer-wins: the canvas store just
    // overwrote the object's identity with ITS number, so the webgl store now
    // mints a second GL number for the same object (the first stays valid in the
    // webgl table). Recorded, not asserted as equality — the pin above is the
    // refusal to ADOPT a foreign-segment number.
    assert.equal(handleSegment(storeWebglObject(glObject)), HANDLE_SEGMENTS.webgl);
  });
});

test("a shader, program, buffer and location all land in the same table, and self must be a context", () => {
  withInstance(() => {
    const glue = exportsOf();
    const { element, objects } = fakeWebGLCanvas();
    const canvas = globalThis.__storeElement(element);
    const ctx = glue.getContext(canvas, 1);
    const shader = glue.createShader(ctx, 0x8b31);
    const program = glue.createProgram(ctx);
    const buffer = glue.createBuffer(ctx);
    const location = glue.getUniformLocation(ctx, program, "u_color");
    // The fake mints a fresh object per call, so the table row is asserted by
    // TAG — the handle must resolve to the object the DOM minted, whichever
    // object that was (round-9 adversarial S3: with one shared object a
    // memoised mint was unobservable).
    const pairs: [bigint, string][] = [[program, "tag:program"], [buffer, "tag:buffer"]];
    for (const [handle, expected] of pairs) {
      assert.equal(handleSegment(handle), HANDLE_SEGMENTS.webgl);
      const minted = globalThis.__webglObjectHandles.get(handle) as { tag: string };
      assert.equal(`tag:${minted.tag}`, expected);
    }
    assert.equal(globalThis.__webglObjectHandles.get(location), objects.location);
    // MUT:webgl-mint-identity — a memoised createProgram/createBuffer (one
    // object for two mints) reds this: two mints must be two numbers AND two
    // objects, exactly like createShader's pin below.
    const program2 = glue.createProgram(ctx);
    const buffer2 = glue.createBuffer(ctx);
    assert.notEqual(program2, program, "two createProgram calls mint two handles");
    assert.notEqual(buffer2, buffer, "two createBuffer calls mint two handles");
    assert.notEqual(
      globalThis.__webglObjectHandles.get(program2),
      globalThis.__webglObjectHandles.get(program),
      "two createProgram calls store two objects",
    );
    assert.equal((globalThis.__webglObjectHandles.get(shader) as { tag: string }).tag, "shader");
    assert.equal(new Set([shader, program, buffer, location]).size, 4, "four objects, four numbers");
    assert.equal(glue.getUniformLocation(ctx, program, "missing"), undefined, "a missing uniform location is none");
    assert.throws(() => glue.clear(shader, 1), /is not a context/, "a shader handle must not be accepted as self");
  });
});

test("a null mint (the DOM refusing to create) answers WEBGL_NO_OBJECT, which the next op refuses by segment", () => {
  withInstance(() => {
    const glue = exportsOf();
    const { element } = fakeWebGLCanvas({ nullMint: true, lost: true });
    const canvas = globalThis.__storeElement(element);
    const ctx = glue.getContext(canvas, 1);
    assert.equal(glue.isContextLost(ctx), true);
    assert.equal(glue.createShader(ctx, 0x8b31), WEBGL_NO_OBJECT);
    assert.equal(glue.createProgram(ctx), WEBGL_NO_OBJECT, "create-program answers the same none");
    assert.equal(glue.createBuffer(ctx), WEBGL_NO_OBJECT, "create-buffer answers the same none");
    // MUT:webgl2-factory-bypasses-mint — the WebGL 2 factories go through the same `mint()`: a null texture,
    // vertex array or framebuffer is the same loud none, never a stored null
    // (the adversarial seat found the first cut bypassing it).
    assert.equal(glue.createTexture(ctx), WEBGL_NO_OBJECT, "create-texture answers the same none");
    assert.equal(glue.createVertexArray(ctx), WEBGL_NO_OBJECT, "create-vertex-array answers the same none");
    assert.equal(glue.createFramebuffer(ctx), WEBGL_NO_OBJECT, "create-framebuffer answers the same none");
    assert.equal(WEBGL_NO_OBJECT, 0n);
    assert.throws(() => glue.compileShader(ctx, WEBGL_NO_OBJECT), /wrong segment/, "the none must be loud at its next use");
  });
});

// MUT:webgl-mint-undefined-arm — `mint()` defends against BOTH null and
// undefined. A conforming WebIDL implementation answers `T | null`, so the
// undefined arm is defensive; it was dead and unpinned (round-10 mutation S3).
// Dropping `|| object === undefined` from mint() reds this test.
test("an undefined mint also answers WEBGL_NO_OBJECT, not a stored undefined", () => {
  withInstance(() => {
    const glue = exportsOf();
    const { element } = fakeWebGLCanvas({ undefinedMint: true });
    const canvas = globalThis.__storeElement(element);
    const ctx = glue.getContext(canvas, 1);
    assert.equal(glue.createShader(ctx, 0x8b31), WEBGL_NO_OBJECT, "an undefined mint is the loud none");
    assert.equal(glue.createProgram(ctx), WEBGL_NO_OBJECT);
    assert.equal(glue.createBuffer(ctx), WEBGL_NO_OBJECT);
    assert.throws(() => glue.compileShader(ctx, WEBGL_NO_OBJECT), /wrong segment/);
  });
});

// ---------------------------------------------------------------------------
// 3. Behaviour: every op forwards its arguments verbatim, floats included.
// ---------------------------------------------------------------------------
test("every op reaches the context with exactly the arguments the guest passed", () => {
  withInstance(() => {
    const glue = exportsOf();
    const { element, objects, calls, setPendingError } = fakeWebGLCanvas();
    const canvas = globalThis.__storeElement(element);
    const ctx = glue.getContext(canvas, 1);
    const one = (name: string) => {
      const hits = calls.filter(([n]) => n === name);
      // MUT:webgl-assertion-message — the message interpolates only the COUNT,
      // never the rows: a raw-handle regression puts a bigint in `hits`, and
      // JSON.stringify would throw before this assertion could report the
      // mismatch (round-9 mutation seat: comparing the raw handle reds here).
      // It is a plain string, not a function — Node's assert.equal does not
      // invoke a function message, it prints its source (round-4 seat: a forced
      // double call reds with "must be forwarded exactly once; got 2").
      assert.equal(hits.length, 1, `${name} must be forwarded exactly once; got ${hits.length}`);
      return hits[0];
    };
    /** The two-call form: an argument hard-coded to ONE value can only be
     *  caught if the same op is also called with another (round-3 adversarial
     *  finding — a single call cannot distinguish pass-through from a constant). */
    const pair = (name: string) => {
      const hits = calls.filter(([n]) => n === name);
      assert.equal(hits.length, 2, `${name} must be forwarded exactly twice; got ${hits.length}`);
      return hits;
    };

    // framebuffer — the fractions are the point (D6).
    // No argument equals the constant a regression would hard-code (round-9
    // adversarial finding: alpha 1.0, normalized false, first 0, x 0 were
    // invisible to a dropped or default-substituted argument).
    glue.clearColor(ctx, 0.2, 0.4, 0.6, 0.75);
    glue.clearColor(ctx, 0.9, 0.8, 0.7, 0.125);
    assert.deepEqual(pair("clearColor"), [
      ["clearColor", 0.2, 0.4, 0.6, 0.75],
      ["clearColor", 0.9, 0.8, 0.7, 0.125],
    ], "two different colours: neither a hard-coded default nor a transposition survives");
    glue.clear(ctx, 0x4000 | 0x100);
    glue.clear(ctx, 0x4000);
    assert.deepEqual(pair("clear"), [["clear", 0x4100], ["clear", 0x4000]]);
    // MUT:webgl-forwarding-every-argument — THE RULE THIS TEST ENFORCES (three
    // review rounds converged on it):
    //   1. every op that forwards a scalar is called with two different values
    //      somewhere in the SUITE (here for all but `get-context`, whose kind 1 /
    //      kind 0 pair lives in the door test), so an argument hard-coded to
    //      either value reds (a single call cannot distinguish pass-through
    //      from a constant — round 3);
    //   2. within one call the scalar arguments are pairwise distinct, so a
    //      transposition reds (round 1);
    //   3. object arguments are asserted as the RESOLVED DOM object, so a raw
    //      bigint handle reds (round 9 of #263).
    // MUT:webgl-forwarding-every-argument covers all three clauses; measured
    // twice, independently: 49 mutations across them (adversarial seat) and 65
    // more (mutation seat) — 0 survive.
    glue.viewport(ctx, 3, 5, 64, 48);
    glue.viewport(ctx, 7, 11, 320, 240);
    assert.deepEqual(pair("viewport"), [
      ["viewport", 3, 5, 64, 48],
      ["viewport", 7, 11, 320, 240],
    ], "each arg distinct within its call and different between the calls");
    assert.equal(glue.getError(ctx), 0);
    setPendingError(0x0502);
    assert.equal(glue.getError(ctx), 0x0502);
    assert.equal(glue.getError(ctx), 0, "reading the error clears it, as in the DOM");
    assert.equal(glue.isContextLost(ctx), false);

    // shaders and programs
    const vs = glue.createShader(ctx, 0x8b31);
    const fs = glue.createShader(ctx, 0x8b30);
    assert.notEqual(vs, fs, "two createShader calls mint two handles");
    // Structural expectations: the fake mints a fresh { tag, kind } per call, and a
    // reference-equality pin for the table lives in the same-table test above.
    const vsObject = { tag: "shader", kind: 0x8b31 };
    const fsObject = { tag: "shader", kind: 0x8b30 };
    glue.shaderSource(ctx, vs, "attribute vec2 p; void main(){ gl_Position = vec4(p, 0.0, 1.0); }");
    glue.compileShader(ctx, vs);
    assert.equal(glue.getShaderParameter(ctx, vs, 0x8b81), true);
    assert.equal(glue.getShaderParameter(ctx, vs, 0x8b80), false, "a second pname: a hard-coded one reds");
    // The DOM's null here is the fake's default (a deleted shader answers null in
    // Chromium; a CLEAN shader answers the empty string — the arm the next test
    // pins).
    assert.equal(glue.getShaderInfoLog(ctx, vs), undefined, "the DOM's null log answers none; the empty string is the other arm");
    glue.shaderSource(ctx, fs, "precision mediump float; void main(){ gl_FragColor = vec4(1.0, 0.5, 0.25, 1.0); }");
    glue.compileShader(ctx, fs);
    const program = glue.createProgram(ctx);
    glue.attachShader(ctx, program, vs);
    glue.attachShader(ctx, program, fs);
    glue.linkProgram(ctx, program);
    assert.equal(glue.getProgramParameter(ctx, program, 0x8b82), false);
    assert.equal(glue.getProgramParameter(ctx, program, 0x8b83), true, "a second pname");
    assert.equal(glue.getProgramInfoLog(ctx, program), "link failed: no varyings");
    glue.useProgram(ctx, program);
    assert.equal(glue.getAttribLocation(ctx, program, "a_position"), 1);
    assert.equal(glue.getAttribLocation(ctx, program, "a_normal"), 2, "the fake answers per name, so the name is load-bearing");
    const uColor = glue.getUniformLocation(ctx, program, "u_color");
    assert.equal(glue.getUniformLocation(ctx, program, "u_time"), uColor, "a second name resolves to the same location object, so the same handle");
    assert.deepEqual(pair("getAttribLocation"), [
      ["getAttribLocation", { tag: "program" }, "a_position"],
      ["getAttribLocation", { tag: "program" }, "a_normal"],
    ], "two names reach the DOM");
    assert.deepEqual(pair("getUniformLocation").map((c) => c[2]), ["u_color", "u_time"]);
    assert.deepEqual(calls.filter(([n]) => n === "attachShader"), [
      ["attachShader", { tag: "program" }, vsObject],
      ["attachShader", { tag: "program" }, fsObject],
    ]);

    // buffers and attributes
    const buffer = glue.createBuffer(ctx);
    // ELEMENT_ARRAY_BUFFER, not the ARRAY_BUFFER a regression would hard-code.
    glue.bindBuffer(ctx, 0x8893, buffer);
    glue.bindBuffer(ctx, 0x8892, buffer);
    assert.deepEqual(pair("bindBuffer"), [
      ["bindBuffer", 0x8893, { tag: "buffer" }],
      ["bindBuffer", 0x8892, { tag: "buffer" }],
    ], "two targets: a hard-coded ARRAY_BUFFER reds");
    glue.bufferDataF32(ctx, 0x8893, [-0.5, -0.5, 0.5, -0.5, 0.0, 0.5], 0x88e4);
    glue.bufferDataF32(ctx, 0x8892, new Float32Array([0.25, 0.75]), 0x88e8);
    glue.bufferDataU16(ctx, 0x8892, [0, 1, 2], 0x88e8);
    glue.bufferDataU16(ctx, 0x8893, [3, 4], 0x88e4);
    assert.deepEqual(calls.filter(([n]) => n === "bufferData"), [
      ["bufferData", 0x8893, "Float32Array", [-0.5, -0.5, 0.5, -0.5, 0, 0.5], 0x88e4],
      ["bufferData", 0x8892, "Float32Array", [0.25, 0.75], 0x88e8],
      ["bufferData", 0x8892, "Uint16Array", [0, 1, 2], 0x88e8],
      ["bufferData", 0x8893, "Uint16Array", [3, 4], 0x88e4],
    ], "list<f32> / list<u16> reach the DOM as typed arrays with the values intact, and both targets / usages vary");
    glue.enableVertexAttribArray(ctx, 3);
    glue.enableVertexAttribArray(ctx, 7);
    assert.deepEqual(pair("enableVertexAttribArray"), [["enableVertexAttribArray", 3], ["enableVertexAttribArray", 7]]);
    // Two calls: the boolean arm cannot be distinct from both `true` and `false`
    // in one call, so both arms are exercised; every other argument is distinct
    // from its siblings and from 0 / 1.
    glue.vertexAttribPointer(ctx, 2, 3, true, 16, 12);
    glue.vertexAttribPointer(ctx, 3, 2, false, 8, 4);
    assert.deepEqual(calls.filter(([n]) => n === "vertexAttribPointer"), [
      ["vertexAttribPointer", 2, 3, GL.FLOAT, true, 16, 12],
      ["vertexAttribPointer", 3, 2, GL.FLOAT, false, 8, 4],
    ], "type is the FLOAT the WIT fixes; both normalized arms reach the DOM as given");

    // uniforms and drawing
    // MUT:webgl-forwarding-every-argument — each uniform op is called TWICE with
    // different values: within a call the arguments are pairwise distinct (a
    // transposition reds), and between the calls every value differs (a
    // hard-coded constant reds).
    glue.uniform1f(ctx, uColor, 0.5);
    glue.uniform1f(ctx, uColor, -0.25);
    glue.uniform2f(ctx, uColor, 0.25, 0.75);
    glue.uniform2f(ctx, uColor, 0.125, 0.375);
    glue.uniform3f(ctx, uColor, 0.125, 0.5, 0.25);
    glue.uniform3f(ctx, uColor, 0.75, 0.875, 0.375);
    glue.uniform4f(ctx, uColor, 0.75, 0.5, 0.25, 0.875);
    glue.uniform4f(ctx, uColor, 0.125, 0.375, 0.625, 0.0625);
    glue.uniform1i(ctx, uColor, -7);
    glue.uniform1i(ctx, uColor, 23);
    const location = { tag: "location" };
    assert.deepEqual(pair("uniform1f").map((c) => c[2]), [0.5, -0.25]);
    assert.deepEqual(pair("uniform2f").map((c) => c.slice(2)), [[0.25, 0.75], [0.125, 0.375]]);
    assert.deepEqual(pair("uniform3f").map((c) => c.slice(2)), [[0.125, 0.5, 0.25], [0.75, 0.875, 0.375]]);
    assert.deepEqual(pair("uniform4f").map((c) => c.slice(2)), [[0.75, 0.5, 0.25, 0.875], [0.125, 0.375, 0.625, 0.0625]]);
    assert.deepEqual(pair("uniform1i").map((c) => c[2]), [-7, 23]);
    for (const name of ["uniform1f", "uniform2f", "uniform3f", "uniform4f", "uniform1i"]) {
      assert.deepEqual(calls.filter(([n]) => n === name).map((c) => c[1]), [location, location], `${name} takes the resolved location`);
    }
    // Two modes each, neither the TRIANGLES a regression would hard-code.
    glue.drawArrays(ctx, 0x5, 2, 3);
    glue.drawArrays(ctx, 0x6, 5, 7);
    assert.deepEqual(pair("drawArrays"), [
      ["drawArrays", 0x5, 2, 3],
      ["drawArrays", 0x6, 5, 7],
    ]);
    // TRIANGLE_FAN + UNSIGNED_INT then TRIANGLE_STRIP + UNSIGNED_SHORT: both
    // the mode and the index type vary, so neither can be a constant.
    glue.drawElements(ctx, 0x6, 9, 0x1405, 12);
    glue.drawElements(ctx, 0x5, 6, 0x1403, 4);
    assert.deepEqual(pair("drawElements"), [
      ["drawElements", 0x6, 9, 0x1405, 12],
      ["drawElements", 0x5, 6, 0x1403, 4],
    ]);

    // readback: two rectangles, four coordinates each, pairwise distinct and
    // different between the calls — so neither a transposition nor a constant
    // survives (the round-3 finding was x == height here).
    const pixels = glue.readPixelsRgbaU8(ctx, 7, 5, 2, 3);
    const pixels2 = glue.readPixelsRgbaU8(ctx, 4, 9, 1, 2);
    assert.ok(pixels instanceof Uint8Array, "readback is a list<u8>");
    assert.deepEqual(pair("readPixels"), [
      ["readPixels", 7, 5, 2, 3, GL.RGBA, GL.UNSIGNED_BYTE],
      ["readPixels", 4, 9, 1, 2, GL.RGBA, GL.UNSIGNED_BYTE],
    ]);
    assert.deepEqual(
      pixels,
      new Uint8Array([0, 7, 14, 21, 28, 35, 42, 49, 56, 63, 70, 77, 84, 91, 98, 105, 112, 119, 126, 133, 140, 147, 154, 161]),
      "the bytes the DOM wrote come back unchanged (width * height * 4)",
    );
    assert.deepEqual(pixels2, new Uint8Array([0, 7, 14, 21, 28, 35, 42, 49]), "the second rectangle is sized by its own dimensions");

    glue.deleteShader(ctx, vs);
    glue.deleteProgram(ctx, program);
    assert.deepEqual(one("deleteShader"), ["deleteShader", vsObject]);
    assert.deepEqual(one("deleteProgram"), ["deleteProgram", { tag: "program" }]);
    assert.deepEqual(calls.filter(([n]) => n === "shaderSource").map((c) => c[1]), [vsObject, fsObject], "each shader source reaches its own shader");

    // MUT:webgl-forwarding-every-argument — the nine ops whose arguments no
    // earlier assertion covered (round-9 adversarial finding): the DOM must
    // receive the RESOLVED object (never the raw bigint handle), the exact
    // source text, and the exact pname — a raw-handle edit throws in a real
    // browser, but a dropped text or a hardcoded pname is silent.
    const shaderSourceCalls = calls.filter(([n]) => n === "shaderSource");
    assert.deepEqual(shaderSourceCalls, [
      ["shaderSource", vsObject, "attribute vec2 p; void main(){ gl_Position = vec4(p, 0.0, 1.0); }"],
      ["shaderSource", fsObject, "precision mediump float; void main(){ gl_FragColor = vec4(1.0, 0.5, 0.25, 1.0); }"],
    ], "the source text reaches its own shader, both times");
    assert.deepEqual(calls.filter(([n]) => n === "compileShader"), [
      ["compileShader", vsObject],
      ["compileShader", fsObject],
    ], "each compile reaches its own shader");
    assert.deepEqual(pair("getShaderParameter"), [
      ["getShaderParameter", vsObject, 0x8b81],
      ["getShaderParameter", vsObject, 0x8b80],
    ], "the shader object and both pnames, forwarded");
    assert.deepEqual(one("getShaderInfoLog"), ["getShaderInfoLog", vsObject]);
    assert.deepEqual(one("linkProgram"), ["linkProgram", { tag: "program" }]);
    assert.deepEqual(pair("getProgramParameter"), [
      ["getProgramParameter", { tag: "program" }, 0x8b82],
      ["getProgramParameter", { tag: "program" }, 0x8b83],
    ]);
    assert.deepEqual(one("getProgramInfoLog"), ["getProgramInfoLog", { tag: "program" }]);
    assert.deepEqual(one("useProgram"), ["useProgram", { tag: "program" }]);
    assert.deepEqual(pair("getUniformLocation"), [
      ["getUniformLocation", { tag: "program" }, "u_color"],
      ["getUniformLocation", { tag: "program" }, "u_time"],
    ], "the program object and both names, forwarded");

    // -- WebGL 2: the same rule, every op. Two calls with distinct scalars
    // MUT:webgl2-forwarding-every-argument — (a constant reds), pairwise distinct within a call (a transposition reds),
    // object arguments as the RESOLVED DOM object (a raw handle reds).
    const tex = glue.createTexture(ctx);
    const tex2 = glue.createTexture(ctx);
    assert.notEqual(tex, tex2, "two createTexture calls mint two handles");
    const texObject = { tag: "texture" };
    glue.activeTexture(ctx, 0x84c2);
    glue.activeTexture(ctx, 0x84c3);
    assert.deepEqual(pair("activeTexture"), [["activeTexture", 0x84c2], ["activeTexture", 0x84c3]]);
    glue.bindTexture(ctx, 0x0de1, tex);
    glue.bindTexture(ctx, 0x0de0, tex2);
    glue.bindTexture(ctx, 0x0de1, 0n);
    assert.deepEqual(calls.filter(([n]) => n === "bindTexture"), [["bindTexture", 0x0de1, texObject], ["bindTexture", 0x0de0, texObject], ["bindTexture", 0x0de1, null]], "a texture of 0 unbinds");
    glue.texParameterI(ctx, 0x0de1, 0x2801, 0x2601);
    glue.texParameterI(ctx, 0x0de0, 0x2800, 0x2600);
    assert.deepEqual(pair("texParameteri"), [["texParameteri", 0x0de1, 0x2801, 0x2601], ["texParameteri", 0x0de0, 0x2800, 0x2600]]);
    // An empty `pixels` is an allocate-without-copy (null to the DOM); a
    // non-empty one arrives as a Uint8Array of the same bytes.
    glue.texImage2D(ctx, 0x0de1, 0, 0x8058, 16, 8, 0, 0x1908, 0x1401, []);
    glue.texImage2D(ctx, 0x0de1, 1, 0x8058, 4, 2, 0, 0x1908, 0x1401, [1, 2, 3, 4]);
    const texCalls = pair("texImage2D");
    assert.deepEqual(texCalls[0], ["texImage2D", 0x0de1, 0, 0x8058, 16, 8, 0, 0x1908, 0x1401, null], "empty pixels = null");
    assert.equal(texCalls[1][9].constructor.name, "Uint8Array");
    assert.deepEqual(Array.from(texCalls[1][9] as ArrayLike<number>), [1, 2, 3, 4]);
    glue.generateMipmap(ctx, 0x0de1);
    assert.deepEqual(one("generateMipmap"), ["generateMipmap", 0x0de1]);
    glue.deleteTexture(ctx, tex);
    assert.deepEqual(one("deleteTexture"), ["deleteTexture", texObject]);

    const vao = glue.createVertexArray(ctx);
    glue.bindVertexArray(ctx, vao);
    glue.bindVertexArray(ctx, 0n);
    assert.deepEqual(pair("bindVertexArray"), [["bindVertexArray", { tag: "vao" }], ["bindVertexArray", null]], "a zero handle unbinds");
    glue.deleteVertexArray(ctx, vao);
    assert.deepEqual(one("deleteVertexArray"), ["deleteVertexArray", { tag: "vao" }]);

    const buf = glue.createBuffer(ctx);
    const bufObject = { tag: "buffer" };
    glue.bindBuffer(ctx, 0x8892, 0n);
    assert.deepEqual(calls.filter(([n]) => n === "bindBuffer").at(-1), ["bindBuffer", 0x8892, null], "a buffer of 0 unbinds");
    // bufferData is shared with the WebGL 1 ops above, so take the LAST calls.
    const bufferCallsBefore = calls.filter(([n]) => n === "bufferData").length;
    glue.bufferDataU8(ctx, 0x8892, [5, 6, 7], 0x88e4);
    glue.bufferDataU8(ctx, 0x8893, [8, 9], 0x88e5);
    glue.bufferDataU32(ctx, 0x8894, [4000000000, 7], 0x88e4);
    assert.deepEqual(calls.filter(([n]) => n === "bufferData").slice(bufferCallsBefore), [
      ["bufferData", 0x8892, "Uint8Array", [5, 6, 7], 0x88e4],
      ["bufferData", 0x8893, "Uint8Array", [8, 9], 0x88e5],
      ["bufferData", 0x8894, "Uint32Array", [4000000000, 7], 0x88e4],
    ], "u8 and u32 keep their width and their bytes");
    glue.deleteBuffer(ctx, buf);
    assert.deepEqual(one("deleteBuffer"), ["deleteBuffer", bufObject]);

    // A REAL location handle (the table mints it), not a plain object: the
    // segment lookup is a bigint shift and a plain object is a TypeError.
    const loc = glue.getUniformLocation(ctx, program, "u_mvp");
    const locObject = { tag: "location" };
    glue.uniformMatrix4fv(ctx, loc, false, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]);
    glue.uniformMatrix4fv(ctx, loc, true, [16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1]);
    const m4 = pair("uniformMatrix4fv");
    assert.deepEqual(m4[0], ["uniformMatrix4fv", locObject, false, [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]], "column-major, 16 floats, transpose forwarded");
    assert.equal(m4[1][2], true, "the transpose flag is forwarded, not fixed");
    glue.uniformMatrix3fv(ctx, loc, false, [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert.deepEqual(one("uniformMatrix3fv"), ["uniformMatrix3fv", locObject, false, [1, 2, 3, 4, 5, 6, 7, 8, 9]]);
    glue.uniform2i(ctx, loc, 3, 5);
    glue.uniform2i(ctx, loc, 7, 11);
    assert.deepEqual(pair("uniform2i"), [["uniform2i", locObject, 3, 5], ["uniform2i", locObject, 7, 11]]);
    glue.uniform3i(ctx, loc, 2, 4, 6);
    assert.deepEqual(one("uniform3i"), ["uniform3i", locObject, 2, 4, 6]);

    glue.enable(ctx, 0x0b71);
    glue.disable(ctx, 0x0b71);
    assert.deepEqual(one("enable"), ["enable", 0x0b71]);
    assert.deepEqual(one("disable"), ["disable", 0x0b71]);
    glue.depthFunc(ctx, 0x0203);
    glue.depthFunc(ctx, 0x0201);
    assert.deepEqual(pair("depthFunc"), [["depthFunc", 0x0203], ["depthFunc", 0x0201]]);
    glue.cullFace(ctx, 0x0404);
    glue.cullFace(ctx, 0x0405);
    assert.deepEqual(pair("cullFace"), [["cullFace", 0x0404], ["cullFace", 0x0405]]);
    glue.blendFunc(ctx, 0x0302, 0x0303);
    glue.blendFunc(ctx, 0x0300, 0x0301);
    assert.deepEqual(pair("blendFunc"), [["blendFunc", 0x0302, 0x0303], ["blendFunc", 0x0300, 0x0301]]);
    glue.clearDepth(ctx, 0.25);
    glue.clearDepth(ctx, 0.75);
    assert.deepEqual(pair("clearDepth"), [["clearDepth", 0.25], ["clearDepth", 0.75]], "the depth stays a fraction");

    const fbo = glue.createFramebuffer(ctx);
    const fboObject = { tag: "fbo" };
    glue.bindFramebuffer(ctx, 0x8d40, fbo);
    glue.bindFramebuffer(ctx, 0x8d40, 0n);
    assert.deepEqual(pair("bindFramebuffer"), [["bindFramebuffer", 0x8d40, fboObject], ["bindFramebuffer", 0x8d40, null]], "a zero handle binds the canvas");
    glue.framebufferTexture2D(ctx, 0x8d40, 0x8ce0, 0x0de1, tex2, 0);
    glue.framebufferTexture2D(ctx, 0x8d40, 0x8ce1, 0x0de0, tex, 1);
    glue.framebufferTexture2D(ctx, 0x8d40, 0x8ce0, 0x0de1, 0n, 0);
    assert.deepEqual(calls.filter(([n]) => n === "framebufferTexture2D").at(-1), ["framebufferTexture2D", 0x8d40, 0x8ce0, 0x0de1, null, 0], "a texture of 0 detaches");
    assert.deepEqual(calls.filter(([n]) => n === "framebufferTexture2D").slice(0, 2), [
      ["framebufferTexture2D", 0x8d40, 0x8ce0, 0x0de1, texObject, 0],
      ["framebufferTexture2D", 0x8d40, 0x8ce1, 0x0de0, texObject, 1],
    ]);
    assert.equal(glue.checkFramebufferStatus(ctx, 0x8d40), 0x8cd5, "the status crosses as the DOM's number");
    glue.deleteFramebuffer(ctx, fbo);
    assert.deepEqual(one("deleteFramebuffer"), ["deleteFramebuffer", fboObject]);

    glue.drawElementsInstanced(ctx, 0x0004, 6, 0x1403, 4, 3);
    glue.drawElementsInstanced(ctx, 0x0005, 9, 0x1405, 8, 5);
    assert.deepEqual(pair("drawElementsInstanced"), [
      ["drawElementsInstanced", 0x0004, 6, 0x1403, 4, 3],
      ["drawElementsInstanced", 0x0005, 9, 0x1405, 8, 5],
    ]);
    glue.drawArraysInstanced(ctx, 0x0004, 2, 6, 3);
    glue.drawArraysInstanced(ctx, 0x0005, 3, 9, 5);
    assert.deepEqual(pair("drawArraysInstanced"), [
      ["drawArraysInstanced", 0x0004, 2, 6, 3],
      ["drawArraysInstanced", 0x0005, 3, 9, 5],
    ]);

    // MUT:webgl2-second-calls — the ops above that were called once get a second call with a
    // different scalar, so an argument hard-coded to the first value reds.
    glue.generateMipmap(ctx, 0x0de0);
    assert.deepEqual(pair("generateMipmap"), [["generateMipmap", 0x0de1], ["generateMipmap", 0x0de0]]);
    glue.deleteTexture(ctx, tex2);
    assert.equal(calls.filter(([n]) => n === "deleteTexture").length, 2, "deleteTexture twice");
    const vao2 = glue.createVertexArray(ctx);
    assert.notEqual(vao, vao2, "two vertex arrays are two handles");
    glue.deleteVertexArray(ctx, vao2);
    assert.equal(calls.filter(([n]) => n === "deleteVertexArray").length, 2, "deleteVertexArray twice");
    glue.bufferDataU32(ctx, 0x8893, [9, 8], 0x88e5);
    assert.deepEqual(calls.filter(([n]) => n === "bufferData").at(-1), ["bufferData", 0x8893, "Uint32Array", [9, 8], 0x88e5]);
    const buf2 = glue.createBuffer(ctx);
    glue.deleteBuffer(ctx, buf2);
    assert.equal(calls.filter(([n]) => n === "deleteBuffer").length, 2, "deleteBuffer twice");
    glue.uniformMatrix3fv(ctx, loc, true, [9, 8, 7, 6, 5, 4, 3, 2, 1]);
    assert.deepEqual(calls.filter(([n]) => n === "uniformMatrix3fv").at(-1), ["uniformMatrix3fv", locObject, true, [9, 8, 7, 6, 5, 4, 3, 2, 1]]);
    glue.uniform3i(ctx, loc, 9, 7, 5);
    assert.deepEqual(pair("uniform3i"), [["uniform3i", locObject, 2, 4, 6], ["uniform3i", locObject, 9, 7, 5]]);
    glue.enable(ctx, 0x0b44);
    glue.disable(ctx, 0x0b44);
    assert.deepEqual(pair("enable"), [["enable", 0x0b71], ["enable", 0x0b44]]);
    assert.deepEqual(pair("disable"), [["disable", 0x0b71], ["disable", 0x0b44]]);
    assert.equal(glue.checkFramebufferStatus(ctx, 0x8ca8), 0x8cd5, "the READ target answers the same");
    assert.deepEqual(pair("checkFramebufferStatus"), [["checkFramebufferStatus", 0x8d40], ["checkFramebufferStatus", 0x8ca8]]);
    const fbo2 = glue.createFramebuffer(ctx);
    glue.deleteFramebuffer(ctx, fbo2);
    assert.equal(calls.filter(([n]) => n === "deleteFramebuffer").length, 2, "deleteFramebuffer twice");

    // get-parameter: a number crosses, an array (VIEWPORT's shape) is none.
    assert.equal(glue.getParameter(ctx, 0x0d33), 16384);
    assert.equal(glue.getParameter(ctx, 0x8dfb), 1024, "a second limit, so a constant reds");
    assert.equal(glue.getParameter(ctx, 0x0ba2), undefined, "a non-number answer is none");
  });
});

// The empty-string arm of `option<string>`: a live shader with no diagnostics
// answers "" and that must cross as "" — never collapsed into the WIT none
// (the WIT doc says so; measured on Chromium). MUT:webgl-empty-info-log-arm
test("an empty info log crosses as an empty string, not none", () => {
  withInstance(() => {
    const glue = exportsOf();
    const { element } = fakeWebGLCanvas();
    const canvas = globalThis.__storeElement(element);
    const ctx = glue.getContext(canvas, 1);
    const shader = glue.createShader(ctx, 0x8b31);
    const gl = element.getContext("webgl2") as Record<string, (...a: unknown[]) => unknown>;
    gl.getShaderInfoLog = () => "";
    assert.equal(glue.getShaderInfoLog(ctx, shader), "", "no diagnostics is the empty string");
    assert.notEqual(glue.getShaderInfoLog(ctx, shader), undefined);
  });
});

// The `option<bool>` null arm: a status query answering null (an unusable
// shader, a lost parameter) must cross as the WIT none, never as `false`.
// MUT:webgl-optional-bool-null-arm
test("a null status query answers none, not false", () => {
  withInstance(() => {
    const glue = exportsOf();
    const { element } = fakeWebGLCanvas();
    const canvas = globalThis.__storeElement(element);
    const ctx = glue.getContext(canvas, 1);
    const shader = glue.createShader(ctx, 0x8b31);
    const program = glue.createProgram(ctx);
    // Make the fake answer null for these two queries only.
    const gl = element.getContext("webgl2") as Record<string, (...a: unknown[]) => unknown>;
    gl.getShaderParameter = () => null;
    gl.getProgramParameter = () => null;
    assert.equal(glue.getShaderParameter(ctx, shader, 0x8b81), undefined, "null status is none");
    assert.equal(glue.getProgramParameter(ctx, program, 0x8b82), undefined, "null status is none");
  });
});

test("a webgl object first reached as a NODE still answers a handle its own table resolves", () => {
  // `__nodeIdentity` is shared with the node / text / element / canvas stores.
  // When the SAME object was stored as a node first, its known number sits in the
  // ELEMENT segment; re-using it would make get-context answer a number that every
  // webgl op then refuses by segment (a usable-looking dead handle — the class the
  // segment work exists to end). The store must mint in its own segment instead.
  // MUT:webgl-identity-segment-reuse
  withInstance(() => {
    const glue = exportsOf();
    const { element, gl, calls } = fakeWebGLCanvas();
    const canvas = globalThis.__storeElement(element);
    // The GL context object also lives in the node domain here on purpose.
    (gl as unknown as { nodeType: number }).nodeType = 1;
    const asNode = globalThis.__storeNode(gl as unknown as Node);
    assert.notEqual(globalThis.__nodeIdentity.get(gl), undefined, "the context now carries a node-segment identity handle");
    const ctx = glue.getContext(canvas, 1);
    assert.notEqual(ctx, asNode, "the context must NOT re-use the node-segment number");
    assert.equal(handleSegment(ctx), HANDLE_SEGMENTS.webgl, "the answered handle is minted in the webgl segment");
    glue.clear(ctx, 0x4000);
    assert.deepEqual(calls.filter(([n]) => n === "clear"), [["clear", 0x4000]], "the answered handle must drive the GL context");
  });
});

// Every element/node/text store — the globals the glue modules see AND the
// module twins in `helpers.ts` — must refuse to adopt a webgl-segment number.
// Each runs on a FRESH GL object that only the webgl store has seen, so a
// store's own guard is what decides the answer (no earlier node store in the
// same test can mask it — R2 round-3 finding).
const IDENTITY_STORES: [string, (obj: unknown) => bigint | undefined][] = [
  ["__storeElement", (o) => globalThis.__storeElement(o as Node)],
  ["__storeNode", (o) => globalThis.__storeNode(o as Node)],
  ["__storeText", (o) => globalThis.__storeText(o as Text)],
  ["helpers.storeElement", (o) => helpers.storeElement(o as Node)],
  ["helpers.storeNode", (o) => helpers.storeNode(o as Node)],
  ["helpers.storeText", (o) => helpers.storeText(o as Text)],
];
for (const [label, store] of IDENTITY_STORES) {
  test(`${label} on a GL object answers an element-segment handle, not the webgl number`, () => {
    // MUT:element-store-reuses-webgl-number
    withInstance(() => {
      const glue = exportsOf();
      const { element, gl, calls } = fakeWebGLCanvas();
      const canvas = globalThis.__storeElement(element);
      const ctx = glue.getContext(canvas, 1);
      // The GL context object carries what each store needs (nodeType for
      // element/node, data for text) and has NEVER been stored by them.
      const obj = gl as unknown as { nodeType: number; tagName: string; data: string };
      obj.nodeType = 1;
      obj.tagName = "CANVAS";
      obj.data = "gl";
      const h = store(obj);
      assert.notEqual(h, ctx, `${label} must not answer the webgl-segment number`);
      assert.equal(handleSegment(h as bigint), HANDLE_SEGMENTS.element, `${label} mints in the element segment`);
      assert.equal(globalThis.__nodeIdentity.get(gl), h, `${label} re-registers itself in the identity table`);
      glue.clear(ctx, 0x4000);
      assert.deepEqual(calls.filter(([n]) => n === "clear"), [["clear", 0x4000]], "the webgl handle still resolves after the store");
    });
  });
}

test("get-context refuses a foreign or dead canvas handle with a throw (not a none arm)", () => {
  // The WIT doc says a non-live element handle is refused; `none` is only the
  // DOM's null. Pinned so the doc and the adapter cannot drift (R2 round-3).
  withInstance(() => {
    const glue = exportsOf();
    const { element } = fakeWebGLCanvas();
    const canvas = globalThis.__storeElement(element);
    const ctx = glue.getContext(canvas, 1);
    assert.throws(() => glue.getContext(0n, 1), /Element handle 0 not found/, "a dead handle is refused");
    assert.throws(() => glue.getContext(ctx, 1), /wrong segment/, "a webgl handle is not an element handle");
    // Precedence, as the WIT doc states it: an unknown kind answers `none`
    // BEFORE the canvas is looked at — even for a dead or foreign handle.
    assert.equal(glue.getContext(0n, 2), undefined, "an unknown kind answers none without looking at the canvas");
    assert.equal(glue.getContext(ctx, 7), undefined, "an unknown kind answers none for a foreign handle too");
  });
});
test("read-pixels-rgba-u8 refuses a negative size instead of clamping it silently", () => {
  // The WIT contract is width * height * 4 bytes; a clamped buffer with an
  // unclamped DOM call would be two different rectangles in one op (R1 finding).
  withInstance(() => {
    const glue = exportsOf();
    const { element, calls } = fakeWebGLCanvas();
    const canvas = globalThis.__storeElement(element);
    const ctx = glue.getContext(canvas, 1);
    assert.throws(() => glue.readPixelsRgbaU8(ctx, 0, 0, -3, 1), /negative/, "negative width must throw");
    assert.throws(() => glue.readPixelsRgbaU8(ctx, 0, 0, 1, -1), /negative/, "negative height must throw");
    assert.equal(calls.filter(([n]) => n === "readPixels").length, 0, "a refused call must not reach the DOM");
    const zero = glue.readPixelsRgbaU8(ctx, 0, 0, 0, 4);
    assert.equal(zero.length, 0, "a zero width is a legal empty rectangle");
  });
});
test("dispose empties the webgl table and a disposed instance's numbers stop resolving", () => {
  const instance = createInstance();
  const glue = exportsOf();
  const { element } = fakeWebGLCanvas();
  let ctx: bigint | undefined;
  runWith(instance, () => {
    const canvas = globalThis.__storeElement(element);
    ctx = glue.getContext(canvas, 1);
    glue.createBuffer(ctx);
    assert.equal(instance.tables.webglObjectHandles.size, 2);
  });
  assert.equal(disposeInstance(instance), true);
  assert.equal(instance.tables.webglObjectHandles.size, 0);
  // After dispose the accessors answer a fresh instance whose table is empty.
  assert.throws(() => glue.clear(ctx as bigint, 1), /not found/);
});


// MUT:webgl2-guard-table — the generation guard, driven over EVERY WebGL 2 op. 26 of the 31 methods exist
// on a WebGL 1 context too, so the DOM would run them with WebGL 1 semantics and
// answer a GL error nobody reads; the host checks the generation and throws,
// naming the op. The adversarial seat measured the first cut of this test sampling
// five ops and found the other 26 could drop the guard and stay green, so this
// table is the whole interface, and the count is pinned.
test("every WebGL 2 op refuses a webgl (1) context, naming the op and the way out", () => {
  withInstance(() => {
    const glue = exportsOf();
    const { element, calls } = fakeWebGLCanvas();
    const canvas = globalThis.__storeElement(element);
    const ctx = glue.getContext(canvas, 0);
    assert.ok(ctx, "a webgl context is minted");
    calls.length = 0;
    // One row per WebGL 2 op, each with at least one argument so the op's own
    // arity is exercised. The handles are plain numbers on purpose: the guard
    // throws before any of them is looked up, so a row that resolved its
    // handle first would be testing the lookup, not the guard.
    const loc = 1n;
    const tex = 2n;
    const vao = 3n;
    const buf = 4n;
    const fbo = 5n;
    const every: Array<[string, () => unknown]> = [
      ["active-texture", () => glue.activeTexture(ctx, 0x84c2)],
      ["create-texture", () => glue.createTexture(ctx)],
      ["bind-texture", () => glue.bindTexture(ctx, 0x0de1, tex)],
      ["tex-parameter-i", () => glue.texParameterI(ctx, 0x0de1, 0x2801, 0x2601)],
      ["tex-image2-d", () => glue.texImage2D(ctx, 0x0de1, 0, 0x8058, 1, 1, 0, 0x1908, 0x1401, [])],
      ["generate-mipmap", () => glue.generateMipmap(ctx, 0x0de1)],
      ["delete-texture", () => glue.deleteTexture(ctx, tex)],
      ["create-vertex-array", () => glue.createVertexArray(ctx)],
      ["bind-vertex-array", () => glue.bindVertexArray(ctx, vao)],
      ["delete-vertex-array", () => glue.deleteVertexArray(ctx, vao)],
      ["buffer-data-u8", () => glue.bufferDataU8(ctx, 0x8892, [1], 0x88e4)],
      ["buffer-data-u32", () => glue.bufferDataU32(ctx, 0x8893, [1], 0x88e4)],
      ["delete-buffer", () => glue.deleteBuffer(ctx, buf)],
      ["uniform-matrix-4fv", () => glue.uniformMatrix4fv(ctx, loc, false, new Array(16).fill(1))],
      ["uniform-matrix-3fv", () => glue.uniformMatrix3fv(ctx, loc, false, new Array(9).fill(1))],
      ["uniform-2i", () => glue.uniform2i(ctx, loc, 1, 2)],
      ["uniform-3i", () => glue.uniform3i(ctx, loc, 1, 2, 3)],
      ["enable", () => glue.enable(ctx, 0x0b71)],
      ["disable", () => glue.disable(ctx, 0x0b71)],
      ["depth-func", () => glue.depthFunc(ctx, 0x0203)],
      ["cull-face", () => glue.cullFace(ctx, 0x0404)],
      ["blend-func", () => glue.blendFunc(ctx, 0x0302, 0x0303)],
      ["clear-depth", () => glue.clearDepth(ctx, 0.5)],
      ["create-framebuffer", () => glue.createFramebuffer(ctx)],
      ["bind-framebuffer", () => glue.bindFramebuffer(ctx, 0x8d40, fbo)],
      ["framebuffer-texture2-d", () => glue.framebufferTexture2D(ctx, 0x8d40, 0x8ce0, 0x0de1, tex, 0)],
      ["check-framebuffer-status", () => glue.checkFramebufferStatus(ctx, 0x8d40)],
      ["delete-framebuffer", () => glue.deleteFramebuffer(ctx, fbo)],
      ["draw-elements-instanced", () => glue.drawElementsInstanced(ctx, 0x0004, 3, 0x1403, 0, 1)],
      ["draw-arrays-instanced", () => glue.drawArraysInstanced(ctx, 0x0004, 0, 3, 1)],
      ["get-parameter", () => glue.getParameter(ctx, 0x0d33)],
    ];
    assert.equal(every.length, 31, "the table is the whole WebGL 2 half; grew or shrank, say so");
    for (const [op, call] of every) {
      assert.throws(call, new RegExp("webgl\\." + op + " needs a webgl2 context"), op + " is refused");
    }
    // Nothing reached the DOM: the guard is before every op. The fake records
    // every call it receives, so a WebGL 2 op that got past the guard is a row.
    assert.equal(calls.length, 0, "no WebGL 2 op reaches a WebGL 1 context");
  });
});