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
// Deleting a guard from `glue-canvas.ts` reds this test. The TEMPLATE is not
// reachable from here at all — `scripts/tests/test_glue_null_guard_drift.py`
// regenerates into a temp dir and compares, which is what ties code_gen.py to
// the emitted guards (the mutation lane measured a template revert leaving both
// suites green, which is why that test exists).
// MUT:webgl-null-mint-sentinel

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(new URL(import.meta.url)));
const SRC = join(here, "..", "src", "glue-canvas.ts");
const source = readFileSync(SRC, "utf8");

// Every non-optional mint in the mirror. It drifted from the generated surface
// once already (AudioDataClone / VideoFrameClone / toJson were unguarded while
// their generated counterparts carried the guard) — the count is pinned by the
// drift test below (tairitsu #265 round-9 seam S2).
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
  "AudioDataClone",
  "VideoFrameClone",
  "toJson",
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
    // The guard must precede whichever table write the op uses — the mirror
    // mints into several tables (_webGlObjectHandles, _audioDatahandles,
    // _videoFramehandles, _anyHandles), so the check names the write by shape
    // rather than by one table's name.
    const write = body.search(/\.set\(handle, _callResult\)/);
    assert.ok(write > 0, `${op} must write its row`);
    assert.ok(
      body.indexOf("return 0n;") < write,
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

// The two canvas surfaces must not drift: the mirror is hand-maintained, the
// browser-glue one is generated, and a guard that lands in one but not the
// other is exactly how this bug came back the first time (three mints were
// unguarded in the mirror while the generated file carried the guard).
// MUT:webgl-null-mint-sentinel
test("the mirror and the generated canvas guard the same mint set", () => {
  const generated = readFileSync(
    join(here, "..", "..", "..", "browser-glue", "src", "glue", "canvas.ts"),
    "utf8",
  );
  const countIn = (text: string) => (text.match(/if \(_callResult === null\) return 0n;/g) ?? []).length;
  assert.equal(
    countIn(source),
    countIn(generated),
    "both canvas surfaces must guard the same number of mints — a guard that" +
      " lands in one only is the drift that made AudioDataClone/VideoFrameClone/" +
      "toJson store nulls",
  );
});

