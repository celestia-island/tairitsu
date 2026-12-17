// The npm mirror's webgl mint sentinel (tairitsu #265 round-9 seam S3).
//
// `glue-canvas.ts` mints opaque handles for the WebGL object factories. Its
// generated template stored whatever the DOM answered - and a context that has
// lost its context answers null - so the table held a null row and a later
// reader handed that null to a DOM call (a TypeError far from the cause). The
// runtime's handwritten adapter maps a null mint to `WEBGL_NO_OBJECT` (0n); the
// mirror now answers the same sentinel, and its reader refuses a null row.
//
// The module's tables are module-private and nothing in this package registers
// a WebGL context (the mirror publishes canvas-rect / canvas-fill-stroke-styles,
// not the webgl interface), so the behaviour cannot be driven from outside -
// this pins the generated source, which is the only surface that exists here.
// Deleting the guard from `glue-canvas.ts` (or from the generator template that
// emits it) reds this test.
// MUT:webgl-null-mint-sentinel

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(new URL(import.meta.url)));
const SRC = join(here, "..", "src", "glue-canvas.ts");
const source = readFileSync(SRC, "utf8");

const MINT_OPS = [
  "createBuffer",
  "createFramebuffer",
  "createProgram",
  "createRenderbuffer",
  "createTexture",
  "createQuery",
  "createSampler",
  "createTransformFeedback",
  "createVertexArray",
];

test("every non-optional webgl mint answers 0n for a null DOM answer", () => {
  for (const op of MINT_OPS) {
    const start = source.indexOf(`export function ${op}(`);
    assert.ok(start > 0, `${op} must be in the module`);
    const end = source.indexOf("\n}", start);
    const body = source.slice(start, end);
    assert.match(
      body,
      /if \(_callResult === null\) return 0n;/,
      `${op} must answer 0n for a null mint instead of storing the null`,
    );
    assert.ok(
      body.indexOf("return 0n;") < body.indexOf("_webGlObjectHandles.set"),
      `${op}'s guard must sit BEFORE the table write`,
    );
  }
});

test("the webgl object reader refuses a null row instead of returning it", () => {
  assert.match(
    source,
    /if \(obj == null\) \{\s*throw new Error\(`web-gl-object handle \$\{handle\} not found`\);/,
    "lookupWebGlObject must reject a null row (=== undefined let it through)",
  );
});
