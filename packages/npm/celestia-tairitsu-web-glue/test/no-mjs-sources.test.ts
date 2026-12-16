// Repo-level pin: the source tree carries no `.mjs` / `.cjs`. The workspace
// rule (2026-12-16) retires `.mjs` outright; `.js` is allowed only as a build
// output. Tracked files of either extension must match the explicit allowlist
// below, which is empty today.
//
// Two tests, because the listing has two arms and a single-arm listing looks
// identical from the repo tree (both arms are empty today):
//
//   MUT:no-mjs-sources      — `git add -N` a dummy `.mjs` and the repo-tree
//                             test reds naming the unexpected file.
//   MUT:no-mjs-sources-cjs  — drop either pathspec arm from the helper and the
//                             scratch-repo test reds on the missing arm.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const ALLOWED_MJS_CJS: readonly string[] = [];

type Exec = (file: string, args: readonly string[], options: { cwd: string; encoding: "utf8" }) => string;

/** Every tracked `.mjs` / `.cjs` under `repoRoot`, as git reports them.
 *
 * Both extensions are asked for in ONE `git ls-files` call; `exec` is a
 * parameter so a test can point the same listing at a scratch repository.
 */
export function listTrackedModuleScripts(repoRoot: string, exec: Exec = execFileSync as unknown as Exec): string[] {
  return exec("git", ["ls-files", "--", "*.mjs", "*.cjs"], { cwd: repoRoot, encoding: "utf8" })
    .split("\n")
    .filter((file) => file.length > 0);
}

/** Entries of the allowlist that `tracked` lacks: the other half of the
 * comparison, so a stale allowlist entry is reported too.
 */
function missingFromAllowlist(tracked: readonly string[]): string[] {
  return ALLOWED_MJS_CJS.filter((file) => !tracked.includes(file));
}

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..", "..", "..");

test("MUT:no-mjs-sources — tracked .mjs/.cjs sources match the explicit allowlist", () => {
  const tracked = listTrackedModuleScripts(repoRoot);
  const unexpected = tracked.filter((file) => !ALLOWED_MJS_CJS.includes(file));
  const missing = missingFromAllowlist(tracked);
  assert.deepEqual(
    { unexpected, missing },
    { unexpected: [], missing: [] },
    `tracked .mjs/.cjs sources must match the allowlist: unexpected=[${unexpected.join(", ")}] missing=[${missing.join(", ")}]`,
  );
});

test("MUT:no-mjs-sources-cjs — the listing asks for both extensions, not just .mjs", () => {
  const scratch = mkdtempSync(join(tmpdir(), "no-mjs-sources-"));
  try {
    execFileSync("git", ["init", "--quiet"], { cwd: scratch });
    writeFileSync(join(scratch, "a.mjs"), "export {};\n");
    writeFileSync(join(scratch, "b.cjs"), "module.exports = {};\n");
    // `-N` registers the paths in the index without staging their content,
    // which is all `git ls-files` needs and keeps the scratch repo free of
    // commits.
    execFileSync("git", ["add", "-N", "--", "a.mjs", "b.cjs"], { cwd: scratch });
    const listed = listTrackedModuleScripts(scratch);
    assert.deepEqual(
      listed,
      ["a.mjs", "b.cjs"],
      `the listing must carry BOTH extensions: ${JSON.stringify({ listed, expected: ["a.mjs", "b.cjs"] })}`,
    );
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
});
