//! Where Cargo writes the build products of a project.
//!
//! Both the component build (`crate::wasm`) and the `wit` cache commands need
//! the directory `cargo` wrote to. Reading `<workspace>/target` alone is wrong
//! in two supported ways:
//!
//! * `$CARGO_TARGET_DIR` relocates it (PR #274 read that variable only), and
//! * `[build] target-dir` in `.cargo/config.toml` relocates it too, relative
//!   values included — resolving that by hand would re-implement cargo's config
//!   discovery.
//!
//! Resolution order — cargo's own precedence:
//!
//! 1. a non-empty `$CARGO_TARGET_DIR`;
//! 2. otherwise the `target_directory` field of
//!    `cargo metadata --no-deps --format-version 1`, which is cargo's own answer
//!    for the project (the config route and relative paths already resolved);
//! 3. otherwise `<project_root>/target`, with one explanatory line.
//!
//! The component build (`crate::wasm::find_workspace_root`) asks this same
//! `cargo metadata` question once and reads both the workspace root and the
//! `target_directory` out of that one answer; the probe below serves the
//! per-project side caches (`wit`, icons).
//!
//! The metadata probe inherits the working directory and environment instead of
//! forcing its own: cargo discovers config files from the working directory
//! upwards, and the adjacent `cargo build` runs the same way — forcing a
//! different working directory here would answer a different config question
//! than the build the artifact is read back from. Only tests pass an explicit
//! working directory, to point the probe at a throwaway project.
//!
//! This module only decides where build products are *read* from. `output-dir`
//! (where the dist is written) is a different setting and is not touched.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Ceiling for every `cargo metadata` probe this crate makes: the component
/// build's workspace/target lookup, the `wit` cache root and the icon cache
/// root.
///
/// Cargo answers in a few hundred milliseconds and none of these runs per
/// frame or per asset, so the ceiling is generous; it exists only so a
/// wedged cargo cannot hang the build. A build with icon configuration
/// makes two probes (icons first, then the workspace) and each one is bounded;
/// an explicit `HIKARI_ICONS_CACHE` or a non-empty `CARGO_TARGET_DIR` can
/// bring that down to one.
const METADATA_TIMEOUT: Duration = Duration::from_secs(10);

/// The pre-config default: `<project_root>/target`.
fn default_target_dir(project_root: &Path) -> PathBuf {
    project_root.join("target")
}

/// Resolution table, split from the probe so every arm is host-testable: a
/// non-empty `$CARGO_TARGET_DIR` wins (cargo gives the environment precedence
/// over config), then the directory the metadata probe reported, then the
/// default.
///
/// Shared with the component build's single metadata call
/// (`crate::wasm::find_workspace_root`), which carries both the workspace root
/// and `target_directory` out of that answer.
///
/// MUT:target-dir-ignores-env — taking the probe's answer over the environment
/// reds `the_env_override_wins_without_a_probe`.
/// MUT:target-dir-ignores-metadata — dropping the reported directory reds
/// `the_metadata_answer_wins_over_the_default`.
/// MUT:target-dir-empty-env-wins — returning the empty environment value reds
/// `an_empty_env_override_is_treated_as_unset`.
pub(crate) fn pick_target_dir(
    project_root: &Path,
    env_override: Option<&Path>,
    from_metadata: Option<PathBuf>,
) -> PathBuf {
    if let Some(dir) = env_override.filter(|dir| !dir.as_os_str().is_empty()) {
        return dir.to_path_buf();
    }
    match from_metadata.filter(|dir| !dir.as_os_str().is_empty()) {
        Some(dir) => dir,
        None => default_target_dir(project_root),
    }
}

/// [`resolve_target_dir`] with the probe injected and the environment passed as
/// a value, so the composition (env precedence, probe wiring, fallback line)
/// can be tested without spawning cargo.
///
/// MUT:target-dir-probe-never-runs — ignoring the probe's answer reds
/// `the_metadata_answer_wins_over_the_default`.
fn resolve_target_dir_with_probe(
    project_root: &Path,
    env_override: Option<PathBuf>,
    probe: impl FnOnce(&Path) -> Option<PathBuf>,
) -> PathBuf {
    let env_override = env_override.as_deref();
    let from_metadata = if env_override.is_none_or(|dir| dir.as_os_str().is_empty()) {
        let manifest_path = project_root.join("Cargo.toml");
        let answer = probe(&manifest_path);
        if answer.is_none() {
            crate::log_warn!(
                "cargo metadata is unavailable for {}; falling back to {}",
                manifest_path.display(),
                default_target_dir(project_root).display()
            );
        }
        answer
    } else {
        // `$CARGO_TARGET_DIR` already answered; the probe must not run.
        None
    };
    pick_target_dir(project_root, env_override, from_metadata)
}

/// [`resolve_target_dir`] with the directory the metadata probe runs in made
/// explicit. `resolve_target_dir` passes `None` so the probe inherits the
/// process cwd — the same cwd `cargo build` runs in, which is where cargo
/// discovers `.cargo/config.toml` from (config files are read from the cwd
/// upwards, not from the manifest's directory). Tests pass `Some` to pin the
/// config route without moving the whole test process.
///
/// Test-only since the component build reads the target directory out of its
/// single metadata call (`crate::wasm::find_workspace_root`).
#[cfg(test)]
pub(crate) fn resolve_target_dir_in(project_root: &Path, working_dir: Option<&Path>) -> PathBuf {
    let env_override = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from);
    resolve_target_dir_with_probe(project_root, env_override, |manifest_path| {
        cargo_metadata_target_directory(manifest_path, working_dir, METADATA_TIMEOUT)
    })
}

/// The Cargo target directory of the project rooted at `project_root` (the
/// directory holding `Cargo.toml`), probing from the process working directory
/// — the same cwd the adjacent `cargo build` runs in, so a `[build] target-dir`
/// in a config above that cwd applies to both.
///
/// Test-only for the same reason as [`resolve_target_dir_in`]: the build path
/// now carries the answer out of `crate::wasm::find_workspace_root`'s single
/// call, and the production side caches use [`resolve_project_target_dir`].
#[cfg(test)]
pub(crate) fn resolve_target_dir(project_root: &Path) -> PathBuf {
    let env_override = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from);
    resolve_target_dir_with_probe(project_root, env_override, |manifest_path| {
        cargo_metadata_target_directory(manifest_path, None, METADATA_TIMEOUT)
    })
}

/// The Cargo target directory for a per-project side cache (the `wit` cache):
/// the same table as [`resolve_target_dir`], but the probe runs INSIDE
/// `project_root` so the cache stays a property of the project rather than of
/// whoever invoked the CLI. Without this, running `tairitsu wit` from another
/// Cargo project whose `.cargo/config.toml` sets `[build] target-dir` would put
/// this project's WIT cache in the caller's target directory.
///
/// MUT:wit-probe-not-anchored — probing with `None` here reds
/// `a_wit_cache_does_not_follow_the_callers_config`.
pub(crate) fn resolve_project_target_dir(project_root: &Path) -> PathBuf {
    let env_override = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from);
    resolve_target_dir_with_probe(project_root, env_override, |manifest_path| {
        cargo_metadata_target_directory(manifest_path, Some(project_root), METADATA_TIMEOUT)
    })
}

/// Parse `target_directory` out of `cargo metadata --format-version 1` output.
///
/// Pure, so the wire shape can be pinned without running cargo. Anything cargo
/// could not answer with a non-empty path counts as "no answer": the caller
/// then falls back deterministically.
fn parse_metadata_target_directory(stdout: &[u8]) -> Option<PathBuf> {
    let metadata: serde_json::Value = serde_json::from_slice(stdout).ok()?;
    target_directory_from_metadata(&metadata)
}

/// `target_directory` of an already-parsed `cargo metadata` document.
///
/// Shared with the component build's single metadata call
/// (`crate::wasm::find_workspace_root`), which reads this field out of the same
/// answer that reports the workspace root. Anything cargo could not answer with
/// a non-empty path counts as "no answer": the caller then falls back
/// deterministically.
pub(crate) fn target_directory_from_metadata(metadata: &serde_json::Value) -> Option<PathBuf> {
    let dir = metadata.get("target_directory")?.as_str()?;
    // A whitespace-only answer is as good as none (an empty one already is):
    // a real path never is. Anything non-blank is taken verbatim — trimming a
    // path with a trailing space would point somewhere else.
    if dir.trim().is_empty() {
        return None;
    }
    Some(PathBuf::from(dir))
}

/// The full `cargo metadata --no-deps --locked --format-version 1` document,
/// bounded by [`METADATA_TIMEOUT`].
///
/// The build path needs the whole document (workspace root and target
/// directory come from one call), and it must not be able to hang either:
/// this reuses the same bounded runner the target-directory probes use.
///
/// The ceiling is passed through from [`METADATA_TIMEOUT`]; the testable body
/// is [`cargo_metadata_document_with`].
pub(crate) fn cargo_metadata_document(
    manifest_path: &Path,
    working_dir: Option<&Path>,
) -> Option<serde_json::Value> {
    cargo_metadata_document_with(
        Path::new("cargo"),
        manifest_path,
        working_dir,
        METADATA_TIMEOUT,
    )
}

/// [`cargo_metadata_document`] with the executable and ceiling made explicit,
/// so a test can prove the ceiling fires without waiting for it.
///
/// MUT:document-probe-unbounded — calling `Command::output()` in this body
/// instead of the bounded runner reds
/// `a_metadata_document_past_its_timeout_is_refused` (it waits the fake
/// cargo out and the elapsed assertion fails).
fn cargo_metadata_document_with(
    program: &Path,
    manifest_path: &Path,
    working_dir: Option<&Path>,
    timeout: Duration,
) -> Option<serde_json::Value> {
    let mut command = Command::new(program);
    command
        .args([
            "metadata",
            "--no-deps",
            "--locked",
            "--format-version",
            "1",
            "--manifest-path",
        ])
        .arg(manifest_path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    if let Some(dir) = working_dir {
        command.current_dir(dir);
    }
    let stdout = run_bounded_metadata(command, timeout)?;
    serde_json::from_slice(&stdout).ok()
}

/// Ask `cargo metadata --no-deps --format-version 1` for `manifest_path`'s
/// `target_directory`, allowing `timeout` for the answer.
///
/// Returns `None` on every way the answer can be missing — `cargo` not on
/// `PATH`, a non-zero exit (unreadable manifest, offline resolution, ...), no
/// answer within `timeout`, or a response without a non-empty
/// `target_directory`. `working_dir` is the directory cargo runs in (it
/// discovers config files from there upwards); production passes `None` to
/// inherit the process working directory, exactly like the adjacent
/// `cargo build`, and tests pass a throwaway project so they do not have to
/// change the test process's own cwd.
fn cargo_metadata_target_directory(
    manifest_path: &Path,
    working_dir: Option<&Path>,
    timeout: Duration,
) -> Option<PathBuf> {
    cargo_metadata_target_directory_with(Path::new("cargo"), manifest_path, working_dir, timeout)
}

/// [`cargo_metadata_target_directory`] with the executable made explicit.
///
/// Production passes `cargo` (resolved through `PATH`). The timeout test puts a
/// sleeping fake `cargo` first on `PATH` and then calls this with the real
/// cargo's absolute path under that same `PATH`, so "the ceiling fired" and
/// "cargo is missing" are distinguishable.
fn cargo_metadata_target_directory_with(
    program: &Path,
    manifest_path: &Path,
    working_dir: Option<&Path>,
    timeout: Duration,
) -> Option<PathBuf> {
    let mut command = Command::new(program);
    command
        .args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--manifest-path",
        ])
        .arg(manifest_path)
        // The environment override is resolved before this probe, and cargo
        // refuses an empty `$CARGO_TARGET_DIR` outright — keeping it out of the
        // child lets an empty value behave like an unset one, so the config
        // route stays reachable. MUT:target-dir-empty-env-poison-probe —
        // dropping this line reds
        // `an_empty_environment_override_still_reads_the_configured_route`.
        .env_remove("CARGO_TARGET_DIR")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    if let Some(dir) = working_dir {
        command.current_dir(dir);
    }
    let stdout = run_bounded_metadata(command, timeout)?;
    parse_metadata_target_directory(&stdout)
}

/// Run a prepared `cargo metadata` command, draining stdout while waiting, and
/// give up after `timeout`.
///
/// Returns the captured stdout, or `None` when cargo could not be started, did
/// not answer in time, or exited non-zero. Every metadata probe in this crate
/// goes through here, so the [`METADATA_TIMEOUT`] ceiling covers the build
/// path as well as the cache probes.
///
/// MUT:metadata-runner-unbounded — waiting without the deadline reds
/// `a_metadata_probe_past_its_timeout_reports_none` and
/// `a_metadata_document_past_its_timeout_is_refused`.
fn run_bounded_metadata(mut command: Command, timeout: Duration) -> Option<Vec<u8>> {
    let mut child = command.spawn().ok()?;
    let stdout = child.stdout.take()?;
    // Drain concurrently: the metadata document can exceed the pipe buffer, and
    // a blocked child would then be read as a timeout.
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut stdout = stdout;
        let _ = std::io::Read::read_to_end(&mut stdout, &mut buf);
        buf
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break None,
        }
    };

    let Some(status) = status else {
        let _ = child.kill();
        let _ = child.wait();
        // Do not join the reader: a descendant of a wedged `cargo` can keep the
        // stdout pipe open, which would turn the ceiling into that descendant's
        // lifetime (a bounded, small leak rather than an unbounded wait).
        drop(reader);
        return None;
    };
    let _ = child.wait();
    let stdout = reader.join().ok()?;
    if !status.success() {
        return None;
    }
    Some(stdout)
}

/// Test-only environment switches shared by every test that spawns cargo or
/// mutates a process-global variable (`CARGO_TARGET_DIR`, `PATH`,
/// `HIKARI_ICONS_CACHE`): the harness runs test modules in parallel threads.
#[cfg(test)]
pub(crate) static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Test-only: set (or unset) each `(key, value)` for the duration of `f` under
/// [`ENV_LOCK`]. Keeping the lock around the whole call also serializes every
/// cargo-spawning test against the fake-`cargo` `PATH` test.
#[cfg(test)]
pub(crate) fn with_env_vars<R>(vars: &[(&'static str, Option<&str>)], f: impl FnOnce() -> R) -> R {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let _restores: Vec<EnvRestore> = vars
        .iter()
        .map(|(key, value)| match value {
            Some(value) => EnvRestore::set(key, value),
            None => EnvRestore::unset(key),
        })
        .collect();
    f()
}

/// Test-only: set (or unset) `CARGO_TARGET_DIR` for the duration of `f` under
/// [`ENV_LOCK`], and also hide the config-shaped `CARGO_BUILD_TARGET_DIR` so a
/// stray host variable cannot override a throwaway project's config file.
#[cfg(test)]
pub(crate) fn with_cargo_target_dir_env<R>(value: Option<&str>, f: impl FnOnce() -> R) -> R {
    with_env_vars(
        &[
            ("CARGO_TARGET_DIR", value),
            ("CARGO_BUILD_TARGET_DIR", None),
        ],
        f,
    )
}

/// Test-only: a throwaway project whose `.cargo/config.toml` sets
/// `[build] target-dir` (`<project>/cfg-target`). It has no dependencies, so
/// `cargo metadata --offline` needs neither network nor registry. Shared by
/// the target-dir, icon-cache and wasm metadata tests.
///
/// `cargo metadata --locked --no-deps` accepts it without a pre-existing
/// `Cargo.lock`.
#[cfg(test)]
pub(crate) fn configured_test_project(temp: &tempfile::TempDir) -> (PathBuf, PathBuf) {
    let project = temp.path().join("project");
    std::fs::create_dir_all(project.join("src")).expect("src dir");
    std::fs::create_dir_all(project.join(".cargo")).expect(".cargo dir");
    std::fs::write(
        project.join("Cargo.toml"),
        concat!(
            "[package]\n",
            "name = \"target-dir-probe\"\n",
            "version = \"0.1.0\"\n",
            "edition = \"2021\"\n\n",
            "[lib]\n",
            "path = \"src/lib.rs\"\n",
        ),
    )
    .expect("Cargo.toml");
    std::fs::write(project.join("src/lib.rs"), "pub fn probe() {}\n").expect("lib.rs");
    let configured = project.join("cfg-target");
    // Forward slashes keep the TOML string valid on Windows too.
    let configured_toml = configured.to_string_lossy().replace('\\', "/");
    std::fs::write(
        project.join(".cargo/config.toml"),
        format!("[build]\ntarget-dir = \"{configured_toml}\"\n"),
    )
    .expect("config.toml");
    (project, configured)
}

#[cfg(test)]
struct EnvRestore {
    key: &'static str,
    saved: Option<std::ffi::OsString>,
}

#[cfg(test)]
impl EnvRestore {
    fn set(key: &'static str, value: &str) -> Self {
        let saved = std::env::var_os(key);
        std::env::set_var(key, value);
        Self { key, saved }
    }

    fn unset(key: &'static str) -> Self {
        let saved = std::env::var_os(key);
        std::env::remove_var(key);
        Self { key, saved }
    }
}

#[cfg(test)]
impl Drop for EnvRestore {
    fn drop(&mut self) {
        match self.saved.take() {
            Some(value) => std::env::set_var(self.key, value),
            None => std::env::remove_var(self.key),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &str = "/tdm/project";

    #[test]
    fn the_env_override_wins_without_a_probe() {
        // MUT:target-dir-ignores-env — this arm is what keeps
        // `$CARGO_TARGET_DIR` authoritative; dropping it reds here.
        assert_eq!(
            resolve_target_dir_with_probe(
                Path::new(PROJECT),
                Some(PathBuf::from("/tdm/env-target")),
                |_| panic!("the probe must not run when CARGO_TARGET_DIR is set"),
            ),
            PathBuf::from("/tdm/env-target")
        );
        assert_eq!(
            pick_target_dir(
                Path::new(PROJECT),
                Some(Path::new("/tdm/env-target")),
                Some(PathBuf::from("/tdm/metadata-target")),
            ),
            PathBuf::from("/tdm/env-target")
        );
    }

    #[test]
    fn an_empty_env_override_is_treated_as_unset() {
        // MUT:target-dir-empty-env-wins — returning the empty value
        // unconditionally reds here: an empty path would put the dist/cache in
        // the process cwd instead of the project's target directory.
        assert_eq!(
            resolve_target_dir_with_probe(Path::new(PROJECT), Some(PathBuf::from("")), |_| Some(
                PathBuf::from("/tdm/metadata-target")
            ),),
            PathBuf::from("/tdm/metadata-target")
        );
        assert_eq!(
            resolve_target_dir_with_probe(Path::new(PROJECT), Some(PathBuf::from("")), |_| None),
            Path::new(PROJECT).join("target")
        );
    }

    #[test]
    fn the_metadata_answer_wins_over_the_default() {
        // MUT:target-dir-ignores-metadata — the probe is the only source for
        // the `[build] target-dir` config route, so ignoring it reds here.
        // MUT:target-dir-probe-never-runs — wiring the probe in but ignoring
        // its answer reds the same assertion.
        assert_eq!(
            resolve_target_dir_with_probe(Path::new(PROJECT), None, |manifest_path| {
                assert_eq!(
                    manifest_path,
                    Path::new(PROJECT).join("Cargo.toml"),
                    "the probe must be asked about the project's manifest"
                );
                Some(PathBuf::from("/tdm/metadata-target"))
            }),
            PathBuf::from("/tdm/metadata-target")
        );
        assert_eq!(
            pick_target_dir(
                Path::new(PROJECT),
                None,
                Some(PathBuf::from("/tdm/metadata-target")),
            ),
            PathBuf::from("/tdm/metadata-target")
        );
        assert_eq!(
            pick_target_dir(Path::new(PROJECT), None, Some(PathBuf::from(""))),
            Path::new(PROJECT).join("target"),
            "an empty metadata answer is no answer"
        );
    }

    #[test]
    fn a_missing_metadata_answer_falls_back_to_the_default() {
        assert_eq!(
            resolve_target_dir_with_probe(Path::new(PROJECT), None, |_| None),
            Path::new(PROJECT).join("target")
        );
        assert_eq!(
            pick_target_dir(Path::new(PROJECT), None, None),
            Path::new(PROJECT).join("target")
        );
    }

    #[test]
    fn target_directory_is_read_from_cargos_metadata_json() {
        assert_eq!(
            parse_metadata_target_directory(
                br#"{"target_directory":"/tdm/cfg-target","workspace_root":"/tdm/project"}"#
            ),
            Some(PathBuf::from("/tdm/cfg-target"))
        );
    }

    #[test]
    fn unusable_metadata_shapes_report_no_target_directory() {
        let fixtures: &[&[u8]] = &[
            br#"{}"#,
            br#"{"target_directory":""}"#,
            br#"{"target_directory":42}"#,
            br#"not json"#,
            b"",
        ];
        for fixture in fixtures {
            assert_eq!(
                parse_metadata_target_directory(fixture),
                None,
                "fixture: {}",
                String::from_utf8_lossy(fixture)
            );
        }
    }

    /// The real `cargo metadata` path: the probe must report the
    /// `[build] target-dir` of the project it runs in.
    #[test]
    fn cargo_metadata_reports_a_configured_build_target_dir() {
        let temp = tempfile::tempdir().expect("temp dir");
        let (project, configured) = configured_test_project(&temp);

        let resolved = with_cargo_target_dir_env(None, || {
            cargo_metadata_target_directory(
                &project.join("Cargo.toml"),
                Some(&project),
                METADATA_TIMEOUT,
            )
        });

        assert_eq!(
            resolved,
            Some(configured),
            "cargo metadata must report the configured [build] target-dir"
        );
    }

    /// An empty `$CARGO_TARGET_DIR` is unset for the resolution table, so it
    /// must not poison the probe: cargo refuses an empty value, which would turn
    /// the config route into a silent fallback.
    #[test]
    fn an_empty_environment_override_still_reads_the_configured_route() {
        let temp = tempfile::tempdir().expect("temp dir");
        let (project, configured) = configured_test_project(&temp);

        let resolved = with_cargo_target_dir_env(Some(""), || {
            cargo_metadata_target_directory(
                &project.join("Cargo.toml"),
                Some(&project),
                METADATA_TIMEOUT,
            )
        });

        assert_eq!(resolved, Some(configured));
    }

    /// A relative `[build] target-dir` resolves against the directory that
    /// holds the config, which is what cargo does.
    ///
    /// MUT:relative-config-dir-unresolved — joining the relative value onto the
    /// process cwd (or leaving it relative) reds this test.
    #[test]
    fn a_relative_configured_target_dir_resolves_against_the_config() {
        let temp = tempfile::tempdir().expect("temp dir");
        let (project, _) = configured_test_project(&temp);
        std::fs::write(
            project.join(".cargo/config.toml"),
            "[build]\ntarget-dir = \"rel-target\"\n",
        )
        .expect("config.toml");

        let resolved = with_cargo_target_dir_env(None, || {
            cargo_metadata_target_directory(
                &project.join("Cargo.toml"),
                Some(&project),
                METADATA_TIMEOUT,
            )
        });

        assert_eq!(resolved, Some(project.join("rel-target")));
    }

    /// The production resolver inherits the process cwd for the probe: cargo
    /// discovers `.cargo/config.toml` from the cwd upwards, so a project whose
    /// config sits in its own directory is only seen when the build (and the
    /// probe) run from in there. This test runs with the cwd at the crate root
    /// (no config above it), so a probe pinned to the project directory would
    /// answer `cfg-target` here while the adjacent `cargo build` writes
    /// `target` — the silent split this pins.
    ///
    /// MUT:probe-not-inheriting-cwd — passing `Some(project_root)` as the probe
    /// directory reds this test.
    #[test]
    fn the_wasm_lookup_probes_from_the_callers_working_directory() {
        let temp = tempfile::tempdir().expect("temp dir");
        let (project, configured) = configured_test_project(&temp);

        // This goes through the production wrapper, which must probe with the
        // process working directory (what the adjacent `cargo build` runs in):
        // the throwaway project's config sits below its root, so it is not
        // above this crate and must not move the lookup.
        let (resolved, anchored) = with_cargo_target_dir_env(None, || {
            (
                resolve_target_dir(&project),
                // And the mutation-proof direction: a probe anchored inside
                // the project does answer `cfg-target`, which is exactly what
                // the production resolver must NOT do from a foreign cwd.
                resolve_target_dir_in(&project, Some(&project)),
            )
        });

        assert_eq!(
            resolved,
            project.join("target"),
            "a config that is not above the cwd must not move the lookup"
        );
        assert_ne!(resolved, configured);
        assert_eq!(anchored, configured);
    }

    /// A `target_directory` that is only whitespace is not an answer; a path
    /// with a trailing space is (cargo reports it verbatim, and trimming it
    /// would point at a different directory).
    ///
    /// MUT:metadata-answer-trimmed — `.trim()` on the answer reds the second
    /// case; accepting whitespace-only reds the first.
    #[test]
    fn a_metadata_answer_is_taken_verbatim_unless_it_is_blank() {
        let blank = br#"{"target_directory":"   "}"#;
        assert_eq!(parse_metadata_target_directory(&blank.clone()), None);
        let spaced = br#"{"target_directory":"/tmp/with space/target "}"#;
        assert_eq!(
            parse_metadata_target_directory(&spaced.clone()),
            Some(std::path::PathBuf::from("/tmp/with space/target "))
        );
    }

    /// The `wit` cache is a property of the project: probing from inside it
    /// means another project's config cannot move it.
    ///
    /// MUT:wit-probe-not-anchored — probing with the process cwd (`None`) here
    /// reds this test whenever the test process runs inside a project with a
    /// `[build] target-dir` config; the anchored resolver never does.
    #[test]
    fn a_wit_cache_does_not_follow_the_callers_config() {
        let temp = tempfile::tempdir().expect("temp dir");
        let (project, configured) = configured_test_project(&temp);

        let resolved = with_cargo_target_dir_env(None, || resolve_project_target_dir(&project));

        assert_eq!(
            resolved, configured,
            "the wit cache root is the project's configured target dir"
        );
    }

    /// The build path's document probe is bounded too: the same fake-cargo
    /// `PATH` trick with a tiny ceiling must answer `None` instead of waiting
    /// for the sleeper. Before this, the document probe called
    /// `Command::output()` directly and a wedged cargo could hang a build while
    /// the ceiling's own doc claimed it could not.
    ///
    /// MUT:document-probe-unbounded — dropping the bounded runner here reds
    /// this test (it waits the fake cargo out, then parses nothing).
    #[cfg(unix)]
    #[test]
    fn a_metadata_document_past_its_timeout_is_refused() {
        let temp = tempfile::tempdir().expect("temp dir");
        let fake = temp.path().join("cargo");
        let started_marker = temp.path().join("ran");
        std::fs::write(
            &fake,
            format!("#!/bin/sh\ntouch {}\nsleep 5\n", started_marker.display()),
        )
        .expect("fake cargo");
        let mut permissions = std::fs::metadata(&fake).expect("meta").permissions();
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(0o755);
        std::fs::set_permissions(&fake, permissions).expect("chmod");
        let started = Instant::now();
        let answered = cargo_metadata_document_with(
            &fake,
            &temp.path().join("Cargo.toml"),
            Some(temp.path()),
            Duration::from_millis(200),
        );
        assert!(
            started_marker.exists(),
            "the fake cargo must actually run: a spawn failure would also answer None",
        );
        assert!(answered.is_none(), "the sleeper must not be waited for");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the ceiling must fire long before the fake cargo finishes: {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn cargo_metadata_without_a_manifest_reports_no_target_directory() {
        let temp = tempfile::tempdir().expect("temp dir");
        let missing = temp.path().join("missing").join("Cargo.toml");
        assert_eq!(
            with_cargo_target_dir_env(None, || {
                cargo_metadata_target_directory(&missing, None, METADATA_TIMEOUT)
            }),
            None,
            "an unreadable manifest must fall back deterministically"
        );
    }

    #[test]
    fn resolve_target_dir_reads_the_environment_first() {
        with_cargo_target_dir_env(Some("/tdm/env-target"), || {
            assert_eq!(
                resolve_target_dir(Path::new(PROJECT)),
                PathBuf::from("/tdm/env-target")
            );
        });
    }

    #[test]
    fn resolve_target_dir_never_returns_an_empty_path_for_an_empty_override() {
        let temp = tempfile::tempdir().expect("temp dir");
        // No Cargo.toml under the root: the probe has nothing to answer with, so
        // this also pins the fallback the empty environment value must reach.
        let resolved = with_cargo_target_dir_env(Some(""), || resolve_target_dir(temp.path()));
        assert_eq!(resolved, temp.path().join("target"));
    }

    /// A real executable on the current `PATH`; captured before a test prepends
    /// a fake directory, so the real cargo stays reachable by absolute path.
    #[cfg(unix)]
    fn find_executable_on_path(name: &str) -> Option<PathBuf> {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|dir| dir.join(name))
            .find(|candidate| {
                std::fs::metadata(candidate)
                    .map(|metadata| {
                        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
                    })
                    .unwrap_or(false)
            })
    }

    /// Restores `PATH` on drop, so a panic cannot leave the fake `cargo` in
    /// place for the remaining tests.
    #[cfg(unix)]
    struct PathRestore {
        saved: Option<std::ffi::OsString>,
    }

    #[cfg(unix)]
    impl PathRestore {
        fn prepend(dir: &Path) -> Self {
            let saved = std::env::var_os("PATH");
            let mut entries = vec![dir.to_path_buf()];
            if let Some(current) = &saved {
                entries.extend(std::env::split_paths(current));
            }
            std::env::set_var(
                "PATH",
                std::env::join_paths(entries).expect("PATH entries stay joinable"),
            );
            Self { saved }
        }
    }

    #[cfg(unix)]
    impl Drop for PathRestore {
        fn drop(&mut self) {
            match self.saved.take() {
                Some(value) => std::env::set_var("PATH", value),
                None => std::env::remove_var("PATH"),
            }
        }
    }

    /// Run `f` with `fake_bin` first on `PATH` and
    /// `$TAIRITSU_TEST_FAKE_CARGO_MARKER` pointing at `marker`, under
    /// [`ENV_LOCK`] so the process-global `PATH` cannot race another
    /// cargo-spawning test.
    #[cfg(unix)]
    fn with_fake_cargo_on_path<R>(fake_bin: &Path, marker: &Path, f: impl FnOnce() -> R) -> R {
        with_env_vars(
            &[
                ("CARGO_TARGET_DIR", None),
                ("CARGO_BUILD_TARGET_DIR", None),
                (
                    "TAIRITSU_TEST_FAKE_CARGO_MARKER",
                    Some(marker.to_str().expect("marker path is UTF-8")),
                ),
            ],
            || {
                let _path = PathRestore::prepend(fake_bin);
                f()
            },
        )
    }

    /// A probe past its ceiling reports no answer instead of waiting for the
    /// child. The fake `cargo` records that it ran and then sleeps 5 s, far past
    /// the injected 200 ms ceiling (deterministic: 5 s ≫ 0.2 s).
    ///
    /// MUT:target-dir-timeout-unbounded — ignoring `timeout` (the old
    /// `METADATA_TIMEOUT`) makes this take ~5 s and reds the elapsed assertion;
    /// joining the stdout drainer on the timeout path does the same.
    #[cfg(unix)]
    #[test]
    fn a_metadata_probe_past_its_timeout_reports_none() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().expect("temp dir");
        let (project, configured) = configured_test_project(&temp);
        let real_cargo =
            find_executable_on_path("cargo").expect("the test process must start with a cargo");

        let fake_bin = temp.path().join("fake-cargo-bin");
        std::fs::create_dir_all(&fake_bin).expect("fake cargo dir");
        let fake_cargo = fake_bin.join("cargo");
        // `sleep` stays a child of `sh`, so its stdout pipe outlives the kill:
        // the ceiling must not wait for the drainer.
        std::fs::write(
            &fake_cargo,
            "#!/bin/sh\n: > \"$TAIRITSU_TEST_FAKE_CARGO_MARKER\"\nsleep 5\n",
        )
        .expect("fake cargo script");
        std::fs::set_permissions(&fake_cargo, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake cargo");
        let marker = temp.path().join("fake-cargo-ran");

        with_fake_cargo_on_path(&fake_bin, &marker, || {
            let started = Instant::now();
            let timed_out = cargo_metadata_target_directory(
                &project.join("Cargo.toml"),
                Some(&project),
                Duration::from_millis(200),
            );
            let elapsed = started.elapsed();

            assert_eq!(timed_out, None, "a probe past its ceiling is no answer");
            assert!(
                marker.exists(),
                "the fake cargo on PATH must have been executed"
            );
            assert!(
                elapsed < Duration::from_secs(2),
                "the 200 ms ceiling must return well before the fake's 5 s sleep: {elapsed:?}"
            );

            // Same fake-first PATH: the real cargo is still reachable by
            // absolute path, so the `None` above is the ceiling, not a missing
            // toolchain.
            assert_eq!(
                cargo_metadata_target_directory_with(
                    &real_cargo,
                    &project.join("Cargo.toml"),
                    Some(&project),
                    METADATA_TIMEOUT,
                ),
                Some(configured),
                "the real cargo must still answer the configured [build] target-dir"
            );
        });
    }
}
