// Repo-level pin: the source tree carries no `.mjs` / `.cjs`. The workspace
// rule (2026-12-16) retires `.mjs` outright; `.js` is allowed only as a build
// output. Tracked files of either extension must match the explicit allowlist
// below, which is empty today.
//
// MUT:no-mjs-sources — `git add -N` a dummy `.mjs` and this test reds naming
// the unexpected file.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const ALLOWED_MJS_CJS: readonly string[] = [];

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "..");

test("MUT:no-mjs-sources — tracked .mjs/.cjs sources match the explicit allowlist", () => {
  const tracked = execFileSync("git", ["ls-files", "--", "*.mjs", "*.cjs"], {
    cwd: repoRoot,
    encoding: "utf8",
  })
    .split("\n")
    .filter((file) => file.length > 0);
  const unexpected = tracked.filter((file) => !ALLOWED_MJS_CJS.includes(file));
  const missing = ALLOWED_MJS_CJS.filter((file) => !tracked.includes(file));
  assert.deepEqual(
    { unexpected, missing },
    { unexpected: [], missing: [] },
    `tracked .mjs/.cjs sources must match the allowlist: unexpected=[${unexpected.join(", ")}] missing=[${missing.join(", ")}]`,
  );
});
