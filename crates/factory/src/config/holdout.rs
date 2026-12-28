//! Hidden test set reading.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::ConfigError;
use super::toml::parse_toml;
use super::values::{
    as_command, as_list, as_relative_path, check_table, hex_bytes, home_dir, lexical_join, py_repr,
    required, resolve_path,
};

const HOLDOUT_MANIFEST: &str = "holdout.toml";
const HOLDOUT_FILES: &str = "files";
const HOLDOUT_KEYS: &[&str] = &["files", "commands"];

/// A loaded hidden test set.
#[derive(Clone, PartialEq)]
pub struct HoldoutSet {
    pub name: String,
    pub sha256: String,
    pub files: Vec<(String, Vec<u8>)>,
    pub commands: Vec<Vec<String>>,
    pub references: Vec<(String, Vec<u8>)>,
}

impl fmt::Debug for HoldoutSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HoldoutSet")
            .field("name", &self.name)
            .field("sha256", &self.sha256)
            .finish()
    }
}

enum Failure {
    Config(ConfigError),
    Io(std::io::Error),
}

impl From<ConfigError> for Failure {
    fn from(error: ConfigError) -> Self {
        Self::Config(error)
    }
}

type HoldoutResult<T> = Result<T, Failure>;

/// Loads the named hidden test set for a repository.
///
/// # Errors
///
/// Returns [`ConfigError`] when the set is missing, malformed, or unreadable.
pub fn load_holdout_set(
    hstack_home: &Path,
    repo_id: &str,
    name: &str,
) -> Result<HoldoutSet, ConfigError> {
    let root = lexical_join(hstack_home, &["holdouts", repo_id, name]);
    match holdout_set(&root, name) {
        Ok(set) => Ok(set),
        Err(Failure::Config(error)) => Err(ConfigError::new(format!(
            "holdout set {} at {}: {error}",
            py_repr(name),
            root.display()
        ))),
        Err(Failure::Io(error)) => Err(ConfigError::new(format!(
            "holdout set {} at {}: cannot read: {}",
            py_repr(name),
            root.display(),
            io_reason(&error)
        ))),
    }
}

fn io_reason(error: &std::io::Error) -> String {
    let text = error.to_string();
    match text.find(" (os error ") {
        Some(index) => text[..index].to_string(),
        None => text,
    }
}

fn holdout_set(root: &Path, name: &str) -> HoldoutResult<HoldoutSet> {
    let home = resolve_path(&home_dir());
    let resolved_root = resolve_path(root);
    if !is_relative_to(&resolved_root, &home) {
        return Err(Failure::Config(ConfigError::new(format!(
            "must live under the home directory {}, which Tier 1 denies",
            home.display()
        ))));
    }
    if resolved_root != root {
        return Err(Failure::Config(ConfigError::new(
            "must be a real directory path with no symlink in it",
        )));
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
        return Err(Failure::Config(ConfigError::new(
            "must hold exactly holdout.toml and files/, and beside them only reference.patch, reference-2.patch and so on, with no gap in the numbers",
        )));
    }
    let manifest = regular_bytes(&root.join(HOLDOUT_MANIFEST))?;
    let manifest_text = std::str::from_utf8(&manifest).map_err(|error| {
        Failure::Config(ConfigError::new(format!(
            "invalid {HOLDOUT_MANIFEST}: {error}"
        )))
    })?;
    let raw = parse_toml(manifest_text).map_err(|error| {
        Failure::Config(ConfigError::new(format!(
            "invalid {HOLDOUT_MANIFEST}: {error}"
        )))
    })?;
    check_table(&raw, HOLDOUT_KEYS, HOLDOUT_MANIFEST, &[])?;
    let paths = as_list(required(&raw, "files"), "files", as_relative_path)?;
    let commands = as_list(required(&raw, "commands"), "commands", as_command)?;
    if paths.is_empty() || commands.is_empty() {
        return Err(Failure::Config(ConfigError::new(
            "files and commands must each list at least one entry",
        )));
    }
    check_file_overlap(&paths)?;
    let files_root = root.join(HOLDOUT_FILES);
    let mut found = BTreeMap::new();
    let mut relative_parts = Vec::new();
    walk_files(&files_root, &mut relative_parts, &mut found)?;
    let found_names: HashSet<&String> = found.keys().collect();
    let path_names: HashSet<&String> = paths.iter().collect();
    if found_names != path_names {
        return Err(Failure::Config(ConfigError::new(format!(
            "files/ holds {} file(s); it must hold exactly the {} the manifest names",
            found.len(),
            paths.len()
        ))));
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
    let digest = hasher.finalize();
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let data = found.remove(&path).expect("checked set equality above");
        files.push((path, data));
    }
    Ok(HoldoutSet {
        name: name.to_string(),
        sha256: hex_bytes(digest.as_ref()),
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
        return Err(Failure::Config(ConfigError::new(
            "holds an entry that is not a regular file",
        )));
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
        return Err(Failure::Config(ConfigError::new(
            "files overlap each other or reach into .git/",
        )));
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

fn casefold(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        match ch {
            'ß' | 'ẞ' => out.push_str("ss"),
            'ς' => out.push('σ'),
            other => out.extend(other.to_lowercase()),
        }
    }
    out
}

struct WalkEntry {
    name: String,
    path: PathBuf,
    is_symlink: bool,
    in_dirs: bool,
}

fn walk_files(
    folder: &Path,
    relative_parts: &mut Vec<String>,
    found: &mut BTreeMap<String, Vec<u8>>,
) -> HoldoutResult<()> {
    let metadata = std::fs::symlink_metadata(folder).map_err(Failure::Io)?;
    if metadata.file_type().is_symlink() {
        return Err(Failure::Config(ConfigError::new(
            "files/ must not hold a symlink",
        )));
    }
    let directory = std::fs::read_dir(folder).map_err(Failure::Io)?;
    let mut entries = Vec::new();
    for entry in directory {
        let entry = entry.map_err(Failure::Io)?;
        let name = entry.file_name().to_string_lossy().into_owned();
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
        return Err(Failure::Config(ConfigError::new(
            "files/ must not hold a symlink",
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_support::{
        EnvGuard, lock_env, make_dir, symlink, temp_root, toml_string, toml_strings, write_file,
    };
    use sha2::{Digest, Sha256};

    const SET: &str = "shout-empty";
    const HIDDEN: &str = "tests/secret_case/xq_probe.sh";
    const MARKER: &str = "HOLDOUT-MARKER-7f3a";
    const NAME_MARKER: &str = "xq_probe";
    const CHECK: &str = "echo \"HOLDOUT-MARKER-7f3a running\"\ngrep -qx \"hello world\" src/app.txt || { echo \"HOLDOUT-MARKER-7f3a wanted hello world\" >&2; exit 1; }\n";

    struct Fixture {
        _env: EnvGuard,
        _dir: tempfile::TempDir,
        hstack_home: PathBuf,
        home: PathBuf,
        set: PathBuf,
    }

    fn manifest(files: &[&str], commands: &[&[&str]]) -> String {
        let files_text = toml_strings(
            &files
                .iter()
                .map(|item| (*item).to_string())
                .collect::<Vec<_>>(),
        );
        let groups: Vec<String> = commands
            .iter()
            .map(|group| {
                let values: Vec<String> = group.iter().map(|item| toml_string(item)).collect();
                format!("[{}]", values.join(", "))
            })
            .collect();
        format!("files = {files_text}\ncommands = [{}]\n", groups.join(", "))
    }

    fn write_set(set_root: &Path) -> PathBuf {
        write_file(set_root, &format!("files/{HIDDEN}"), CHECK);
        write_file(
            set_root,
            "holdout.toml",
            &manifest(&[HIDDEN], &[&["sh", HIDDEN]]),
        );
        set_root.to_path_buf()
    }

    fn fixture() -> Fixture {
        let (dir, root) = temp_root();
        let home = root.clone();
        let hstack_home = root.join("hstack-home");
        let set = hstack_home.join("holdouts").join("widgets").join(SET);
        write_set(&set);
        let mut env = EnvGuard::new();
        env.set("HOME", &home.to_string_lossy());
        env.set("HSTACK_HOME", &hstack_home.to_string_lossy());
        Fixture {
            _env: env,
            _dir: dir,
            hstack_home,
            home,
            set,
        }
    }

    fn load_ok(fixture: &Fixture, name: &str) -> HoldoutSet {
        match load_holdout_set(&fixture.hstack_home, "widgets", name) {
            Ok(set) => set,
            Err(err) => panic!("{err}"),
        }
    }

    fn load_err(fixture: &Fixture, name: &str) -> String {
        match load_holdout_set(&fixture.hstack_home, "widgets", name) {
            Ok(_) => panic!("expected an error"),
            Err(err) => err.to_string(),
        }
    }

    fn digest(parts: &[&[u8]]) -> String {
        let mut hasher = Sha256::new();
        for part in parts {
            hasher.update((part.len() as u64).to_be_bytes());
            hasher.update(part);
        }
        crate::config::values::hex_bytes(hasher.finalize().as_ref())
    }

    #[test]
    fn loads_a_set_and_matches_the_digest() {
        let _guard = lock_env();
        let fixture = fixture();
        let set = load_ok(&fixture, SET);
        assert_eq!(set.name, SET);
        assert_eq!(
            set.files,
            vec![(HIDDEN.to_string(), CHECK.as_bytes().to_vec())]
        );
        assert_eq!(
            set.commands,
            vec![vec!["sh".to_string(), HIDDEN.to_string()]]
        );
        assert!(set.references.is_empty());
        let manifest = std::fs::read(fixture.set.join("holdout.toml")).expect("manifest");
        let expected = digest(&[&manifest, HIDDEN.as_bytes(), CHECK.as_bytes()]);
        assert_eq!(set.sha256, expected);
        assert!(!format!("{set:?}").contains(MARKER));
    }

    #[test]
    fn pin_covers_manifest_and_every_file() {
        let _guard = lock_env();
        let fixture = fixture();
        let first = load_ok(&fixture, SET).sha256;
        assert_eq!(load_ok(&fixture, SET).sha256, first);
        let manifest_path = fixture.set.join("holdout.toml");
        let mut text = std::fs::read_to_string(&manifest_path).expect("manifest");
        text.push('\n');
        std::fs::write(&manifest_path, text).expect("write manifest");
        let second = load_ok(&fixture, SET).sha256;
        let hidden_path = fixture.set.join("files").join(HIDDEN);
        let mut hidden = std::fs::read_to_string(&hidden_path).expect("hidden");
        hidden.push('\n');
        std::fs::write(&hidden_path, hidden).expect("write hidden");
        let third = load_ok(&fixture, SET).sha256;
        assert_eq!(
            [first, second, third].iter().collect::<HashSet<_>>().len(),
            3
        );
        assert!(!format!("{:?}", load_ok(&fixture, SET)).contains(MARKER));
    }

    #[test]
    fn hash_covers_each_patch_and_stays_same_without_one() {
        let _guard = lock_env();
        let fixture = fixture();
        let plain = digest(&[
            &std::fs::read(fixture.set.join("holdout.toml")).expect("manifest"),
            HIDDEN.as_bytes(),
            CHECK.as_bytes(),
        ]);
        assert_eq!(load_ok(&fixture, SET).sha256, plain);
        let mut hashes = vec![plain];
        for (name, patch) in [
            ("reference.patch", "right\n"),
            ("reference.patch", "wrong\n"),
            ("reference-2.patch", "right\n"),
            ("reference-2.patch", "also right\n"),
        ] {
            std::fs::write(fixture.set.join(name), patch).expect("write patch");
            hashes.push(load_ok(&fixture, SET).sha256);
        }
        let unique: HashSet<&String> = hashes.iter().collect();
        assert_eq!(unique.len(), 5);
    }

    #[test]
    fn gap_in_patch_numbers_is_malformed() {
        let _guard = lock_env();
        for names in [
            &["reference-2.patch"][..],
            &["reference.patch", "reference-3.patch"][..],
            &["reference.patch", "reference-1.patch"][..],
            &["reference.patch", "reference-02.patch"][..],
        ] {
            let fixture = fixture();
            for name in names {
                std::fs::write(fixture.set.join(name), "patch\n").expect("write patch");
            }
            let message = load_err(&fixture, SET);
            assert!(message.contains("holdout set 'shout-empty'"), "{message:?}");
            assert!(message.contains("no gap"), "{message:?}");
        }
    }

    #[test]
    fn malformed_or_missing_set_is_refused() {
        let _guard = lock_env();
        for case in 0..18 {
            let fixture = fixture();
            let set = fixture.set.clone();
            match case {
                0 => {
                    std::fs::remove_dir_all(&set).expect("remove set");
                }
                1 => {
                    std::fs::remove_file(set.join("files").join(HIDDEN)).expect("remove hidden");
                }
                2 => {
                    write_file(&set, "files/tests/extra.sh", "x\n");
                }
                3 => {
                    write_file(&set, "README.md", "x\n");
                }
                4 => {
                    write_file(&set, "holdout.toml", "files = [");
                }
                5 => {
                    write_file(
                        &set,
                        "holdout.toml",
                        &format!("files = [\"{HIDDEN}\"]\ncommands = [[\"sh\"]]\nextra = 1\n"),
                    );
                }
                6 => {
                    write_file(
                        &set,
                        "holdout.toml",
                        &format!("files = [\"{HIDDEN}\"]\ncommands = []\n"),
                    );
                }
                7 => {
                    write_file(
                        &set,
                        "holdout.toml",
                        "files = [\"../escape.sh\"]\ncommands = [[\"sh\"]]\n",
                    );
                }
                8 => {
                    write_file(
                        &set,
                        "holdout.toml",
                        "files = [\".git/hooks/pre-commit\"]\ncommands = [[\"sh\"]]\n",
                    );
                }
                9 => {
                    let upper = HIDDEN.to_uppercase();
                    write_file(
                        &set,
                        "holdout.toml",
                        &format!("files = [\"{HIDDEN}\", \"{upper}\"]\ncommands = [[\"sh\"]]\n"),
                    );
                }
                10 => {
                    write_file(
                        &set,
                        "holdout.toml",
                        "files = [\".GIT/hooks/pre-commit\"]\ncommands = [[\"sh\"]]\n",
                    );
                }
                11 => {
                    write_file(&set, "files/Tests/other.sh", "x\n");
                    write_file(
                        &set,
                        "holdout.toml",
                        &format!(
                            "files = [\"{HIDDEN}\", \"Tests/other.sh\"]\ncommands = [[\"sh\"]]\n"
                        ),
                    );
                }
                12 => {
                    let hidden = set.join("files").join(HIDDEN);
                    std::fs::remove_file(&hidden).expect("remove hidden");
                    symlink(&set.join("holdout.toml"), &hidden).expect("symlink hidden");
                }
                13 => {
                    let hidden = set.join("files").join(HIDDEN);
                    std::fs::remove_file(&hidden).expect("remove hidden");
                    std::fs::create_dir_all(&hidden).expect("hidden dir");
                }
                14 => {
                    std::fs::remove_file(set.join("holdout.toml")).expect("remove manifest");
                    std::fs::create_dir_all(set.join("holdout.toml")).expect("manifest dir");
                }
                15 => {
                    std::fs::create_dir_all(set.join("reference.patch")).expect("patch dir");
                }
                16 => {
                    let hidden = set.join("files").join(HIDDEN);
                    std::fs::remove_file(&hidden).expect("remove hidden");
                    let files_real = set.with_file_name("files-real");
                    std::fs::rename(set.join("files"), &files_real).expect("move files");
                    symlink(&files_real, &set.join("files")).expect("symlink files");
                }
                17 => {
                    std::fs::remove_dir_all(set.join("files")).expect("remove files dir");
                    std::fs::write(set.join("files"), "x").expect("files regular file");
                }
                _ => unreachable!(),
            }
            let message = load_err(&fixture, SET);
            assert!(
                message.contains("holdout set 'shout-empty'"),
                "case {case}: {message:?}"
            );
            assert!(!message.contains(NAME_MARKER), "case {case}: {message:?}");
            let expected = match case {
                0 => "cannot read",
                1 | 2 | 13 => "manifest names",
                3 => "must hold exactly",
                4 => "invalid holdout.toml",
                5 => "unknown key",
                6 => "at least one",
                7 => "repository-relative",
                8..=11 => "overlap",
                12 | 14 | 15 => "not a regular file",
                16 => "must not hold a symlink",
                17 => "cannot read",
                _ => unreachable!(),
            };
            assert!(
                message.contains(expected),
                "case {case}: {message:?} lacks {expected:?}"
            );
        }
    }

    #[test]
    fn extra_empty_directory_is_allowed() {
        let _guard = lock_env();
        let fixture = fixture();
        std::fs::create_dir_all(fixture.set.join("files/tests/secret_case/empty"))
            .expect("empty dir");
        let set = load_ok(&fixture, SET);
        assert_eq!(set.files.len(), 1);
    }

    #[test]
    fn symlinks_are_refused() {
        let _guard = lock_env();
        let first = fixture();
        let dlink = first.set.join("files/tests/secret_case/dlink");
        symlink(&first.home, &dlink).expect("symlink dir");
        let message = load_err(&first, SET);
        assert!(
            message.contains("files/ must not hold a symlink"),
            "{message:?}"
        );

        let second = fixture();
        let link_root = second.hstack_home.join("holdouts/widgets/link");
        symlink(&second.set, &link_root).expect("symlink root");
        let message = load_err(&second, "link");
        assert!(
            message.contains("must be a real directory path with no symlink in it"),
            "{message:?}"
        );
    }

    #[test]
    fn root_outside_home_is_refused() {
        let _guard = lock_env();
        let (_dir, root) = temp_root();
        let hstack_home = root.join("hstack-home");
        write_set(&hstack_home.join("holdouts/widgets").join(SET));
        let elsewhere = root.join("elsewhere");
        make_dir(&root, "elsewhere");
        let mut env = EnvGuard::new();
        env.set("HOME", &elsewhere.to_string_lossy());
        let message = match load_holdout_set(&hstack_home, "widgets", SET) {
            Ok(_) => panic!("expected an error"),
            Err(err) => err.to_string(),
        };
        assert!(message.contains("under the home directory"), "{message:?}");
    }
}
