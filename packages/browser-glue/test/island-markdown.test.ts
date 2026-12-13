/**
 * `island-markdown`: the first third-party JS island, host-side half.
 *
 * Four things are being pinned here, and each one is a place this wiring can
 * fail silently:
 *
 *   1. ARITY. jco calls a WIT import with exactly the declared parameter count,
 *      so an adapter with a second parameter would bind the guest's argument to
 *      the wrong name and leave the extra one undefined (#224's incident, one
 *      interface later). `check_wit_arity.py` measures `Function.length`; this
 *      file pins the same number from inside the process AND pins it against the
 *      declaration, so a WIT/adapter disagreement cannot be fixed by moving only
 *      one side.
 *   2. THE PLACEHOLDER CONTRACT. In this cut the island module itself is a
 *      separate package. The adapter must answer `err` when it is absent, and
 *      must add NOTHING to the island's output when it is present — the whole
 *      point of the island is one implementation, so an adapter that post-
 *      processed the HTML would be the second one.
 *   3. FAIL-CLOSED CAPABILITY (MUT:island-capability-refusal-removed). A guest
 *      that DECLARES the island gets a named refusal from the boot before
 *      instantiate when the host does not provide it; it must never be a blank
 *      card. That refusal lives in
 *      `packages/packager/src/wasm/boot.template.js::buildImports`, so this file
 *      extracts that real function and drives it.
 *   4. THE WRITERS, BOTH OF THEM (MUT:island-installer-vs-adapter-disagree,
 *      MUT:island-host-client-door-rejects-map). The adapter reads a table, so
 *      SOMETHING has to write it, and the first cut shipped a read whose only
 *      writer was a comment. The boot's `installIslands` AND the host client's
 *      real `installIslands` export are both imported/executed here, driven
 *      through the same matrix and against the real adapter — a differential
 *      test, because the two doors are literally two copies (a page template and
 *      a module cannot share a code unit) and drifted apart once already.
 *
 * Run with: npm run test
 *       or: node --experimental-strip-types --test test/island-markdown.test.ts
 */

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { register } from "node:module";
import { dirname, join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

// The runtime sources use bundler-style extensionless imports; teach the ESM
// resolver the same trick so the tests import the real modules.
register("./ts-resolve-hook.ts", import.meta.url);

const HERE = dirname(fileURLToPath(import.meta.url));
const PKG = join(HERE, "..");
const REPO = join(PKG, "..", "..");
const WIT_DIR = join(REPO, "packages", "browser-worlds", "wit", "composed");
const WIT_MIRROR_DIR = join(REPO, "packages", "web", "wit", "composed");
const BOOT = join(REPO, "packages", "packager", "src", "wasm", "boot.template.js");
const HOST_CLIENT_SRC = join(REPO, "packages", "npm", "tairitsu-host-client", "src", "index.ts");
const ISLAND = "@tairitsu-island/markdown";
const SPECIFIER = "@tairitsu-glue/island-markdown";

/**
 * The registry must be installable BEFORE the runtime modules are imported:
 * `islandMarkdown.ts` reads `globalThis.__TAIRITSU_ISLAND_MODULES__` at CALL time
 * (that is what makes an island installable after the glance and injectable by a
 * test), so an empty map here is the "host with no island" state.
 */
function installIsland(module) {
  const registry = new Map();
  if (module !== undefined) registry.set(ISLAND, module);
  globalThis.__TAIRITSU_ISLAND_MODULES__ = registry;
  return registry;
}

installIsland(undefined);

const { INTERFACES } = await import("../src/runtime/registry.ts");
const { islandMarkdown_exports } = await import("../src/runtime/islandMarkdown.ts");

/** The render export, typed as the loose callable the tests drive. */
const render = islandMarkdown_exports.render;

/**
 * The boot template's `installIslands`, extracted from the REAL source so the
 * tests drive the shipped function rather than a re-implementation. Bound to the
 * real `globalThis` because that is the realm the adapter reads.
 */
function installIslandsFromBoot() {
  if (installIslandsFromBoot.cached) return installIslandsFromBoot.cached;
  const boot = readFileSync(BOOT, "utf8");
  const start = boot.indexOf("const installIslands = (islands) => {");
  assert.ok(start > 0, "the boot template no longer installs islands");
  const end = boot.indexOf("\n        };", start);
  assert.ok(end > start, "installIslands does not end where expected");
  const body = boot.slice(start, end + "\n        };".length);
  const factory = new Function("globalThis", body + "\nreturn installIslands;");
  installIslandsFromBoot.cached = factory(globalThis);
  return installIslandsFromBoot.cached;
}

/** Function names declared by an interface in a composed WIT copy. */
function declaredFunctions(witFile, interfaceName, dir = WIT_DIR) {
  const text = readFileSync(join(dir, witFile), "utf8");
  const start = text.indexOf(`interface ${interfaceName} {`);
  assert.notEqual(start, -1, `${interfaceName} not found in ${witFile}`);
  const body = text.slice(start, text.indexOf("\n}", start));
  return [...body.matchAll(/^\s+([a-z][a-z0-9-]*): func\(/gm)].map((m) => m[1]);
}

/** The declared parameter count of one func, from the WIT text. */
function declaredArity(witFile, interfaceName, funcName) {
  const text = readFileSync(join(WIT_DIR, witFile), "utf8");
  const start = text.indexOf(`interface ${interfaceName} {`);
  assert.notEqual(start, -1, `${interfaceName} not found in ${witFile}`);
  const body = text.slice(start, text.indexOf("\n}", start));
  const match = body.match(new RegExp(`^\\s+${funcName}:\\s*func\\(([^)]*)\\)`, "m"));
  assert.ok(match, `${interfaceName}.${funcName} is not declared`);
  const params = match[1].trim();
  if (params === "") return 0;
  // Top-level commas only: a nested generic (`list<u8>`) carries none, but the
  // island stays scalar so the split is exact rather than approximately right.
  let depth = 0;
  let count = 1;
  for (const char of params) {
    if (char === "<") depth++;
    else if (char === ">") depth--;
    else if (char === "," && depth === 0) count++;
  }
  return count;
}

// ---------------------------------------------------------------------------
// 1. The interface is in the world, and both composed copies agree.
// ---------------------------------------------------------------------------

test("island-markdown: declared in the world with exactly one op", () => {
  // The four wiring points start here: without the WIT a guest cannot even
  // compile a call to it, and the other three have nothing to wire.
  // MUT:island-wit-missing
  const declared = declaredFunctions("_handwritten.wit", "island-markdown");
  // MUT:island-wit-missing
  assert.deepEqual(declared, ["render"], "the interface must declare exactly `render`");

  const world = readFileSync(join(WIT_DIR, "browser-full.wit"), "utf8");
  // MUT:island-world-import-dropped
  assert.match(
    world,
    /^\s+import island-markdown;$/m,
    "the world must import island-markdown, or a guest cannot import it",
  );
});

test("island-markdown: the embedded and single-source WIT copies agree", () => {
  // The page builds against packages/web/wit/composed (build.rs prefers it) and
  // the gates read packages/browser-worlds/wit/composed. A declaration in one
  // copy only is the shape that let `get-momentum` desync before W2.
  // MUT:island-wit-unsynced
  assert.deepEqual(
    declaredFunctions("_handwritten.wit", "island-markdown"),
    declaredFunctions("_handwritten.wit", "island-markdown", WIT_MIRROR_DIR),
    "the embedded and single-source WIT disagree: run `just wit-sync`",
  );
});

// ---------------------------------------------------------------------------
// 2. Arity: one, measured on the adapter AND parsed out of the WIT.
// ---------------------------------------------------------------------------

test("island-markdown.render: the adapter takes one parameter (Function.length)", () => {
  // MUT:island-adapter-2-ary
  assert.equal(typeof render, "function", "the adapter must export render");
  assert.equal(
    render.length,
    1,
    "jco passes the declared arguments positionally; a second parameter binds the " +
      "guest\'s argument to the wrong name and leaves the extra one undefined (#224)",
  );
});

test("island-markdown.render: the WIT declares the same one parameter", () => {
  // Pin BOTH sides of the count. `render.length === 1` alone would stay green if
  // the WIT later grew a parameter, which is the direction the guest notices.
  // MUT:island-wit-arity-drift
  // MUT:island-wit-arity-drift
  assert.equal(declaredArity("_handwritten.wit", "island-markdown", "render"), 1);
  assert.deepEqual(
    Object.keys(islandMarkdown_exports).map((name) => name.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`)),
    ["render"],
    "the adapter must export exactly the ops the WIT declares",
  );
});

// ---------------------------------------------------------------------------
// 3. The placeholder contract.
// ---------------------------------------------------------------------------

test("island-markdown.render: no island installed answers err, never an empty ok", () => {
  // An `ok("")` would mount as a blank card the guest cannot tell apart from an
  // empty document. The failure has to be reportable, so it is the err arm.
  // MUT:island-missing-becomes-ok
  installIsland(undefined);
  const result = render("**x**");
  assert.equal(result.tag, "err", "an absent island must not report success");
  assert.match(String(result.val), /not installed/);
  assert.doesNotMatch(String(result.val), /^$/, "the reason must say what is missing");
});

test("island-markdown.render: an installed island\'s HTML comes back VERBATIM", () => {
  // The adapter is a shim, not a second renderer: whatever the island returns is
  // the answer. A wrapper that post-processed it would be the duplicate
  // implementation this island exists to delete, and it would do so invisibly.
  // MUT:island-adapter-post-processes
  // MUT:island-adapter-post-processes
  const html = '<p><strong>x</strong></p>\n<img src="x" onerror="alert(1)">';
  installIsland({ render: (src) => `${src}::${html}` });
  const result = render("**x**");
  assert.equal(result.tag, "ok");
  assert.equal(result.val, "**x**::" + html, "the adapter must not add, sanitise or reorder anything");
});

test("island-markdown.render: a throwing island becomes err with its own message", () => {
  // The guest needs a diagnosable failure, not a trap: an exception escaping an
  // import is a wasm trap, which loses the reason entirely.
  // MUT:island-throw-escapes
  installIsland({
    render: () => {
      throw new Error("parse failed at line 2");
    },
  });
  const result = render("# broken");
  assert.equal(result.tag, "err");
  assert.equal(result.val, "parse failed at line 2");
});

test("island-markdown.render: a non-string return is err, never a coerced ok", () => {
  // `String(undefined)` is "undefined" and `String(42)` is "42" — both would cross
  // the WIT `result<string, string>` boundary as a SUCCESSFUL render of the
  // literal text, which is the "ok arm disguises a failure" shape this adapter
  // exists to prevent. The WIT return type is the contract; a violation is err.
  // MUT:island-nonstring-coerced
  for (const [value, type] of [
    [undefined, "undefined"],
    [42, "number"],
    [null, "object"],
    [{ html: "<p>x</p>" }, "object"],
  ]) {
    installIsland({ render: () => value });
    const result = render("**x**");
    assert.equal(result.tag, "err", `a ${type} return must not report success`);
    assert.match(String(result.val), new RegExp(`returned ${type}, not a string`));
  }
});

test("island-markdown.render: an EMPTY string is a legitimate render, not a failure", () => {
  // The contract says so explicitly: an empty document is HTML the island really
  // produced. The failure cases are all err, so an ok("") can only mean "nothing
  // to render" — and a guest that treats it as an error would be wrong.
  // MUT:island-empty-render-rejected
  installIsland({ render: () => "" });
  const result = render("");
  assert.equal(result.tag, "ok");
  assert.equal(result.val, "");
});

test("island-markdown.render: a host table that is not a Map is a named err, not a trap", () => {
  // The host owns that global, and a typo in an install path (`{}` instead of a
  // Map) would otherwise throw `modules.get is not a function` straight out of a
  // wasm import — a trap, which loses the reason the guest most needs.
  // MUT:island-nonmap-table-traps
  for (const bad of [{}, [], "not a table", 7]) {
    globalThis.__TAIRITSU_ISLAND_MODULES__ = bad;
    const result = render("**x**");
    assert.equal(result.tag, "err", `a ${typeof bad} table must not trap or succeed`);
    assert.match(String(result.val), /is not installed/);
  }
});

test("island-markdown.render: an OBJECT-LITERAL table is read, not trapped", () => {
  // A host that models its install on `globalThis.__wasiShimModules` (a plain
  // object literal in `boot.template.js`) will write an object, not a Map. Reading
  // only `Map` would turn that into `modules.get is not a function` escaping a
  // wasm import — a trap, and one the host would have a very hard time reading.
  // MUT:island-object-table-unread
  globalThis.__TAIRITSU_ISLAND_MODULES__ = {
    [ISLAND]: { render: (src) => `<p>${src}</p>` },
  };
  const result = render("x");
  assert.equal(result.tag, "ok");
  assert.equal(result.val, "<p>x</p>");
});

test("island-markdown.render: a Promise return is err — no awaited island in a sync op", () => {
  // `typeof promise !== "string"` already rejects it, and this pins WHY that
  // matters: an async island would otherwise cross the boundary as
  // `ok("[object Promise]")` — a successful render of the literal text.
  // MUT:island-promise-coerced
  installIsland({ render: () => Promise.resolve("<p>x</p>") });
  const result = render("x");
  assert.equal(result.tag, "err");
  assert.match(String(result.val), /returned object, not a string/);
});

test("island-markdown.render: an installed module without render() is err, not a trap", () => {
  // A resolution that "succeeded" is not the same as a usable island.
  // MUT:island-installed-without-render
  installIsland({});
  const result = render("x");
  assert.equal(result.tag, "err");
  assert.match(String(result.val), /exports no render/);
});

test("island-markdown.render: a callable module is INSTALLED, not reported absent", () => {
  // A module namespace is an object, but a bundled module can be a function. Both
  // mean "installed"; the usable/unusable distinction belongs to the render check,
  // and conflating them would report a present-but-wrong island as missing — which
  // sends an operator looking for an install that is already there.
  // MUT:island-callable-read-as-absent
  installIsland(function islandModule() {});
  const result = render("x");
  assert.equal(result.tag, "err");
  assert.match(String(result.val), /exports no render/, "a function module must not read as absent");
});

test("island-markdown: the registry wires it under the bare WIT name", () => {
  // Point ② of the four: the boot builds the import object from this registry,
  // so an interface missing here is refused before instantiate — a declared
  // capability the host cannot provide.
  // MUT:island-registry-entry-dropped
  assert.equal(INTERFACES[SPECIFIER], islandMarkdown_exports);
});

// ---------------------------------------------------------------------------
// 4. Fail-closed capability: the boot\'s own refusal, driven for real.
// ---------------------------------------------------------------------------

/**
 * The REAL `buildImports` out of the boot template, closed over an injected
 * realm. Extracted by source offsets the way `instance.test.ts` does it — a
 * re-implementation here would prove nothing about the shipped refusal.
 */
function buildImportsFromBoot(glue) {
  const boot = readFileSync(BOOT, "utf8");
  const start = boot.indexOf("const normalizeInterface = (name) =>");
  const start2 = boot.indexOf("const buildImports = async (capabilities) => {");
  assert.ok(start > 0 && start2 > start, "the boot template no longer carries buildImports");
  const end = boot.indexOf("\n        };", start2);
  assert.ok(end > start, "buildImports does not end where expected");
  const body = boot.slice(start, end + "\n        };".length);
  const realm = { __TAIRITSU_GLUE__: { INTERFACES: glue }, __wasiShimModules: null };
  const factory = new Function("globalThis", body + "\nreturn buildImports;");
  return factory(realm);
}

// ---------------------------------------------------------------------------
// 5. The WRITER half: a read interface with no writer never works, so the boot's
//    installer is driven against the adapter — injected returns the island's
//    output, not injected returns err.
// ---------------------------------------------------------------------------

test("the boot's installer and the adapter agree: installed renders, absent errs", () => {
  // The round trip that was missing from the first cut: the adapter read a table
  // NO piece of production code ever wrote, so every host would have answered
  // "not installed" forever. This drives the boot template's real
  // `installIslands` and then calls the real adapter.
  // MUT:island-installer-vs-adapter-disagree
  const boot = readFileSync(BOOT, "utf8");
  const start = boot.indexOf("const installIslands = (islands) => {");
  assert.ok(start > 0, "the boot template no longer installs islands");
  const end = boot.indexOf("\n        };", start);
  assert.ok(end > start, "installIslands does not end where expected");
  const body = boot.slice(start, end + "\n        };".length);
  // The real `globalThis`, because the adapter reads that same one: an injected
  // realm would prove the two agree about a table neither of them uses.
  const factory = new Function("globalThis", body + "\nreturn installIslands;");
  const installIslands = factory(globalThis);

  try {
    // Absent: the boot still boots, and the adapter says why it cannot render.
    installIslands(undefined);
    assert.equal(render("**x**").tag, "err");

    // Installed: the module the host shipped is what the guest gets back.
    installIslands({ [ISLAND]: { render: (src) => `<p>${src}</p>` } });
    const rendered = render("**x**");
    assert.equal(rendered.tag, "ok");
    assert.equal(rendered.val, "<p>**x**</p>", "the installed module's output must reach the guest");

    // A Map works too (both installers normalize to one), and a hole is dropped
    // so "not installed" keeps meaning "really absent".
    installIslands(new Map([[ISLAND, { render: () => "<i>x</i>" }]]));
    assert.equal(render("x").val, "<i>x</i>");
    installIslands({ [ISLAND]: undefined });
    assert.equal(render("x").tag, "err");
  } finally {
    installIsland(undefined);
  }
});

test("the install door's installed() reads BOTH table shapes, and is never the thing that breaks", () => {
  // `installed()` is a DIAGNOSTIC: it is what a host calls when it wants to know
  // whether its islands landed. A page script may assign a plain object before
  // boot (the boot's `if (!__TAIRITSU_ISLAND_MODULES__)` guard exists to keep that
  // assignment, and `__wasiShimModules` is an object too), so `table.keys()` on
  // that shape threw `keys is not a function` — out of the one call that must
  // never be the thing that fails. Both shapes, plus the direct-assignment path.
  // MUT:island-installed-map-only
  const boot = readFileSync(BOOT, "utf8");
  const start = boot.indexOf("globalThis.__TAIRITSU_ISLANDS__ = {");
  assert.ok(start > 0, "the install door is gone");
  const end = boot.indexOf("\n        };", start);
  const body = boot.slice(start, end + "\n        };".length);
  const prior = boot.indexOf("const installIslands = (islands) => {");
  const priorEnd = boot.indexOf("\n        };", prior);
  const installFn = boot.slice(prior, priorEnd + "\n        };".length);
  const factory = new Function("globalThis", installFn + "\n" + body + "\nreturn globalThis.__TAIRITSU_ISLANDS__;");
  const door = factory(globalThis);

  const previous = globalThis.__TAIRITSU_ISLAND_MODULES__;
  try {
    // A Map, through the door's own install.
    door.install(new Map([[ISLAND, { render: () => "<p>x</p>" }]]));
    assert.deepEqual(door.installed(), [ISLAND], "a Map's keys must be listed");
    assert.equal(render("x").tag, "ok", "the adapter must still resolve the Map-installed island");

    // A plain object, through the door's own install.
    door.install({ [ISLAND]: { render: () => "<p>x</p>" } });
    assert.deepEqual(door.installed(), [ISLAND], "an object's keys must be listed");

    // The path the boot's guard exists for: a page script assigned an object
    // BEFORE boot. installed() must read it, not throw.
    globalThis.__TAIRITSU_ISLAND_MODULES__ = { [ISLAND]: { render: () => "<p>x</p>" } };
    assert.deepEqual(door.installed(), [ISLAND], "a pre-boot object assignment must be readable");
    assert.equal(render("x").tag, "ok", "the adapter must resolve a pre-boot object assignment");

    // And nothing installed is an empty list, not a throw.
    globalThis.__TAIRITSU_ISLAND_MODULES__ = undefined;
    assert.deepEqual(door.installed(), []);
  } finally {
    globalThis.__TAIRITSU_ISLAND_MODULES__ = previous;
  }
});

test("the boot publishes an install door for a host that resolves an island later", () => {
  // A dynamic import of an optional package resolves AFTER boot, so the table
  // needs a door that is not the static declaration path.
  // MUT:island-install-door-removed
  const boot = readFileSync(BOOT, "utf8");
  assert.match(boot, /globalThis\.__TAIRITSU_ISLANDS__ = \{/);
  assert.match(boot, /install: installIslands,/);
  // …and NO LIVE declaration-file channel: the declaration reaches the boot as
  // JSON, JSON cannot carry a function, so an `islands` key there would install
  // `{}` and the adapter would answer "is installed but exports no render()"
  // forever — a permanent err naming the wrong cause. Pinned as an ABSENCE so the
  // dead channel cannot come back. Only COMMENT lines may mention it (the boot
  // explains why it is absent), so the assertion reads the live code only.
  // MUT:island-declaration-channel-revived
  const liveCodeMentions = boot
    .split("\n")
    .filter((line) => /capabilities\.islands/.test(line))
    .filter((line) => !/^\s*(\/\/|\*|\/\*)/.test(line));
  assert.deepEqual(
    liveCodeMentions,
    [],
    "there must be no declaration-file channel for islands: JSON cannot carry a module",
  );
});

test("BOTH writer doors produce the same table (differential), Map and object alike", async () => {
  // The two doors are two COPIES — a page template inlined into the dist and a
  // module in a published package cannot share a code unit — so this drives both
  // real implementations through one matrix and requires the same table from
  // each. That is the mechanical answer to "the two doors drifted": they did, in
  // the first cut (boot accepted a Map, the host client emptied the table).
  // MUT:island-host-client-door-rejects-map
  const hostClient = await import(HOST_CLIENT_SRC);

  /** One door's isolation: install, read the table, restore. */
  const through = (door, input) => {
    const before = globalThis.__TAIRITSU_ISLAND_MODULES__;
    try {
      door(input);
      const table = globalThis.__TAIRITSU_ISLAND_MODULES__;
      return [...table.entries()].map(([specifier, module]) => specifier);
    } finally {
      globalThis.__TAIRITSU_ISLAND_MODULES__ = before;
    }
  };

  const bootDoor = installIslandsFromBoot();
  const inputs = [
    ["a Map", () => new Map([[ISLAND, { render: () => "<p>x</p>" }]])],
    ["a plain object", () => ({ [ISLAND]: { render: () => "<p>x</p>" } })],
    ["a Map with a hole", () => new Map([[ISLAND, undefined]])],
    ["an object with a hole", () => ({ [ISLAND]: undefined })],
    ["absent", () => undefined],
  ];
  for (const [label, make] of inputs) {
    assert.deepEqual(
      through(hostClient.installIslands, make()),
      through(bootDoor, make()),
      `the two install doors disagree for ${label}`,
    );
  }

  // The DOCUMENTED relation between the two copies is "the same statements once
  // whitespace is normalized" — so that is measured here, not taken on trust. If
  // one door gains a guard the other lacks, the claim in three file headers goes
  // false and this assertion is what notices.
  // MUT:island-doors-statements-diverge
  const statements = (text) => {
    const body = text.slice(text.indexOf("{") + 1, text.lastIndexOf("}"));
    return body
      .replace(/\/\/[^\n]*/g, "")
      .split(";")
      .map((part) => part.replace(/\s+/g, " ").trim())
      .filter(Boolean);
  };
  const bootSource = readFileSync(BOOT, "utf8");
  const bootStart = bootSource.indexOf("const installIslands = (islands) => {");
  const bootEnd = bootSource.indexOf("\n        };", bootStart) + "\n        };".length;
  const hostSource = readFileSync(HOST_CLIENT_SRC, "utf8");
  const hostStart = hostSource.indexOf("export function installIslands(");
  const hostEnd = hostSource.indexOf("\n}", hostStart) + 2;
  const bootStatements = statements(bootSource.slice(bootStart, bootEnd));
  const hostStatements = statements(hostSource.slice(hostStart, hostEnd));
  assert.equal(bootStatements.length, 5, "the boot door should carry five statements");
  assert.deepEqual(
    hostStatements,
    bootStatements,
    "the two install doors must carry the same statements modulo whitespace",
  );

  // The falsy-drop rule is observable, so it is pinned: a hole must not sit in
  // the table as an entry, or `__TAIRITSU_ISLANDS__.installed()` would advertise a
  // specifier whose module is `undefined` — "installed" and "absent" at once.
  // MUT:island-falsy-entry-kept
  globalThis.__TAIRITSU_ISLAND_MODULES__ = undefined;
  try {
    hostClient.installIslands({ [ISLAND]: undefined });
    assert.equal(globalThis.__TAIRITSU_ISLAND_MODULES__.size, 0, "a hole must not become an entry");
    assert.deepEqual([...globalThis.__TAIRITSU_ISLAND_MODULES__.keys()], []);
  } finally {
    installIsland(undefined);
  }

  // And the shape that actually bit the first cut: a Map handed to the host
  // client must KEEP its island, not silently produce an empty table.
  globalThis.__TAIRITSU_ISLAND_MODULES__ = undefined;
  try {
    hostClient.installIslands(new Map([[ISLAND, { render: (src) => `<p>${src}</p>` }]]));
    assert.equal(globalThis.__TAIRITSU_ISLAND_MODULES__.size, 1, "a Map must not be emptied");
    const rendered = render("x");
    assert.equal(rendered.tag, "ok", "the adapter must see the island the Map carried");
    assert.equal(rendered.val, "<p>x</p>");
  } finally {
    installIsland(undefined);
  }
});

test("loadComponent without an \`islands\` option leaves the table ALONE, it does not clear it", async () => {
  // Adjacent code used to default `islands = {}` and install unconditionally, so
  // loading any component wiped islands a boot (or an earlier install) had put in
  // place, and the next render said "not installed" for a module the process is
  // still holding. A missing option means "leave it alone", not "remove it".
  // MUT:island-load-component-clears-table
  const hostClient = await import(HOST_CLIENT_SRC);
  const wrapper = { ready: () => {}, exports: {} };
  globalThis.__TAIRITSU_ISLAND_MODULES__ = new Map([[ISLAND, { render: () => "<p>kept</p>" }]]);
  try {
    await hostClient.loadComponent({ module: wrapper }).catch(() => {});
    assert.equal(
      globalThis.__TAIRITSU_ISLAND_MODULES__.size,
      1,
      "loadComponent without an islands option must not clear the table",
    );
    assert.deepEqual([...globalThis.__TAIRITSU_ISLAND_MODULES__.keys()], [ISLAND]);
  } finally {
    installIsland(undefined);
  }
});

test("a guest declaring island-markdown on a host without the adapter is REFUSED by name", () => {
  // Point ④: the capability is what a guest declares, and the boot refuses a
  // declared-but-unprovided interface BEFORE instantiate. Without this the call
  // would reach jco as a missing import — an opaque LinkError, or worse, a
  // renderer that mounts nothing and shows a blank card.
  // MUT:island-capability-refusal-removed
  const glue = {
    // The rest of the registry, so the refusal under test is the island\'s and
    // not "everything is missing".
    "@tairitsu-glue/document": { createElement: () => ({}) },
  };
  const buildImports = buildImportsFromBoot(glue);
  return (async () => {
    await assert.rejects(
      () => buildImports({ interfaces: ["document", "island-markdown"], wasiModules: [] }),
      (error) => {
        assert.match(
          String(error && error.message),
          /declares capabilities the host does not provide: island-markdown$/,
          "the refusal must NAME the island, and it must be the boot\'s own error",
        );
        return true;
      },
    );
  })();
});

test("a guest declaring island-markdown on a host WITH the adapter boots", () => {
  // The other arm, so the refusal above cannot be satisfied by refusing
  // everything: the same declaration with the adapter wired must produce the
  // import entry the wrapper expects.
  // MUT:island-capability-refusal-overbroad
  const buildImports = buildImportsFromBoot({ [SPECIFIER]: islandMarkdown_exports });
  return (async () => {
    const imports = await buildImports({ interfaces: ["island-markdown"], wasiModules: [] });
    assert.deepEqual(Object.keys(imports), ["tairitsu-browser:full/island-markdown@0.2.0"]);
    assert.equal(imports["tairitsu-browser:full/island-markdown@0.2.0"], islandMarkdown_exports);
  })();
});

test("the same guest still fails closed when it also declares something absent", () => {
  // The island must not become a hole in the general rule: a declaration that
  // names one unprovided interface is refused even when the island is available.
  // MUT:island-availability-short-circuits
  const buildImports = buildImportsFromBoot({ [SPECIFIER]: islandMarkdown_exports });
  return (async () => {
    await assert.rejects(
      () => buildImports({ interfaces: ["island-markdown", "island-terminal"], wasiModules: [] }),
      /declares capabilities the host does not provide: island-terminal/,
    );
  })();
});
