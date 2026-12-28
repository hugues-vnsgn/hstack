//! Hidden test set reading.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::{
    ConfigError, as_command, as_list, as_relative_path, check_table, hex_bytes, parse_toml,
    required,
};
use crate::os::fs::{FsError, resolve};
use crate::pystr::casefold;
use crate::types::{HoldoutSet, HstackHome, Slug};

const HOLDOUT_MANIFEST: &str = "holdout.toml";
const HOLDOUT_FILES: &str = "files";
pub const HOLDOUT_KEYS: &[&str] = &["files", "commands"];

enum Failure {
    Problem(String),
    Io(std::io::Error),
}

type HoldoutResult<T> = Result<T, Failure>;

/// Loads the named hidden test set for a repository.
///
/// # Errors
///
/// Returns [`ConfigError`] when the set is missing, malformed, or unreadable.
pub fn load_holdout_set(
    home: &HstackHome,
    repo_id: &Slug,
    name: &Slug,
) -> Result<HoldoutSet, ConfigError> {
    let root = home.holdout_set(repo_id, name);
    let result = holdout_set(&root, name);
    wrap_holdout(root, name, result)
}

#[cfg(test)]
pub(super) fn load_holdout_set_at(
    home: &HstackHome,
    user_home: &Path,
    repo_id: &Slug,
    name: &Slug,
) -> Result<HoldoutSet, ConfigError> {
    let root = home.holdout_set(repo_id, name);
    let result = holdout_set_at(&root, name, user_home);
    wrap_holdout(root, name, result)
}

fn wrap_holdout(
    root: PathBuf,
    name: &Slug,
    result: HoldoutResult<HoldoutSet>,
) -> Result<HoldoutSet, ConfigError> {
    match result {
        Ok(set) => Ok(set),
        Err(Failure::Problem(problem)) => Err(ConfigError::HoldoutSet {
            name: name.as_str().to_owned(),
            folder: root,
            problem,
        }),
        Err(Failure::Io(error)) => {
            let reason = FsError::new(&root, error).reason();
            Err(ConfigError::HoldoutSet {
                name: name.as_str().to_owned(),
                folder: root,
                problem: format!("cannot read: {reason}"),
            })
        }
    }
}

fn holdout_set(root: &Path, name: &Slug) -> HoldoutResult<HoldoutSet> {
    let home_path = crate::os::user::home().map_err(Failure::Io)?;
    holdout_set_at(root, name, &home_path)
}

fn holdout_set_at(root: &Path, name: &Slug, home_path: &Path) -> HoldoutResult<HoldoutSet> {
    let home = resolve(home_path);
    let resolved_root = resolve(root);
    if !is_relative_to(&resolved_root, &home) {
        return Err(Failure::Problem(format!(
            "must live under the home directory {}, which Tier 1 denies",
            home.display()
        )));
    }
    if resolved_root != root {
        return Err(Failure::Problem(
            "must be a real directory path with no symlink in it".to_string(),
        ));
    }
    let mut entries: HashSet<String> = HashSet::new();
    let directory = std::fs::read_dir(root).map_err(Failure::Io)?;
    for entry in directory {
        let entry = entry.map_err(Failure::Io)?;
        entries.insert(entry.file_name().to_string_lossy().into_owned());
    }
    let required_names = [HOLDOUT_FILES, HOLDOUT_MANIFEST];
    let extra_count = entries
        .iter()
        .filter(|name| !required_names.contains(&name.as_str()))
        .count();
    let mut references = Vec::new();
    for number in 1..=extra_count {
        references.push(if number == 1 {
            "reference".to_string()
        } else {
            format!("reference-{number}")
        });
    }
    let mut expected: HashSet<String> = required_names
        .iter()
        .map(|key| (*key).to_string())
        .collect();
    for reference in &references {
        expected.insert(format!("{reference}.patch"));
    }
    if entries != expected {
        return Err(Failure::Problem(
            "must hold exactly holdout.toml and files/, and beside them only reference.patch, reference-2.patch and so on, with no gap in the numbers"
                .to_string(),
        ));
    }
    let manifest = regular_bytes(&root.join(HOLDOUT_MANIFEST))?;
    let manifest_text = std::str::from_utf8(&manifest)
        .map_err(|error| Failure::Problem(format!("invalid {HOLDOUT_MANIFEST}: {error}")))?;
    let raw = parse_toml(manifest_text)
        .map_err(|error| Failure::Problem(format!("invalid {HOLDOUT_MANIFEST}: {error}")))?;
    check_table(&raw, HOLDOUT_KEYS, &[], HOLDOUT_MANIFEST).map_err(Failure::Problem)?;
    let paths =
        as_list(required(&raw, "files"), "files", as_relative_path).map_err(Failure::Problem)?;
    let commands =
        as_list(required(&raw, "commands"), "commands", as_command).map_err(Failure::Problem)?;
    if paths.is_empty() || commands.is_empty() {
        return Err(Failure::Problem(
            "files and commands must each list at least one entry".to_string(),
        ));
    }
    check_file_overlap(&paths)?;
    let files_root = root.join(HOLDOUT_FILES);
    let mut found = BTreeMap::new();
    let mut relative_parts = Vec::new();
    walk_files(&files_root, &mut relative_parts, &mut found)?;
    let found_names: HashSet<&String> = found.keys().collect();
    let path_names: HashSet<&String> = paths.iter().collect();
    if found_names != path_names {
        return Err(Failure::Problem(format!(
            "files/ holds {} file(s); it must hold exactly the {} the manifest names",
            found.len(),
            paths.len()
        )));
    }
    let mut patches = Vec::new();
    for reference in &references {
        let bytes = regular_bytes(&root.join(format!("{reference}.patch")))?;
        patches.push((reference.clone(), bytes));
    }
    let mut sorted_paths = paths.clone();
    sorted_paths.sort();
    let mut hasher = Sha256::new();
    update_digest(&mut hasher, &manifest);
    for path in &sorted_paths {
        let data = found.get(path).expect("checked set equality above");
        update_digest(&mut hasher, path.as_bytes());
        update_digest(&mut hasher, data);
    }
    for (reference, data) in &patches {
        update_digest(&mut hasher, reference.as_bytes());
        update_digest(&mut hasher, data);
    }
    let sha256 = hex_bytes(&hasher.finalize());
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let data = found.remove(&path).expect("checked set equality above");
        files.push((path, data));
    }
    Ok(HoldoutSet {
        name: name.clone(),
        sha256,
        files,
        commands,
        references: patches,
    })
}

fn update_digest(hasher: &mut Sha256, part: &[u8]) {
    hasher.update((part.len() as u64).to_be_bytes());
    hasher.update(part);
}

fn regular_bytes(path: &Path) -> HoldoutResult<Vec<u8>> {
    let metadata = std::fs::symlink_metadata(path).map_err(Failure::Io)?;
    if !metadata.file_type().is_file() {
        return Err(Failure::Problem(
            "holds an entry that is not a regular file".to_string(),
        ));
    }
    std::fs::read(path).map_err(Failure::Io)
}

fn is_relative_to(path: &Path, base: &Path) -> bool {
    path == base || path.strip_prefix(base).is_ok()
}

fn check_file_overlap(paths: &[String]) -> HoldoutResult<()> {
    let folded: Vec<String> = paths.iter().map(|path| casefold(path)).collect();
    let folded_set: HashSet<&String> = folded.iter().collect();
    let mut parents: HashSet<String> = HashSet::new();
    for path in &folded {
        for parent in parent_paths(path) {
            parents.insert(parent);
        }
    }
    let mut spelled: HashSet<String> = HashSet::new();
    for path in paths {
        for parent in parent_paths(path) {
            spelled.insert(parent);
        }
    }
    let mut casefolded_spelled: HashSet<String> = HashSet::new();
    for parent in &spelled {
        casefolded_spelled.insert(casefold(parent));
    }
    let duplicate = folded_set.len() != folded.len();
    let nested = parents.iter().any(|parent| folded_set.contains(parent));
    let case_collision = spelled.len() != casefolded_spelled.len();
    let git = folded
        .iter()
        .any(|path| path.split('/').any(|part| part == ".git"));
    if duplicate || nested || case_collision || git {
        return Err(Failure::Problem(
            "files overlap each other or reach into .git/".to_string(),
        ));
    }
    Ok(())
}

fn parent_paths(path: &str) -> Vec<String> {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let mut parents = Vec::new();
    for count in (0..parts.len()).rev() {
        if count == 0 {
            parents.push(".".to_string());
        } else {
            parents.push(parts[..count].join("/"));
        }
    }
    parents
}

struct WalkEntry {
    name: String,
    path: PathBuf,
    is_symlink: bool,
    in_dirs: bool,
}

pub(super) fn relative_name(name: &std::ffi::OsStr) -> String {
    match name.to_str() {
        Some(text) => text.to_owned(),
        None => format!("\0{}", hex_bytes(name.as_encoded_bytes())),
    }
}

fn walk_files(
    folder: &Path,
    relative_parts: &mut Vec<String>,
    found: &mut BTreeMap<String, Vec<u8>>,
) -> HoldoutResult<()> {
    let directory = std::fs::read_dir(folder).map_err(Failure::Io)?;
    let metadata = std::fs::symlink_metadata(folder).map_err(Failure::Io)?;
    if metadata.file_type().is_symlink() {
        return Err(Failure::Problem(format!(
            "{HOLDOUT_FILES}/ must not hold a symlink"
        )));
    }
    let mut entries = Vec::new();
    for entry in directory {
        let entry = entry.map_err(Failure::Io)?;
        let name = relative_name(&entry.file_name());
        let path = entry.path();
        let file_type = entry.file_type().map_err(Failure::Io)?;
        let is_symlink = file_type.is_symlink();
        let in_dirs = if is_symlink {
            std::fs::metadata(&path)
                .map(|meta| meta.is_dir())
                .unwrap_or(false)
        } else {
            file_type.is_dir()
        };
        entries.push(WalkEntry {
            name,
            path,
            is_symlink,
            in_dirs,
        });
    }
    if entries
        .iter()
        .any(|entry| entry.in_dirs && entry.is_symlink)
    {
        return Err(Failure::Problem(format!(
            "{HOLDOUT_FILES}/ must not hold a symlink"
        )));
    }
    entries.sort_by(|left, right| left.name.cmp(&right.name));
    for entry in &entries {
        if entry.in_dirs {
            continue;
        }
        let data = regular_bytes(&entry.path)?;
        let mut parts = relative_parts.clone();
        parts.push(entry.name.clone());
        found.insert(parts.join("/"), data);
    }
    for entry in entries {
        if !entry.in_dirs {
            continue;
        }
        relative_parts.push(entry.name);
        walk_files(&entry.path, relative_parts, found)?;
        relative_parts.pop();
    }
    Ok(())
}
