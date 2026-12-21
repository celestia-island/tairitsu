use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheManifest {
    pub set_name: String,
    pub version: String,
    pub source_hash: String,
    pub icon_count: usize,
    pub icons: HashMap<String, IconData>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IconData {
    pub path_d: String,
    pub tags: Vec<String>,
    pub aliases: Vec<String>,
}

impl CacheManifest {
    pub fn load(path: &Path) -> Option<Self> {
        let content = fs::read_to_string(path).ok()?;
        serde_json::from_str(&content).ok()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let content = serde_json::to_string(self)?;
        let mut f = fs::File::create(path)?;
        f.write_all(content.as_bytes())
    }

    pub fn compute_hash(data: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(data);
        format!("{:x}", hasher.finalize())
    }

    pub fn verify_hash(&self, current_data: &[u8]) -> bool {
        let current_hash = Self::compute_hash(current_data);
        self.source_hash == current_hash
    }
}

pub struct IconCache {
    root: PathBuf,
    offline: bool,
}

impl IconCache {
    pub fn new(root: PathBuf, offline: bool) -> Self {
        Self { root, offline }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn is_offline(&self) -> bool {
        self.offline
    }

    pub fn set_dir(&self, set_name: &str, version: &str) -> PathBuf {
        self.root.join(set_name).join(version)
    }

    pub fn manifest_path(&self, set_name: &str, version: &str) -> PathBuf {
        self.set_dir(set_name, version).join("manifest.json")
    }

    pub fn svg_data_path(&self, set_name: &str, version: &str) -> PathBuf {
        self.set_dir(set_name, version).join("svg_data.dat")
    }

    pub fn font_path(&self, set_name: &str, version: &str) -> PathBuf {
        self.set_dir(set_name, version).join("subset.woff2")
    }

    pub fn load_manifest(&self, set_name: &str, version: &str) -> Option<CacheManifest> {
        let path = self.manifest_path(set_name, version);
        if path.exists() {
            CacheManifest::load(&path)
        } else {
            None
        }
    }

    pub fn save_manifest(&self, manifest: &CacheManifest) -> std::io::Result<()> {
        let path = self.manifest_path(&manifest.set_name, &manifest.version);
        manifest.save(&path)
    }

    pub fn save_svg_data(
        &self,
        set_name: &str,
        version: &str,
        entries: &[(String, String)],
    ) -> std::io::Result<PathBuf> {
        let dir = self.set_dir(set_name, version);
        fs::create_dir_all(&dir)?;
        let path = dir.join("svg_data.dat");
        let mut f = fs::File::create(&path)?;
        for (name, path_d) in entries {
            writeln!(f, "{}\t{}", name, path_d)?;
        }
        Ok(path)
    }

    pub fn load_svg_data(
        &self,
        set_name: &str,
        version: &str,
    ) -> std::io::Result<Vec<(String, String)>> {
        let path = self.svg_data_path(set_name, version);
        let content = fs::read_to_string(path)?;
        let mut entries = Vec::new();
        for line in content.lines() {
            if let Some((name, path_d)) = line.split_once('\t') {
                entries.push((name.to_string(), path_d.to_string()));
            }
        }
        Ok(entries)
    }

    pub fn ensure_dir(&self, set_name: &str, version: &str) -> std::io::Result<()> {
        let dir = self.set_dir(set_name, version);
        fs::create_dir_all(dir)
    }

    pub fn has_cache(&self, set_name: &str, version: &str) -> bool {
        self.manifest_path(set_name, version).exists()
    }
}

/// Root of the per-project icon cache.
///
/// Resolution follows the same table as the wasm component lookup and the WIT
/// cache: a non-empty `$CARGO_TARGET_DIR`, else cargo's own
/// `target_directory` (which covers `[build] target-dir` in
/// `.cargo/config.toml`, relative values included), else
/// `<manifest_dir>/target`; the cache then lives under
/// `<resolved>/tairitsu-cache/icons`. The probe is anchored INSIDE
/// `manifest_dir` (not the caller's working directory), so every command
/// given an explicit project directory or `--manifest-path` reaches the same
/// cache no matter where it is invoked from. (A command run with no path at
/// all defaults to `.`, so the cache follows the directory it was run in —
/// that is the caller naming a project, not a relocation.)
///
/// The generated `hikari_icons.rs` deliberately does not follow this root: it
/// is compiled into the consumer (via `TAIRITSU_ICONS_RS`) and is therefore
/// project-local source, while this cache is disposable acceleration.
///
/// `HIKARI_ICONS_CACHE`, when set to a non-empty value, is an explicit
/// override.
///
/// MUT:icons-cache-root-hardcoded — returning
/// `<manifest_dir>/target/tairitsu-cache/icons` directly reds
/// `the_icon_cache_root_follows_a_configured_target_dir` and
/// `the_icon_cache_root_follows_cargo_target_dir`.
/// MUT:icons-cache-root-follows-callers-config — probing from the process cwd
/// (`resolve_target_dir`) instead of inside `manifest_dir` reds
/// `the_icon_cache_root_follows_a_configured_target_dir`.
pub fn resolve_cache_root(manifest_dir: Option<&Path>) -> PathBuf {
    if let Some(root) = std::env::var_os("HIKARI_ICONS_CACHE").filter(|value| !value.is_empty()) {
        return PathBuf::from(root);
    }
    let Some(manifest_dir) = manifest_dir else {
        // The historical `None` shape: an explicit target dir from the
        // environment, or the caller's own `<cwd>/target`. Kept for source
        // compatibility with published consumers (v0.6.x).
        if let Some(dir) = std::env::var_os("CARGO_TARGET_DIR").filter(|v| !v.is_empty()) {
            return PathBuf::from(dir).join("tairitsu-cache").join("icons");
        }
        return std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("target")
            .join("tairitsu-cache")
            .join("icons");
    };
    // `Some(manifest_dir)` — the production shape — is a project property: it
    // follows the project's `[build] target-dir` rather than the caller's cwd
    // or config, so the cache does not move when the CLI is invoked from
    // another Cargo project.
    crate::utils::target_dir::resolve_project_target_dir(manifest_dir)
        .join("tairitsu-cache")
        .join("icons")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cache root is a project property: it follows the project's
    /// `[build] target-dir`, not the caller's config (the throwaway project's
    /// config sits below this crate's cwd, so a cwd-anchored probe would answer
    /// `<project>/target`).
    ///
    /// MUT:icons-cache-root-hardcoded — the hardcoded `<manifest>/target` root
    /// reds this assertion.
    /// MUT:icons-cache-root-follows-callers-config — `resolve_target_dir`
    /// (process cwd) reds the same assertion.
    #[test]
    fn the_icon_cache_root_follows_a_configured_target_dir() {
        let temp = tempfile::tempdir().expect("temp dir");
        let (project, configured) = crate::utils::target_dir::configured_test_project(&temp);
        let resolved = crate::utils::target_dir::with_cargo_target_dir_env(None, || {
            resolve_cache_root(Some(project.as_path()))
        });
        assert_eq!(
            resolved,
            configured.join("tairitsu-cache").join("icons"),
            "the icon cache lives under the project's configured target dir"
        );
    }

    /// MUT:icons-cache-root-hardcoded — this arm never probes cargo, so ignoring
    /// `$CARGO_TARGET_DIR` reds here too.
    #[test]
    fn the_icon_cache_root_follows_cargo_target_dir() {
        let resolved =
            crate::utils::target_dir::with_cargo_target_dir_env(Some("/tdm/env-target"), || {
                resolve_cache_root(Some(Path::new("/tdm/project")))
            });
        assert_eq!(
            resolved,
            PathBuf::from("/tdm/env-target")
                .join("tairitsu-cache")
                .join("icons")
        );
    }

    /// The published `None` shape (v0.6.x API) still answers: the cache root
    /// comes from an explicit `$CARGO_TARGET_DIR`, or from the caller's own
    /// `<cwd>/target`. Keeping it source-compatible is why the parameter is
    /// still an `Option`.
    ///
    /// MUT:icons-cache-none-shape-dropped — taking `&Path` again (no `None`
    /// arm) reds this test at compile time.
    #[test]
    fn the_published_none_shape_still_resolves() {
        let with_env = crate::utils::target_dir::with_env_vars(
            &[
                ("CARGO_TARGET_DIR", Some("/tdm/env-target")),
                ("HIKARI_ICONS_CACHE", None),
            ],
            || resolve_cache_root(None),
        );
        assert_eq!(
            with_env,
            PathBuf::from("/tdm/env-target")
                .join("tairitsu-cache")
                .join("icons")
        );
        let without_env = crate::utils::target_dir::with_env_vars(
            &[("CARGO_TARGET_DIR", None), ("HIKARI_ICONS_CACHE", None)],
            || resolve_cache_root(None),
        );
        let cwd = std::env::current_dir().expect("cwd");
        assert_eq!(
            without_env,
            cwd.join("target").join("tairitsu-cache").join("icons")
        );
    }

    /// MUT:icons-cache-override-ignored — dropping the `HIKARI_ICONS_CACHE`
    /// arm reds this test.
    #[test]
    fn an_explicit_hikari_icons_cache_override_wins() {
        let resolved = crate::utils::target_dir::with_env_vars(
            &[
                ("CARGO_TARGET_DIR", None),
                ("HIKARI_ICONS_CACHE", Some("/tdm/icons-cache")),
            ],
            || resolve_cache_root(Some(Path::new("/tdm/project"))),
        );
        assert_eq!(resolved, PathBuf::from("/tdm/icons-cache"));
    }

    /// Same "empty means unset" rule as `$CARGO_TARGET_DIR`: an empty override
    /// must not turn the cache root into a relative path in the cwd.
    #[test]
    fn an_empty_hikari_icons_cache_override_is_treated_as_unset() {
        let temp = tempfile::tempdir().expect("temp dir");
        let resolved = crate::utils::target_dir::with_env_vars(
            &[("CARGO_TARGET_DIR", None), ("HIKARI_ICONS_CACHE", Some(""))],
            || resolve_cache_root(Some(temp.path())),
        );
        assert_eq!(
            resolved,
            temp.path()
                .join("target")
                .join("tairitsu-cache")
                .join("icons")
        );
    }
}
