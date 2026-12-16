// Behaviour tests for the `resize-observer` and `geolocation` callbacks the
// `platform` glue hands to the component.
//
// Both callbacks carry a WIT record: `on-resize(callback-id, entries:
// list<resize-entry>)` with `resize-entry { target, content-rect }`, and
// `on-position-success(callback-id, position: geo-position)` /
// `on-position-error(callback-id, error: geo-position-error)`. The wrapper
// converts those records field by field, so the glue must hand over plain
// objects in the shape the WIT declares. Passing a `u64` entry handle, or two
// loose numbers, is a TypeError at the wasm boundary: the component never hears
// MUT: npm-glue-callbacks-pass-records (revert #185 in src/glue-platform.ts and
// these five go red: 0 pass / 5 fail, measured)
// the callback and the page gets an uncaught error on every resize.
//
// The module under test is the shipped source file, imported directly (Node
// strips the TypeScript); the host facilities it reaches for are faked below.
//
// Run with: npm run test   (or: node --experimental-strip-types --test "test/**/*.test.ts")

import assert from "node:assert/strict";
import test from "node:test";

globalThis.__elementHandles = new Map();
let nextElementHandle = 1n;
globalThis.__storeElement = (element) => {
  const handle = nextElementHandle++;
  globalThis.__elementHandles.set(handle, element);
  return handle;
};

const { platformHelpers_exports: platformHelpers } = await import("../src/glue-platform.ts");

const RESIZE_KEY = "tairitsu-browser:full/resize-observer-callbacks@0.2.0";
const GEO_KEY = "tairitsu-browser:full/geolocation-callbacks@0.2.0";

/** Record every callback the glue sends to the guest. */
function installGuest(interfaces) {
  const calls = [];
  const exports = {};
  for (const [iface, names] of Object.entries(interfaces)) {
    exports[iface] = Object.fromEntries(
      names.map((name) => [
        name,
        (...args) => {
          calls.push([iface, name, args]);
        },
      ]),
    );
  }
  globalThis.__wasmExports = exports;
  return calls;
}

/** A fake `ResizeObserver` that keeps its instances so a test can fire one. */
function installResizeObserver() {
  const instances = [];
  globalThis.ResizeObserver = class {
    static instances = instances;
    constructor(callback) {
      this.callback = callback;
      this.observed = [];
      instances.push(this);
    }
    observe(target) {
      this.observed.push(target);
    }
    unobserve() {}
    disconnect() {}
  };
  return instances;
}

test("resize observer: `onResize` receives `resize-entry` records, not entry handles", () => {
  const instances = installResizeObserver();
  const calls = installGuest({ [RESIZE_KEY]: ["onResize"] });
  try {
    const target = {};
    const observer = platformHelpers.createResizeObserver(4n);
    assert.equal(typeof observer, "bigint", "the observer is stored in the element table");
    const ro = instances.at(-1);
    ro.callback([{ target, contentRect: { x: 1, y: 2, width: 640, height: 480 } }], ro);
    assert.equal(calls.length, 1, "the resize notification must reach the component");
    const [, , [callbackId, entries]] = calls[0];
    assert.equal(callbackId, 4n);
    assert.equal(entries.length, 1);
    assert.equal(typeof entries[0], "object", "an entry is a record, not a u64 handle");
    assert.deepEqual(entries[0].contentRect, { x: 1, y: 2, width: 640, height: 480 });
    // `target` must land in the ELEMENT table: `resize-observer-entry`'s
    // `get-target` resolves through `__storeElement`.
    assert.equal(typeof entries[0].target, "bigint");
    assert.equal(globalThis.__elementHandles.get(entries[0].target), target);
  } finally {
    delete globalThis.__wasmExports;
    delete globalThis.ResizeObserver;
  }
});

test("resize observer: a throwing component does not turn into an unhandled page error", () => {
  const instances = installResizeObserver();
  const errors = [];
  const originalError = console.error;
  console.error = (...args) => errors.push(args);
  globalThis.__wasmExports = {
    [RESIZE_KEY]: {
      onResize() {
        throw new TypeError("guest bug");
      },
    },
  };
  try {
    platformHelpers.createResizeObserver(7n);
    const ro = instances.at(-1);
    assert.doesNotThrow(() => ro.callback([{ target: {}, contentRect: { x: 0, y: 0, width: 0, height: 0 } }], ro));
    assert.equal(errors.length, 1);
    assert.match(String(errors[0][0]), /resize-observer dispatch error/);
  } finally {
    console.error = originalError;
    delete globalThis.__wasmExports;
    delete globalThis.ResizeObserver;
  }
});

test("geolocation: `onPositionSuccess` receives the whole `geo-position` record", () => {
  const calls = installGuest({ [GEO_KEY]: ["onPositionSuccess", "onPositionError"] });
  const originalNavigator = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  try {
    Object.defineProperty(globalThis, "navigator", {
      configurable: true,
      value: {
        geolocation: {
          getCurrentPosition(success, _error, options) {
            assert.deepEqual(options, { enableHighAccuracy: true, timeout: 1000, maximumAge: 0 });
            success({ coords: { latitude: 12.5, longitude: -7.25, accuracy: 30, altitude: null } });
          },
        },
      },
    });
    platformHelpers.getCurrentPosition(0n, 33n, 34n, true, 1000, 0);
    assert.deepEqual(calls.map(([, name]) => name), ["onPositionSuccess"]);
    const [callbackId, position] = calls[0][2];
    assert.equal(callbackId, 33n);
    assert.equal(typeof position, "object", "the position is a record, not two loose numbers");
    assert.equal(position.latitude, 12.5);
    assert.equal(position.longitude, -7.25);
    assert.equal(position.accuracy, 30, "required field is always present");
    assert.ok("altitude" in position && position.altitude === undefined, "option<f64> stays optional");
  } finally {
    if (originalNavigator) Object.defineProperty(globalThis, "navigator", originalNavigator);
    else delete globalThis.navigator;
    delete globalThis.__wasmExports;
  }
});

test("geolocation: `onPositionError` receives the whole `geo-position-error` record", () => {
  const calls = installGuest({ [GEO_KEY]: ["onPositionSuccess", "onPositionError"] });
  const originalNavigator = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  try {
    Object.defineProperty(globalThis, "navigator", {
      configurable: true,
      value: {
        geolocation: {
          getCurrentPosition(_success, error) {
            // `GeolocationPositionError` has `code` and a possibly empty `message`.
            error({ code: 1, message: "" });
          },
        },
      },
    });
    platformHelpers.getCurrentPosition(0n, 33n, 34n, false, 1000, 0);
    assert.deepEqual(calls.map(([, name]) => name), ["onPositionError"]);
    const [callbackId, record] = calls[0][2];
    assert.equal(callbackId, 34n);
    assert.equal(typeof record, "object");
    assert.deepEqual(record, { code: 1, message: "" });
  } finally {
    if (originalNavigator) Object.defineProperty(globalThis, "navigator", originalNavigator);
    else delete globalThis.navigator;
    delete globalThis.__wasmExports;
  }
});

test("geolocation: an error without a message still produces a string field", () => {
  const calls = installGuest({ [GEO_KEY]: ["onPositionError"] });
  const originalNavigator = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  try {
    Object.defineProperty(globalThis, "navigator", {
      configurable: true,
      value: { geolocation: { getCurrentPosition(_s, error) { error({ code: 2 }); } } },
    });
    platformHelpers.getCurrentPosition(0n, 33n, 34n, false, 1000, 0);
    assert.deepEqual(calls[0][2][1], { code: 2, message: "" });
  } finally {
    if (originalNavigator) Object.defineProperty(globalThis, "navigator", originalNavigator);
    else delete globalThis.navigator;
    delete globalThis.__wasmExports;
  }
});
