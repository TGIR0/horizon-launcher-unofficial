//! Local-only Prism Launcher / `.minecraft` detection and Java discovery for offline mode.
//! Offline mode never downloads Minecraft jars, assets, server jars, or Java runtimes from Mojang.

use crate::backend::{data_dir, prepare_job, Settings};
use crate::i18n::{tr, trf};
use crate::sources;
use horizon_platform::prepare;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalSourceKind {
    Prism,
    StandardMinecraft,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalSource {
    pub path: PathBuf,
    pub kind: LocalSourceKind,
}

impl LocalSource {
    pub fn kind_label(&self) -> &'static str {
        match self.kind {
            LocalSourceKind::Prism => "Prism Launcher",
            LocalSourceKind::StandardMinecraft => "Minecraft folder",
        }
    }
}

pub fn java_major_for(dir: &Path) -> i64 {
    fs::read_to_string(dir.join("research-lock.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|lock| lock["minecraft"]["java_major"].as_i64())
        .unwrap_or(25)
}

pub fn minecraft_version_for(dir: &Path) -> Option<String> {
    fs::read_to_string(dir.join("research-lock.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|lock| lock["minecraft"]["version"].as_str().map(str::to_owned))
        .filter(|v| !v.is_empty())
}

/// Detects a Prism Launcher or MultiMC root from its root folder, `instances/<name>`, or game dir.
pub fn detect_prism_root(path: &Path) -> Option<PathBuf> {
    let mut root = None;
    for dir in path.ancestors().take(5) {
        if dir.join("mmc-pack.json").is_file() {
            root = dir
                .ancestors()
                .find(|a| a.file_name().is_some_and(|n| n == "instances"))
                .and_then(Path::parent)
                .map(Path::to_path_buf)
                .or_else(|| dir.parent().map(Path::to_path_buf));
            break;
        }
        if dir.join("prismlauncher.cfg").is_file()
            || dir.join("meta").join("net.minecraft").is_dir()
            || (dir.join("instances").is_dir()
                && dir.join("libraries").is_dir()
                && dir.join("assets").is_dir())
        {
            root = Some(dir.to_path_buf());
            break;
        }
    }
    let root = root?;
    (root.join("libraries").is_dir() && root.join("assets").is_dir()).then_some(root)
}

pub fn classify_local_source(path: &Path) -> Option<LocalSource> {
    if !path.is_dir() {
        return None;
    }
    if let Some(root) = detect_prism_root(path) {
        let effective = if path.join("mmc-pack.json").is_file() {
            path.to_path_buf()
        } else {
            root
        };
        return Some(LocalSource {
            path: effective,
            kind: LocalSourceKind::Prism,
        });
    }
    if path.join("versions").is_dir() && path.join("assets").is_dir() {
        return Some(LocalSource {
            path: path.to_path_buf(),
            kind: LocalSourceKind::StandardMinecraft,
        });
    }
    None
}

/// Checks whether `source` holds the manifest for Minecraft `version` (mirrors `prism_manifest`).
pub fn has_minecraft_version(source: &LocalSource, version: &str) -> bool {
    match source.kind {
        LocalSourceKind::StandardMinecraft => source
            .path
            .join("versions")
            .join(version)
            .join(format!("{version}.json"))
            .is_file(),
        LocalSourceKind::Prism => {
            let Some(root) = detect_prism_root(&source.path) else {
                return false;
            };
            let mut candidates = vec![
                root.join("versions")
                    .join(version)
                    .join(format!("{version}.json")),
                root.join("meta/net.minecraft")
                    .join(version)
                    .join(format!("{version}.json")),
                root.join("meta/net.minecraft")
                    .join(format!("{version}.json")),
            ];
            if source.path.join("mmc-pack.json").is_file() {
                candidates.extend([
                    source
                        .path
                        .join("minecraft/versions")
                        .join(version)
                        .join(format!("{version}.json")),
                    source
                        .path
                        .join(".minecraft/versions")
                        .join(version)
                        .join(format!("{version}.json")),
                    source
                        .path
                        .join("versions")
                        .join(version)
                        .join(format!("{version}.json")),
                ]);
            }
            candidates.iter().any(|p| p.is_file())
        }
    }
}

pub fn auto_detect_sources(configured: Option<&Path>) -> Vec<LocalSource> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = configured.filter(|d| !d.as_os_str().is_empty()) {
        candidates.push(dir.to_path_buf());
    }
    if let Some(env_dir) = std::env::var_os("HORIZON_MINECRAFT_DIR").filter(|d| !d.is_empty()) {
        candidates.push(PathBuf::from(env_dir));
    }
    if let Some(folders) = sources::Folders::current() {
        let mut known = sources::known_folders(sources::Os::current(), &folders);
        // Prefer Prism/MultiMC so no separate server.jar is needed.
        known.sort_by_key(|(name, _)| !name.contains("Prism") && !name.contains("MultiMC"));
        candidates.extend(known.into_iter().map(|(_, dir)| dir));
        #[cfg(windows)]
        if let Some(local_app) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            candidates.push(local_app.join("Programs").join("PrismLauncher"));
            candidates.push(local_app.join("PrismLauncher"));
        }
    }

    let mut found = Vec::new();
    let mut seen = Vec::new();
    for candidate in candidates {
        if let Some(source) = classify_local_source(&candidate) {
            let key = fs::canonicalize(&source.path).unwrap_or_else(|_| source.path.clone());
            if !seen.contains(&key) {
                seen.push(key);
                found.push(source);
            }
        }
    }
    found
}

pub fn collect_local_java_homes(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut homes: Vec<PathBuf> = Vec::new();
    let mut push_unique = |home: PathBuf| {
        if !homes.contains(&home) {
            homes.push(home);
        }
    };

    for dir in dirs {
        let prism_root = detect_prism_root(dir).unwrap_or_else(|| dir.clone());
        let java_dir = prism_root.join("java");
        if let Ok(entries) = fs::read_dir(&java_dir) {
            let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            children.sort();
            for child in children {
                if let Some(home) = prepare::java::runtime_home(&child) {
                    push_unique(home);
                } else if child.is_dir() {
                    if let Ok(nested) = fs::read_dir(&child) {
                        for sub in nested.flatten().map(|e| e.path()) {
                            if let Some(home) = prepare::java::runtime_home(&sub) {
                                push_unique(home);
                            }
                        }
                    }
                }
            }
        }
        for home in prepare::java::minecraft_runtimes(&dir.join("runtime")) {
            push_unique(home);
        }
    }

    for runtime in crate::java::installed() {
        push_unique(runtime.home);
    }

    homes
}

pub fn find_local_java(major: i64, compiler: bool, dirs: &[PathBuf]) -> Result<PathBuf, String> {
    let find = if compiler {
        prepare::java::find
    } else {
        prepare::java::find_runtime
    };
    if let Ok(jdk) = find(major, &[]) {
        return Ok(jdk.home());
    }
    let extra = collect_local_java_homes(dirs);
    find(major, &extra).map(|jdk| jdk.home()).map_err(|_| {
        trf(
            "Local Java {major} was not found. Install Java {major} (for example Eclipse Temurin or Prism Launcher's Java) or set JAVA_HOME. Offline mode never downloads runtimes from Mojang.",
            &[("major", &major.to_string())],
        )
    })
}

fn find_local_server_jar(version: &str, minecraft_dir: &Path) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(env_jar) = std::env::var_os("HORIZON_SERVER_JAR").filter(|v| !v.is_empty()) {
        candidates.push(PathBuf::from(env_jar));
    }
    candidates.push(data_dir().join("server-jars").join(format!("{version}.jar")));
    candidates.push(
        minecraft_dir
            .join("versions")
            .join(version)
            .join("server.jar"),
    );
    candidates.push(minecraft_dir.join(format!("server-{version}.jar")));
    candidates.push(minecraft_dir.join("server.jar"));
    candidates.into_iter().find(|p| p.is_file())
}

fn resolve_local_source(explicit: Option<&Path>) -> Result<LocalSource, String> {
    if let Some(dir) = explicit.filter(|d| !d.as_os_str().is_empty()) {
        return classify_local_source(dir).ok_or_else(|| {
            trf(
                "{path} is not a recognized Prism Launcher or Minecraft folder. Choose a folder containing Prism Launcher (libraries + assets) or a .minecraft directory.",
                &[("path", &dir.display().to_string())],
            )
        });
    }
    let settings_dir = Settings::load().minecraft_dir;
    auto_detect_sources(settings_dir.as_deref())
        .into_iter()
        .next()
        .ok_or_else(|| {
            tr(
                "No local Prism Launcher or Minecraft folder found. Open Settings -> Minecraft folder and choose your Prism Launcher folder. Offline mode never downloads Minecraft from Mojang.",
            )
            .into()
        })
}

fn local_java_search_dirs(source_path: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![source_path.to_path_buf()];
    if let Some(root) = detect_prism_root(source_path) {
        dirs.push(root);
    }
    dirs.push(data_dir().join("minecraft"));
    if let Some(folders) = sources::Folders::current() {
        dirs.extend(
            sources::known_folders(sources::Os::current(), &folders)
                .into_iter()
                .map(|(_, d)| d),
        );
    }
    dirs
}

/// Builds a strictly local prepare command for offline mode with zero Mojang downloads.
pub fn build_local_preparer_command(
    dir: &Path,
    binary: Option<&Path>,
    version: &str,
    major: i64,
    needs_jdk: bool,
    reused: bool,
    explicit_minecraft: Option<&Path>,
    log: &dyn Fn(String),
) -> Result<(Command, PathBuf, Option<Command>), String> {
    let source = resolve_local_source(explicit_minecraft)?;
    let java_home = find_local_java(major, needs_jdk, &local_java_search_dirs(&source.path))?;

    match source.kind {
        LocalSourceKind::Prism => {
            log(trf(
                "Preparing offline from local Prism Launcher folder: {path}",
                &[("path", &source.path.display().to_string())],
            ));
            let cmd = match binary {
                Some(bin)
                    if prepare::sources_sha256(&dir.join("crates/horizon-prepare")).as_deref()
                        != Some(prepare::SOURCES_SHA256) =>
                {
                    let mut cmd = Command::new(bin);
                    crate::backend::with_java(&mut cmd, &java_home);
                    cmd.current_dir(dir).arg("--root").arg(dir);
                    if !reused {
                        cmd.arg("--prepare");
                    }
                    cmd.arg("--prism-dir")
                        .arg(&source.path)
                        .arg("--java-home")
                        .arg(&java_home)
                        .arg("--complete");
                    cmd
                }
                _ => {
                    let mut cmd = prepare_job::linked_prism(dir, &source.path, &java_home)?;
                    crate::backend::with_java(&mut cmd, &java_home);
                    cmd
                }
            };
            Ok((cmd, source.path, None))
        }
        LocalSourceKind::StandardMinecraft => {
            log(trf(
                "Preparing offline from local Minecraft folder: {path}",
                &[("path", &source.path.display().to_string())],
            ));
            let pins = fs::read_to_string(dir.join("research-lock.json"))
                .ok()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                .and_then(|lock| sources::Pins::read(&lock))
                .ok_or_else(|| {
                    tr("The version's research-lock.json doesn't pin the Minecraft files")
                        .to_string()
                })?;
            let linked = data_dir().join(sources::LINKED);
            let known = [("Local Minecraft", source.path.clone())];
            let no_fetch = |_: &str| -> Result<Vec<u8>, String> {
                Err(tr("Offline mode never downloads files from Mojang.").into())
            };
            let imported = prepare::artifacts::Lock::read(dir).map(|lock| lock.directory);
            let whole = imported.as_ref().ok().filter(|_| !reused);
            let resolved = sources::resolve(
                &source.path,
                &pins,
                &known,
                &linked,
                whole.map(PathBuf::as_path),
                &no_fetch,
                log,
            )?;
            let minecraft = match resolved {
                sources::Resolved::Folder(folder) => folder,
                sources::Resolved::NotFound(checked, _) => {
                    let base = sources::not_found(&pins.version, &checked, &source.path);
                    return Err(format!(
                        "{base}\nOffline mode never downloads files from Mojang. Choose your Prism Launcher folder or complete local .minecraft for {version}."
                    ));
                }
            };
            let jar = if reused {
                None
            } else {
                Some(find_local_server_jar(version, &source.path).ok_or_else(|| {
                    trf(
                        "Local server.jar for Minecraft {version} was not found. Point Minecraft folder to your Prism Launcher folder (no separate server.jar needed), or set HORIZON_SERVER_JAR to your local server jar.",
                        &[("version", version)],
                    )
                })?)
            };
            let mut cmd = prepare_job::linked(dir, &minecraft)?;
            cmd.arg(&java_home);
            if let Some(jar) = jar {
                cmd.arg(jar);
            }
            Ok((cmd, minecraft, None))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_prism_root_and_matching_version() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("PrismLauncher");
        fs::create_dir_all(root.join("libraries")).unwrap();
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::create_dir_all(root.join("meta/net.minecraft")).unwrap();
        fs::create_dir_all(root.join("instances/mc2641/minecraft")).unwrap();
        fs::write(root.join("prismlauncher.cfg"), "").unwrap();
        fs::write(root.join("instances/mc2641/mmc-pack.json"), "{}").unwrap();

        assert_eq!(detect_prism_root(&root), Some(root.clone()));
        assert_eq!(
            detect_prism_root(&root.join("instances/mc2641")),
            Some(root.clone())
        );
        let prism = classify_local_source(&root).unwrap();
        assert_eq!(prism.kind, LocalSourceKind::Prism);
        assert!(!has_minecraft_version(&prism, "26.4.1"));
        fs::write(root.join("meta/net.minecraft/26.4.1.json"), "{}").unwrap();
        assert!(has_minecraft_version(&prism, "26.4.1"));
    }

    #[test]
    fn collects_prism_managed_java_homes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("PrismLauncher");
        let java_bin = root.join("java/java-runtime-epsilon/bin");
        fs::create_dir_all(&java_bin).unwrap();
        fs::create_dir_all(root.join("libraries")).unwrap();
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(root.join("prismlauncher.cfg"), "").unwrap();
        let exe = if cfg!(windows) { "java.exe" } else { "java" };
        fs::write(java_bin.join(exe), b"").unwrap();

        let homes = collect_local_java_homes(&[root.clone()]);
        assert!(homes.contains(&root.join("java/java-runtime-epsilon")));
    }
}
