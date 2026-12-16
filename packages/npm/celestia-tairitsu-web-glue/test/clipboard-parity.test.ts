/**
 * Parity lock for the two hand-synced copies of copyToClipboard.
 *
 * Why this file exists
 * --------------------
 * `copyToClipboard` lives twice: the runtime source
 * (`packages/browser-glue/src/runtime/platformHelpers.ts`) and the published
 * npm mirror (`packages/npm/celestia-tairitsu-web-glue/src/glue-platform.ts`),
 * synced by hand ("keep in sync" comments on both). Nothing else enforces
 * that — the mutation round proved it: reverting the honest-execCommand fix
 * in the MIRROR alone leaves every suite green, and the mirror is the copy
 * npm consumers actually receive (`@celestia-island/celestia-tairitsu-web-glue`).
 *
 * This lock reads BOTH sources and asserts the honest-execCommand shape is
 * present in each and the unconditional-true defect shape is present in
 * neither. It deliberately pins the return line, not prose — prose drifts,
 * the defect does not. If the two implementations legitimately diverge
 * someday, this test is the place that decision has to be made explicit in.
 *
 * Mutation anchors: MUT:clipboard-parity (both tests below carry this
 * file's behavioral claims).
 *
 * Run with: npm run test (the package's test glob covers this directory).
 */
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const npmRoot = join(dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = join(npmRoot, "..", "..", "..");
const RUNTIME = join(repoRoot, "packages", "browser-glue", "src", "runtime", "platformHelpers.ts");
const MIRROR = join(npmRoot, "src", "glue-platform.ts");

const HONEST = "return document.execCommand(\"copy\");";
// The defect shape: the call whose result is discarded, followed by a
// hardcoded true. Any whitespace between them still matches.
const DEFECT = /execCommand\("copy"\)\s*;\s*return true;/;

function copyBody(source) {
  const marker = "copyToClipboard(";
  const start = source.indexOf(marker);
  assert.notEqual(start, -1, "copyToClipboard not found in source");
  return source.slice(start, start + 2000);
}

test("MUT: clipboard-parity — the honest return line is present in BOTH copies", () => {
  for (const [label, path] of [["runtime", RUNTIME], ["mirror", MIRROR]]) {
    const body = copyBody(readFileSync(path, "utf8"));
    assert.ok(
      body.includes(HONEST),
      `${label} (${path}) lost the honest execCommand return — the false-means-failure fix regressed`,
    );
  }
});

test("MUT: clipboard-parity — the unconditional-true defect shape is gone from BOTH copies", () => {
  for (const [label, path] of [["runtime", RUNTIME], ["mirror", MIRROR]]) {
    const body = copyBody(readFileSync(path, "utf8"));
    assert.doesNotMatch(
      body,
      DEFECT,
      `${label} (${path}) reintroduced the report-true-unconditionally defect`,
    );
  }
});
