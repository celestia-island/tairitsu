//! The justfile wiring half: read `just --dump --dump-format json`, never the
//! justfile text.
//!
//! The gate asks two questions of the recipe graph just gives it:
//!
//! 1. `bootstrap-order-check`, `bootstrap-order-wiring-test` and
//!    `bootstrap-order-example-test` are in the transitive dependency closure
//!    of `ci` and of `test` (the recipe CI runs);
//! 2. the first two bodies are exactly one line whose shell tokens are their
//!    `WIRING*_COMMAND`. The third body is a guarded shell line (the CI
//!    workflow strips the example out of the workspace), so it is pinned as a
//!    plain recipe whose body still runs its `WIRING_EXAMPLE_COMMAND` as a
//!    command of its own whose status is the recipe's, not token for token.
//!
//! A recipe's BODY is not the whole story: just also honours `attributes`
//! (`[script('/bin/true')]`, `[confirm(..)]`, `[working-directory(..)]`, an
//! os-gate such as `[windows]`), a `shebang` body and the file-level
//! `settings.shell`. Any of those can make just run something else while the
//! body still reads like the gate, so the gate recipe must carry NO attribute,
//! no shebang, and the justfile must run under a POSIX `sh`/`bash` with `-c`.
//!
//! The graph comes from just's own parser. Its JSON dump format was declared
//! stable in just 1.15.0 (the `--dump-format json` flag itself exists since
//! 0.10.4, but the schema was unstable before 1.15.0); this repository's
//! justfile additionally needs 1.53.0 (`set lists`, `import?`), so the gate's
//! floor is `MIN_JUST_VERSION` and older binaries are refused outright rather
//! than allowed to fail inside `--dump`. Every refusal is a problem: there is
//! no text-scan fallback.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// The recipe that must run the gate.
pub const WIRING_RECIPE: &str = "bootstrap-order-check";

/// The aggregate recipe that must reach the gate.
pub const CI_RECIPE: &str = "ci";

/// The recipe `.github/workflows/test.yml` runs. Wiring into `ci` alone would
/// mean the gate never runs on GitHub, so both closures are required.
pub const TEST_RECIPE: &str = "test";

/// The exact argv the wiring recipe must run.
pub const WIRING_COMMAND: &str = "cargo run --quiet --package tairitsu-bootstrap-order -- --check";

/// The recipe that must run the real-just integration test from `ci`.
pub const WIRING_TEST_RECIPE: &str = "bootstrap-order-wiring-test";

/// The exact argv the real-just integration test recipe must run.
pub const WIRING_TEST_COMMAND: &str =
    "cargo test --package tairitsu-bootstrap-order --test just_dump -- --ignored";

/// The recipe that must run the example's behavioural pin (#236). Its BODY is
/// not pinned token for token like the two above: it guards the test with a
/// `cargo metadata` membership check, because the CI workflow strips
/// `examples/website` out of the workspace before `just test`. What the gate
/// pins is that both aggregates reach it, that just runs it as a plain shell
/// recipe, and that its body still runs `WIRING_EXAMPLE_COMMAND` as a command
/// of its own whose status is the recipe's.
pub const WIRING_EXAMPLE_RECIPE: &str = "bootstrap-order-example-test";

/// The command the example-test recipe's body must still run as a command of
/// its own whose status is the recipe's (see [`example_body_problems`]).
pub const WIRING_EXAMPLE_COMMAND: &str =
    "cargo test --package tairitsu-website --test bootstrap_order";

/// Environment variable overriding the `just` binary.
pub const JUST_BIN_ENV: &str = "JUST_BIN";

/// The minimum just this gate runs with, and it is the higher of two floors:
///
/// * **1.15.0** — the JSON dump format was declared stable there ("Stabilize
///   JSON dump format", #1633). `--dump-format json` itself exists since
///   0.10.4, but the earlier schema was not stable, so the parser below relies
///   on the 1.15.0 shape.
/// * **1.53.0** — this repository's justfile does not PARSE on anything older.
///   It imports with `import? "./.just/celestia-devtools.just"` (optional
///   imports landed in 1.21.0) and sets `lists` (`set lists` landed in
///   1.53.0). A 1.15.0 binary fails with `error: Unknown start of token:
///   import?` before the gate can say anything useful about versions, so the
///   floor is raised to the point where `--dump` actually succeeds.
///
/// At 1.53.0 the dump always carries `attributes` (added 1.39.0) while
/// `settings.indentation` is absent until 1.56.0; the parser tolerates the
/// absent field and `--print-wiring` falls back to four spaces.
pub const MIN_JUST_VERSION: (u64, u64, u64) = (1, 53, 0);

/// How a body line fragment is represented in the dump: literal text, or an
/// interpolation (`{{...}}`). The gate only accepts a literal command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BodyFragment {
    Literal(String),
    Interpolation,
}

/// One recipe from `just --dump --dump-format json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    pub name: String,
    pub body: Vec<Vec<BodyFragment>>,
    pub dependencies: Vec<String>,
    pub parameters: usize,
    pub quiet: bool,
    /// The attribute list as just serialized it (a bare string for a bare
    /// attribute, an object for one with arguments). Empty means none.
    pub attributes: Vec<Value>,
    /// A body whose first line starts with `#!` is run by that interpreter, not
    /// by the shell, so the body text says nothing about what executes.
    pub shebang: bool,
}

/// The recipe graph keyed by recipe name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeGraph {
    pub recipes: BTreeMap<String, Recipe>,
    /// `settings.shell` from the dump: `None` when the justfile sets no shell
    /// (just's own default), `Some((command, arguments))` otherwise.
    pub shell: Option<(String, Vec<String>)>,
    /// `settings.indentation`: the recipe-body indent just was told to use, or
    /// `None` when the justfile leaves it free (just then accepts any single
    /// consistent indent, including a tab).
    pub indentation: Option<String>,
    /// `settings.default_script`. `Recipe::is_script` is
    /// `shebang || settings.default_script`, so this one flag turns every
    /// recipe - the gate included - into a script executed by
    /// `script-interpreter` instead of the shell, with the body text unchanged.
    pub default_script: bool,
    /// `settings.script_interpreter` when a dump carries it. just 1.59 marks
    /// the field `#[serde(skip)]`, so it is absent there; the gate still refuses
    /// it when present (and refuses `default_script` outright).
    pub script_interpreter: Option<Value>,
}

/// Parse and validate one recipe from the dump.
fn parse_recipe(key: &str, value: &Value) -> Result<Recipe, String> {
    let object = value
        .as_object()
        .ok_or_else(|| format!("just dump: recipe `{key}` is not a JSON object"))?;
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("just dump: recipe `{key}` has no string `name` field"))?;
    if name != key {
        return Err(format!(
            "just dump: recipe key `{key}` disagrees with its `name` `{name}`"
        ));
    }
    let body_value = object
        .get("body")
        .ok_or_else(|| format!("just dump: recipe `{key}` has no `body` field"))?;
    let body_array = body_value
        .as_array()
        .ok_or_else(|| format!("just dump: recipe `{key}` field `body` is not an array"))?;
    let mut body = Vec::with_capacity(body_array.len());
    for (line_index, line_value) in body_array.iter().enumerate() {
        let line_array = line_value.as_array().ok_or_else(|| {
            format!(
                "just dump: recipe `{key}` body line {} is not an array",
                line_index + 1
            )
        })?;
        let mut line = Vec::with_capacity(line_array.len());
        for fragment in line_array {
            match fragment {
                Value::String(text) => line.push(BodyFragment::Literal(text.clone())),
                Value::Array(_) => line.push(BodyFragment::Interpolation),
                _ => {
                    return Err(format!(
                        "just dump: recipe `{key}` body line {} has a fragment that is neither a string nor an interpolation",
                        line_index + 1
                    ))
                }
            }
        }
        body.push(line);
    }
    let dependencies_value = object
        .get("dependencies")
        .ok_or_else(|| format!("just dump: recipe `{key}` has no `dependencies` field"))?;
    let dependencies_array = dependencies_value
        .as_array()
        .ok_or_else(|| format!("just dump: recipe `{key}` field `dependencies` is not an array"))?;
    let mut dependencies = Vec::with_capacity(dependencies_array.len());
    for (dependency_index, dependency_value) in dependencies_array.iter().enumerate() {
        let dependency_object = dependency_value.as_object().ok_or_else(|| {
            format!(
                "just dump: recipe `{key}` dependency {} is not an object",
                dependency_index + 1
            )
        })?;
        let target = dependency_object
            .get("recipe")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                format!(
                    "just dump: recipe `{key}` dependency {} has no string `recipe` field",
                    dependency_index + 1
                )
            })?;
        dependencies.push(target.to_string());
    }
    let parameters_value = object
        .get("parameters")
        .ok_or_else(|| format!("just dump: recipe `{key}` has no `parameters` field"))?;
    let parameters_array = parameters_value
        .as_array()
        .ok_or_else(|| format!("just dump: recipe `{key}` field `parameters` is not an array"))?;
    let quiet = object
        .get("quiet")
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("just dump: recipe `{key}` has no boolean `quiet` field"))?;
    let attributes_value = object
        .get("attributes")
        .ok_or_else(|| format!("just dump: recipe `{key}` has no `attributes` field"))?;
    let attributes = attributes_value
        .as_array()
        .ok_or_else(|| format!("just dump: recipe `{key}` field `attributes` is not an array"))?;
    let shebang = object
        .get("shebang")
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("just dump: recipe `{key}` has no boolean `shebang` field"))?;
    Ok(Recipe {
        name: name.to_string(),
        body,
        dependencies,
        parameters: parameters_array.len(),
        quiet,
        attributes: attributes.clone(),
        shebang,
    })
}

fn parse_shell(settings: Option<Value>) -> Result<Option<(String, Vec<String>)>, String> {
    let Some(object) = parse_settings(settings)? else {
        return Ok(None);
    };
    let Some(shell) = object.get("shell") else {
        return Ok(None);
    };
    if shell.is_null() {
        return Ok(None);
    }
    let shell = shell
        .as_object()
        .ok_or_else(|| "just dump: `settings.shell` is not a JSON object".to_string())?;
    let command = shell
        .get("command")
        .and_then(Value::as_str)
        .ok_or_else(|| "just dump: `settings.shell` has no string `command`".to_string())?;
    let arguments = shell
        .get("arguments")
        .and_then(Value::as_array)
        .ok_or_else(|| "just dump: `settings.shell` has no `arguments` array".to_string())?
        .iter()
        .map(|argument| {
            argument.as_str().map(str::to_string).ok_or_else(|| {
                "just dump: `settings.shell.arguments` holds a non-string entry".to_string()
            })
        })
        .collect::<Result<Vec<String>, String>>()?;
    Ok(Some((command.to_string(), arguments)))
}

fn parse_settings(
    settings: Option<Value>,
) -> Result<Option<serde_json::Map<String, Value>>, String> {
    let Some(settings) = settings else {
        return Ok(None);
    };
    if settings.is_null() {
        return Ok(None);
    }
    settings
        .as_object()
        .cloned()
        .map(Some)
        .ok_or_else(|| "just dump: `settings` is not a JSON object".to_string())
}

fn parse_indentation(settings: Option<Value>) -> Result<Option<String>, String> {
    let Some(object) = parse_settings(settings)? else {
        return Ok(None);
    };
    match object.get("indentation") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err("just dump: `settings.indentation` is not a string".to_string()),
    }
}

fn parse_default_script(settings: Option<Value>) -> Result<bool, String> {
    let Some(object) = parse_settings(settings)? else {
        return Ok(false);
    };
    match object.get("default_script") {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(_) => Err("just dump: `settings.default_script` is not a boolean".to_string()),
    }
}

fn parse_script_interpreter(settings: Option<Value>) -> Result<Option<Value>, String> {
    let Some(object) = parse_settings(settings)? else {
        return Ok(None);
    };
    // just serializes the field as `script_interpreter`; accept the kebab
    // spelling too in case a future dump uses the justfile setting name.
    let value = object
        .get("script_interpreter")
        .or_else(|| object.get("script-interpreter"));
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(value) => Ok(Some(value.clone())),
    }
}

/// Parse the complete `just --dump --dump-format json` output.
///
/// Missing or mistyped fields are refusals, never defaults: the gate must not
/// silently read an absent `dependencies` array as an empty one. Extra fields
/// are tolerated because the dump carries metadata this gate does not use.
pub(crate) fn parse_dump(text: &str) -> Result<RecipeGraph, String> {
    let root: Value = serde_json::from_str(text)
        .map_err(|error| format!("just dump: not valid JSON: {error}"))?;
    let object = root
        .as_object()
        .ok_or_else(|| "just dump: top-level JSON value is not an object".to_string())?;
    let recipes_value = object
        .get("recipes")
        .ok_or_else(|| "just dump: missing the `recipes` field".to_string())?;
    let recipes_object = recipes_value
        .as_object()
        .ok_or_else(|| "just dump: `recipes` is not an object keyed by recipe name".to_string())?;
    let mut recipes = BTreeMap::new();
    for (key, value) in recipes_object {
        recipes.insert(key.clone(), parse_recipe(key, value)?);
    }
    // `settings` is required: without it the shell the body runs under is
    // unknown, and assuming a default is exactly the fail-open this gate is
    // meant to close.
    let settings = Some(
        object
            .get("settings")
            .ok_or_else(|| "just dump: has no `settings` field".to_string())?
            .clone(),
    );
    let shell = parse_shell(settings.clone())?;
    let indentation = parse_indentation(settings.clone())?;
    let default_script = parse_default_script(settings.clone())?;
    let script_interpreter = parse_script_interpreter(settings)?;
    Ok(RecipeGraph {
        recipes,
        shell,
        indentation,
        default_script,
        script_interpreter,
    })
}

/// Parse `just --version`'s first line: `just <major>.<minor>.<patch>`.
pub(crate) fn parse_just_version(output: &str) -> Result<(u64, u64, u64), String> {
    let line = output.lines().next().unwrap_or("").trim();
    let rest = line.strip_prefix("just ").ok_or_else(|| {
        format!("just --version: expected `just <major>.<minor>.<patch>`, got `{line}`")
    })?;
    let token = rest.split_whitespace().next().unwrap_or("");
    let mut parts = token.split('.');
    let parse = |part: Option<&str>, label: &str| -> Result<u64, String> {
        let part = part
            .ok_or_else(|| format!("just --version: `{line}` is not `<major>.<minor>.<patch>`"))?;
        if part.is_empty() || !part.chars().all(|character| character.is_ascii_digit()) {
            return Err(format!(
                "just --version: `{line}` has a non-numeric {label}"
            ));
        }
        part.parse::<u64>()
            .map_err(|error| format!("just --version: `{line}` has an invalid {label}: {error}"))
    };
    let major = parse(parts.next(), "major")?;
    let minor = parse(parts.next(), "minor")?;
    let patch = parse(parts.next(), "patch")?;
    if parts.next().is_some() {
        return Err(format!(
            "just --version: `{line}` has more than three version components"
        ));
    }
    Ok((major, minor, patch))
}

/// The refusal for a just binary older than the stable JSON dump format, if any.
pub(crate) fn version_problem(version: (u64, u64, u64)) -> Option<String> {
    if version >= MIN_JUST_VERSION {
        return None;
    }
    Some(format!(
        "just {}.{}.{} is older than the minimum {}.{}.{} - the dump format needs 1.15.0 (stabilized there), optional `import?` needs 1.21.0 and this justfile uses `set lists` (1.53.0), so older just fails to parse the justfile before any version advice could be printed. Install just >= {}.{}.{}",
        version.0, version.1, version.2, MIN_JUST_VERSION.0, MIN_JUST_VERSION.1, MIN_JUST_VERSION.2
        , MIN_JUST_VERSION.0, MIN_JUST_VERSION.1, MIN_JUST_VERSION.2
    ))
}

#[cfg(windows)]
const EXECUTABLE_NAMES: &[&str] = &["just.exe", "just"];
#[cfg(not(windows))]
const EXECUTABLE_NAMES: &[&str] = &["just"];

fn is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// Resolve the just binary from an explicit `JUST_BIN` value and a `PATH` value.
///
/// `JUST_BIN` wins. A `JUST_BIN` that is set but not executable is an error and
/// never falls back to `PATH`. With no `JUST_BIN`, the first executable `just`
/// on `PATH` is used; none is a refusal with an install hint, never a
/// text-scan fallback.
pub(crate) fn resolve_just_in(
    just_bin: Option<OsString>,
    path: Option<OsString>,
) -> Result<PathBuf, String> {
    if let Some(value) = just_bin.filter(|value| !value.is_empty()) {
        let candidate = PathBuf::from(value);
        if !is_executable(&candidate) {
            return Err(format!(
                "just: {}={} is not an executable file - point it at a just >= {}.{}.{} binary, or unset it to use `just` from PATH",
                JUST_BIN_ENV,
                candidate.display(),
                MIN_JUST_VERSION.0,
                MIN_JUST_VERSION.1,
                MIN_JUST_VERSION.2
            ));
        }
        return Ok(candidate);
    }
    if let Some(path) = path {
        for directory in std::env::split_paths(&path) {
            for name in EXECUTABLE_NAMES {
                let candidate = directory.join(name);
                if is_executable(&candidate) {
                    return Ok(candidate);
                }
            }
        }
    }
    Err(format!(
        "just: no `just` binary found ({} is unset and no `just` is on PATH) - install just >= {}.{}.{} (CI installs it with extractions/setup-just@v4; locally `cargo install just --locked` or download https://github.com/casey/just/releases) or set {}=/path/to/just",
        JUST_BIN_ENV,
        MIN_JUST_VERSION.0,
        MIN_JUST_VERSION.1,
        MIN_JUST_VERSION.2,
        JUST_BIN_ENV
    ))
}

/// Resolve the just binary from this process's environment.
pub fn resolve_just() -> Result<PathBuf, String> {
    resolve_just_in(std::env::var_os(JUST_BIN_ENV), std::env::var_os("PATH"))
}

fn run_just(just: &Path, root: Option<&Path>, arguments: &[&str]) -> Result<String, String> {
    let mut command = Command::new(just);
    if let Some(root) = root {
        command.arg("--justfile").arg(root.join("justfile"));
        command.arg("--working-directory").arg(root);
    }
    let output = command
        .args(arguments)
        .output()
        .map_err(|error| format!("just: cannot run {}: {error}", just.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "just: `just {}` failed with {} - stderr follows verbatim:\n{}",
            arguments.join(" "),
            output.status,
            stderr
        ));
    }
    String::from_utf8(output.stdout).map_err(|error| {
        format!(
            "just: `just {}` printed non-UTF-8 output: {error}",
            arguments.join(" ")
        )
    })
}

/// Run one already-resolved just binary against `root` and return its graph.
pub(crate) fn load_recipe_graph_from(just: &Path, root: &Path) -> Result<RecipeGraph, String> {
    let version_output = run_just(just, None, &["--version"])?;
    let version = parse_just_version(&version_output)?;
    if let Some(problem) = version_problem(version) {
        return Err(problem);
    }
    let dump = run_just(just, Some(root), &["--dump", "--dump-format", "json"])?;
    parse_dump(&dump)
}

/// Resolve just (`JUST_BIN` first, then `PATH`) and load the recipe graph.
pub fn load_recipe_graph(root: &Path) -> Result<RecipeGraph, String> {
    let just = resolve_just()?;
    load_recipe_graph_from(&just, root)
}

fn literal_line(line: &[BodyFragment]) -> Option<String> {
    let mut text = String::new();
    for fragment in line {
        match fragment {
            BodyFragment::Literal(part) => text.push_str(part),
            BodyFragment::Interpolation => return None,
        }
    }
    Some(text)
}

/// The shell tokens of a literal body line. A leading `@` is just's quiet marker,
/// not part of the command, so it is stripped before splitting.
fn line_tokens(line: &[BodyFragment]) -> Option<Vec<String>> {
    let text = literal_line(line)?;
    let text = text.trim_start();
    let text = text.strip_prefix('@').unwrap_or(text);
    Some(
        text.split_whitespace()
            .map(str::to_string)
            .collect::<Vec<_>>(),
    )
}

fn body_problems(recipe: &Recipe, expected_command: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for (index, line) in recipe.body.iter().enumerate() {
        if literal_line(line).is_none() {
            problems.push(format!(
                "justfile: the `{}` recipe body line {} contains a just interpolation - the command must be a literal line whose tokens can be read from the dump",
                recipe.name,
                index + 1
            ));
        }
    }
    if !problems.is_empty() {
        return problems;
    }
    let lines: Vec<Vec<String>> = recipe
        .body
        .iter()
        .map(|line| line_tokens(line).unwrap_or_default())
        .collect();
    let expected: Vec<String> = expected_command
        .split_whitespace()
        .map(str::to_string)
        .collect();
    if lines.len() == 1 && lines[0] == expected {
        return Vec::new();
    }
    problems.push(format!(
        "justfile: the `{}` recipe body must be exactly one line whose tokens are `{expected_command}`, found {:?} - a comment, an echo, another flag (`--check-x`), a shell operator (`|| true`, `| cat`), or an extra line all change the command just runs",
        recipe.name,
        recipe
            .body
            .iter()
            .map(|line| literal_line(line).unwrap_or_else(|| "<interpolation>".to_string()))
            .collect::<Vec<_>>()
    ));
    problems
}

/// The shape every wiring recipe must have, whatever its body: present, no
/// parameters (an aggregate names it bare), no dependencies (just runs them
/// first), no attribute (`[script(..)]` replaces the body, `[confirm(..)]`
/// refuses a non-interactive run, an os gate hides the recipe), no shebang.
fn recipe_shape_problems(
    graph: &RecipeGraph,
    recipe_name: &str,
    missing_role: &str,
    parameter_role: &str,
) -> Vec<String> {
    let mut problems = Vec::new();
    match graph.recipes.get(recipe_name) {
        None => problems.push(format!(
            "justfile: no `{recipe_name}` recipe in the dump - {missing_role}"
        )),
        Some(recipe) => {
            if recipe.parameters != 0 {
                problems.push(format!(
                    "justfile: the `{recipe_name}` recipe takes {} parameter(s) - {parameter_role}",
                    recipe.parameters
                ));
            }
            // A gate recipe carries no dependencies: just runs them before the
            // body, so `bootstrap-order-check: side-effect` runs an injected
            // recipe and only THEN prints the green line. The wiring closures
            // already pull the gate in by name; a gate recipe needs nothing
            // else.
            if !recipe.dependencies.is_empty() {
                problems.push(format!(
                    "justfile: the `{recipe_name}` recipe has {} dependency(ies) {:?} - a gate recipe must have no dependencies: just runs them before the body, so they can inject side effects or change what the body sees",
                    recipe.dependencies.len(),
                    recipe.dependencies
                ));
            }
            // A gate recipe carries no attribute. The allowlist is empty on
            // purpose: `[script(/bin/true)]` replaces the body outright,
            // `[confirm(..)]` refuses to run non-interactively,
            // `[working-directory(..)]` runs it elsewhere, and an os gate such
            // as `[windows]` decides at parse time whether the recipe exists -
            // each of those keeps the body text intact while just runs
            // something else (or nothing).
            if !recipe.attributes.is_empty() {
                problems.push(format!(
                    "justfile: the `{recipe_name}` recipe carries {} attribute(s) {} - a gate recipe carries no attribute: `[script(..)]` replaces the body, `[confirm(..)]` refuses to run, `[working-directory(..)]` runs elsewhere, and an os gate hides the recipe",
                    recipe.attributes.len(),
                    recipe
                        .attributes
                        .iter()
                        .map(|attribute| attribute.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            if recipe.shebang {
                problems.push(format!(
                    "justfile: the `{recipe_name}` recipe body starts with `#!` - just runs a shebang body through that interpreter, so the body tokens are not the command that executes"
                ));
            }
        }
    }
    problems
}

/// [`recipe_shape_problems`] plus the body rule: exactly one literal line
/// whose shell tokens are `expected_command`.
fn recipe_problems(
    graph: &RecipeGraph,
    recipe_name: &str,
    expected_command: &str,
    missing_role: &str,
    parameter_role: &str,
) -> Vec<String> {
    let mut problems = recipe_shape_problems(graph, recipe_name, missing_role, parameter_role);
    if let Some(recipe) = graph.recipes.get(recipe_name) {
        problems.extend(body_problems(recipe, expected_command));
    }
    problems
}

/// One shell token of a recipe body: a word (quotes, escapes and `$` kept in
/// the text, so a quoted command never equals the unquoted one) or an operator
/// that ends a statement and restores the command position. A `#` at a word
/// boundary comments out the rest of its line and produces no token at all.
#[derive(Clone, Debug, PartialEq, Eq)]
enum BodyToken {
    Word(String),
    Operator(String),
}

/// Split a recipe body script into shell words and operators the way the shell
/// sees them: quotes protect whitespace and operators, a backslash escapes the
/// next character, and `#` at a word boundary comments out the rest of its
/// line. Quote characters stay in the word text rather than being removed, so
/// `"cargo"` is not the word `cargo`.
fn body_tokens(script: &str) -> Vec<BodyToken> {
    let chars: Vec<char> = script.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\n' {
            tokens.push(BodyToken::Operator("\n".to_string()));
            index += 1;
            continue;
        }
        if ch.is_whitespace() {
            index += 1;
            continue;
        }
        if ch == '#' {
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
            continue;
        }
        let operator = match &chars[index..(index + 2).min(chars.len())] {
            ['&', '&'] => Some("&&"),
            ['|', '|'] => Some("||"),
            _ => match ch {
                ';' => Some(";"),
                '|' => Some("|"),
                '&' => Some("&"),
                '(' => Some("("),
                ')' => Some(")"),
                _ => None,
            },
        };
        if let Some(operator) = operator {
            tokens.push(BodyToken::Operator(operator.to_string()));
            index += operator.len();
            continue;
        }
        let start = index;
        let mut in_single = false;
        let mut in_double = false;
        while index < chars.len() {
            let current = chars[index];
            if in_single {
                in_single = current != '\'';
                index += 1;
                continue;
            }
            if in_double {
                if current == '\\' && index + 1 < chars.len() {
                    index += 2;
                    continue;
                }
                in_double = current != '"';
                index += 1;
                continue;
            }
            if current == '\'' {
                in_single = true;
                index += 1;
                continue;
            }
            if current == '"' {
                in_double = true;
                index += 1;
                continue;
            }
            if current == '\\' && index + 1 < chars.len() {
                index += 2;
                continue;
            }
            if current.is_whitespace() || matches!(current, ';' | '|' | '&' | '(' | ')') {
                break;
            }
            index += 1;
        }
        tokens.push(BodyToken::Word(chars[start..index].iter().collect()));
    }
    tokens
}

/// Words that leave the next word at a command position when they stand at one
/// themselves: the shell's leading keywords and the group openers. `fi`,
/// `done`, `esac` and `}` close a compound and are not here - a `then` that is
/// just an argument (`echo then <cmd>`) is not at a command position and is
/// not a keyword either.
const LEADING_KEYWORDS: &[&str] = &[
    "then", "else", "do", "if", "elif", "while", "until", "for", "{",
];

/// The example-test recipe's body rule. The recipe is a guarded shell line (a
/// `cargo metadata` membership check around the test), so it is not pinned
/// token for token like the two exact-command recipes; what is pinned is that
/// the command survives in the body as a command of its own: a proper shell
/// word scan (quotes respected, `#` comments dropped, operators kept) finds
/// the tokens of `expected_command` starting at a command position the shell
/// runs unconditionally - the start of the script, after `;` / a newline / `(`,
/// or after a leading keyword at such a position (`&&`, `||`, `|` and `&`
/// make the next command contingent, so a command behind one is refused) - and
/// their status is the recipe's: after them comes nothing, or separators and
/// then `else` / `fi` / `}` / `done` / `esac`. A body that echoes the command,
/// comments it out behind a `# then`, makes `then` an argument, or chains it
/// with `|| true` / `| cat` / `; true` / `true || <cmd>` is refused. This is a
/// text pin on just's own dump, not an execution proof: a guard such as
/// `if false; then <cmd>; fi` would still pass it.
fn example_body_problems(recipe: &Recipe, expected_command: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for (index, line) in recipe.body.iter().enumerate() {
        if literal_line(line).is_none() {
            problems.push(format!(
                "justfile: the `{}` recipe body line {} contains a just interpolation - the command must be a literal line whose tokens can be read from the dump",
                recipe.name,
                index + 1
            ));
        }
    }
    if !problems.is_empty() {
        return problems;
    }
    // Join the body the way just hands it to the shell: a trailing `\` continues
    // the same logical line, every other line ends one; the leading `@` is
    // just's quiet marker, not part of the script.
    let mut script = String::new();
    for line in &recipe.body {
        let text = literal_line(line).unwrap_or_default();
        match text.strip_suffix('\\') {
            Some(stripped) => script.push_str(stripped),
            None => {
                script.push_str(&text);
                script.push('\n');
            }
        }
    }
    let script = script.trim_start();
    let script = script.strip_prefix('@').unwrap_or(script);
    let tokens = body_tokens(script);
    let wanted: Vec<&str> = expected_command.split_whitespace().collect();
    let word_at = |index: usize| match tokens.get(index) {
        Some(BodyToken::Word(word)) => Some(word.as_str()),
        _ => None,
    };
    let mut command_position = true;
    let mut eligible = true;
    for index in 0..tokens.len() {
        match &tokens[index] {
            BodyToken::Operator(operator) => {
                command_position = true;
                eligible = !matches!(operator.as_str(), "&&" | "||" | "|" | "&");
            }
            BodyToken::Word(word) => {
                if !command_position {
                    continue;
                }
                if LEADING_KEYWORDS.contains(&word.as_str()) {
                    continue;
                }
                command_position = false;
                if !eligible {
                    continue;
                }
                let end = index + wanted.len();
                if end > tokens.len() {
                    continue;
                }
                let matches = wanted
                    .iter()
                    .enumerate()
                    .all(|(offset, wanted)| word_at(index + offset) == Some(wanted));
                if !matches {
                    continue;
                }
                let mut after = end;
                while matches!(
                    tokens.get(after),
                    Some(BodyToken::Operator(operator)) if operator == ";" || operator == "\n"
                ) {
                    after += 1;
                }
                let status_is_the_recipes = match tokens.get(after) {
                    None => true,
                    Some(BodyToken::Word(word)) => {
                        matches!(word.as_str(), "else" | "fi" | "}" | "done" | "esac")
                    }
                    Some(BodyToken::Operator(_)) => false,
                };
                if status_is_the_recipes {
                    return Vec::new();
                }
            }
        }
    }
    vec![format!(
        "justfile: the `{}` recipe body must still run `{expected_command}` as a command of its own whose status is the recipe's (at a command position the shell runs unconditionally - the start, after `;` / a newline / `(`, or after a leading keyword - not behind `&&` / `||` / `|` / `&`, and followed by nothing or, after separators, by `else` / `fi` / `}}` / `done` / `esac`); the guarded recipe runs the pin inside its membership check, so a body that replaces, comments out, echoes or chains the command is refused, found {:?}",
        recipe.name, script
    )]
}

/// The shell a justfile recipe body runs under.
///
/// `None` means the justfile sets no `shell`, which is just's own default
/// (`sh -cu`); that is accepted. When `shell` IS set it must still be a POSIX
/// shell invoked with `-c`, so `set shell := ["true", "-c"]` and
/// `["bash", "-cu"]` are refusals: both keep the body text but change what runs.
pub(crate) fn shell_problem(shell: Option<&(String, Vec<String>)>) -> Option<String> {
    let (command, arguments) = shell?;
    let name = Path::new(command)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(command.as_str());
    if !matches!(name, "sh" | "bash") {
        return Some(format!(
            "justfile: `settings.shell` is `{command}` - the gate command must run under a POSIX `sh` or `bash`, because any other interpreter executes the body text as its own language"
        ));
    }
    if arguments.len() != 1 || arguments[0] != "-c" {
        return Some(format!(
            "justfile: `settings.shell` arguments are {arguments:?} - the gate command must run as `{command} -c <line>`; extra or different shell flags change how the body is interpreted"
        ));
    }
    None
}

fn reachable_from(graph: &RecipeGraph, start: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut visited = BTreeSet::new();
    let mut missing = BTreeSet::new();
    let mut pending = vec![start.to_string()];
    while let Some(name) = pending.pop() {
        if !visited.insert(name.clone()) {
            continue;
        }
        match graph.recipes.get(&name) {
            Some(recipe) => pending.extend(recipe.dependencies.iter().cloned()),
            None => {
                missing.insert(name);
            }
        }
    }
    (visited, missing)
}

/// The wiring problems of a recipe graph, independent of how it was loaded.
pub(crate) fn wiring_problems_from_graph(graph: &RecipeGraph) -> Vec<String> {
    let mut problems = Vec::new();
    if let Some(problem) = shell_problem(graph.shell.as_ref()) {
        problems.push(problem);
    }
    if graph.default_script {
        problems.push(
            "justfile: `settings.default_script` is true - a gate recipe must run as a shell command, not a script file: with default-script just executes every recipe body (the gate included) through `script-interpreter`, so the body text is no longer the command that runs".to_string(),
        );
    }
    if let Some(interpreter) = &graph.script_interpreter {
        problems.push(format!(
            "justfile: `settings.script_interpreter` is set ({interpreter}) - a gate recipe must run as a shell command, not a script file: just would hand every script recipe to that interpreter instead of the shell"
        ));
    }
    if let Some(ci) = graph.recipes.get(CI_RECIPE) {
        if ci.parameters != 0 {
            problems.push(format!(
                "justfile: the `{CI_RECIPE}` recipe takes {} parameter(s) - the aggregate recipe must take none",
                ci.parameters
            ));
        }
        let (reachable, missing) = reachable_from(graph, CI_RECIPE);
        if !reachable.contains(WIRING_RECIPE) {
            problems.push(format!(
                "justfile: `{WIRING_RECIPE}` is not reachable from `{CI_RECIPE}` through the dependency closure - the gate would never run on a normal verification pass; put `{WIRING_RECIPE}` in the `{CI_RECIPE}` dependencies (directly or through another recipe)"
            ));
        }
        if !reachable.contains(WIRING_TEST_RECIPE) {
            problems.push(format!(
                "justfile: `{WIRING_TEST_RECIPE}` is not reachable from `{CI_RECIPE}` through the dependency closure - the real-just integration test would not run in `just ci`; put `{WIRING_TEST_RECIPE}` in the `{CI_RECIPE}` dependencies (directly or through another recipe)"
            ));
        }
        if !reachable.contains(WIRING_EXAMPLE_RECIPE) {
            problems.push(format!(
                "justfile: `{WIRING_EXAMPLE_RECIPE}` is not reachable from `{CI_RECIPE}` through the dependency closure - the example's behavioural pin would not run in `just ci`; put `{WIRING_EXAMPLE_RECIPE}` in the `{CI_RECIPE}` dependencies (directly or through another recipe)"
            ));
        }
        for name in missing {
            if (name == WIRING_RECIPE
                || name == WIRING_TEST_RECIPE
                || name == WIRING_EXAMPLE_RECIPE)
                && !graph.recipes.contains_key(&name)
            {
                continue;
            }
            problems.push(format!(
                "justfile: `{name}` is a dependency in the recipe graph but is not a recipe in the dump"
            ));
        }
    } else {
        problems.push(format!(
            "justfile: no `{CI_RECIPE}` recipe - the gate cannot be wired into a normal verification pass"
        ));
    }
    // `ci` is the local aggregate; `.github/workflows/test.yml` runs `just test`.
    // Wiring only into `ci` leaves the gate unrun on GitHub.
    if graph.recipes.contains_key(TEST_RECIPE) {
        let (reachable, _) = reachable_from(graph, TEST_RECIPE);
        for recipe in [WIRING_RECIPE, WIRING_TEST_RECIPE, WIRING_EXAMPLE_RECIPE] {
            if !reachable.contains(recipe) {
                problems.push(format!(
                    "justfile: `{recipe}` is not reachable from `{TEST_RECIPE}` through the dependency closure - the workflow at .github/workflows/test.yml runs `just {TEST_RECIPE}`, so it would never be reached on GitHub; put it in the `{TEST_RECIPE}` dependencies (directly or through another recipe)"
                ));
            }
        }
    } else {
        problems.push(format!(
            "justfile: no `{TEST_RECIPE}` recipe - .github/workflows/test.yml runs `just {TEST_RECIPE}`, so the gate has no CI entry point"
        ));
    }
    problems.extend(recipe_problems(
        graph,
        WIRING_RECIPE,
        WIRING_COMMAND,
        "the gate cannot be run by hand or by ci",
        "it must be a plain recipe so `ci` and `just bootstrap-order-check` run it with no arguments",
    ));
    problems.extend(recipe_problems(
        graph,
        WIRING_TEST_RECIPE,
        WIRING_TEST_COMMAND,
        "the real-just integration test cannot be run by ci",
        "it must be a plain recipe so `ci` runs it with no arguments",
    ));
    problems.extend(recipe_shape_problems(
        graph,
        WIRING_EXAMPLE_RECIPE,
        "the example's behavioural pin cannot be run by hand, by test or by ci",
        "it must be a plain recipe so `test` and `ci` run it with no arguments",
    ));
    if let Some(recipe) = graph.recipes.get(WIRING_EXAMPLE_RECIPE) {
        problems.extend(example_body_problems(recipe, WIRING_EXAMPLE_COMMAND));
    }
    problems
}

/// Run just and return the wiring problems, or the single refusal that prevented
/// reading the dump. A missing just, a non-zero exit, invalid JSON, a missing
/// field and an old just are all refusals - never an empty list.
pub fn wiring_problems_at(root: &Path) -> Vec<String> {
    match load_recipe_graph(root) {
        Ok(graph) => wiring_problems_from_graph(&graph),
        Err(error) => vec![error],
    }
}

/// Render the wiring recipe exactly as the graph has it. The integration test
/// reconciles this output byte-for-byte with the repo justfile.
///
/// `indent` is the justfile's own body indent when `settings.indentation` pins
/// one; otherwise `None` and four spaces are used. The integration test reads
/// the justfile's real indent and passes it, so a tab-indented (or otherwise
/// re-indented) block reconciles instead of reddening on the printer.
pub(crate) fn print_wiring_with_indent(
    graph: &RecipeGraph,
    indent: Option<&str>,
) -> Result<String, String> {
    let recipe = graph.recipes.get(WIRING_RECIPE).ok_or_else(|| {
        format!(
            "justfile: no `{WIRING_RECIPE}` recipe in the dump to print - `bootstrap-order --check` reports the wiring refusal"
        )
    })?;
    if recipe.parameters != 0 {
        return Err(format!(
            "justfile: the `{WIRING_RECIPE}` recipe takes {} parameter(s); --print-wiring only renders a plain recipe",
            recipe.parameters
        ));
    }
    let mut output = String::new();
    if recipe.quiet {
        output.push('@');
    }
    output.push_str(&recipe.name);
    output.push(':');
    if !recipe.dependencies.is_empty() {
        output.push(' ');
        output.push_str(&recipe.dependencies.join(" "));
    }
    output.push('\n');
    let indent = indent
        .map(str::to_string)
        .or_else(|| graph.indentation.clone())
        .unwrap_or_else(|| "    ".to_string());
    for (index, line) in recipe.body.iter().enumerate() {
        let text = literal_line(line).ok_or_else(|| {
            format!(
                "justfile: the `{WIRING_RECIPE}` recipe body line {} contains a just interpolation - --print-wiring can only render literal text",
                index + 1
            )
        })?;
        output.push_str(&indent);
        output.push_str(&text);
        output.push('\n');
    }
    Ok(output)
}

/// Render the wiring recipe with the justfile's configured indent (or four
/// spaces when the justfile leaves indentation free).
pub fn print_wiring_from_graph(graph: &RecipeGraph) -> Result<String, String> {
    print_wiring_with_indent(graph, None)
}

/// Print the wiring recipe from just's own dump.
///
/// The indent is `settings.indentation` when the justfile pins one, else four
/// spaces. The gate never reads the justfile's text: the recipe NAME, its
/// dependencies and every body token come from just's dump, and the printer
/// only decides how deep to indent the block it writes out. The integration
/// test reconciles the result with the real justfile token-wise, so a
/// tab-indented justfile is not a false red.
pub fn print_wiring(root: &Path) -> Result<String, String> {
    let graph = load_recipe_graph(root)?;
    let indent = graph.indentation.clone();
    print_wiring_with_indent(&graph, indent.as_deref())
}
