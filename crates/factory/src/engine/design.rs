//! Holding a design of the step `design` against the project, and handing it to the next step.

use std::collections::{HashMap, HashSet};

use unicode_normalization::UnicodeNormalization;

use crate::gates::{Side, run_diff_gate_rules};
use crate::git::DiffEntry;
use crate::text::markdown::{clean, inline_code, one_line, printable_line, visible};
use crate::types::{Design, DesignResult, FileChange, RepoPath, SetupConfig, VerificationConfig};

/// The most bytes of text in a design, so that it cannot push a later brief over a limit.
const SIZE_LIMIT: usize = 20_000;

/// The most faults that the next design brief lists.
const FAULT_LIMIT: usize = 50;

/// The most characters of a path that a fault shows.
const PATH_LIMIT: usize = 200;

/// What a design is held against: the files at the base, and what the Diff Gate refuses there.
#[derive(Clone, Copy)]
pub struct Ground<'a> {
    /// Every file at the base.
    pub files: &'a [RepoPath],
    /// Reads a file at the base. `None` refuses each change of a `package.json` with guarded keys.
    pub read: &'a dyn Fn(&RepoPath) -> Option<Vec<u8>>,
    pub verification: &'a VerificationConfig,
    pub setup: &'a SetupConfig,
    /// Those of the spec.
    pub allowed_protected_paths: &'a [String],
}

/// Takes the design of a worker that is done, if hStack accepts it.
///
/// # Errors
///
/// All that is wrong with it, as the feedback for the next try. It holds no secret.
pub fn accept(result: DesignResult, ground: &Ground<'_>) -> Result<Design, String> {
    let mut faults = match result.design {
        None => vec![printable_line(&result.worker.reason)],
        Some(design) if is_too_long(&design) => {
            vec!["The design is too long. Keep it under 20,000 bytes.".to_owned()]
        }
        Some(design) => match faults(&design, ground) {
            none if none.is_empty() => return Ok(design),
            faults => faults,
        },
    };
    if faults.len() > FAULT_LIMIT {
        let more = faults.len() - FAULT_LIMIT;
        faults.truncate(FAULT_LIMIT);
        faults.push(format!("And {more} more."));
    }
    let listed = faults.join("\n- ");
    Err(format!("hStack did not accept the design:\n\n- {listed}"))
}

/// Its section can be longer than its text, because an odd character gets an escape there.
fn is_too_long(design: &Design) -> bool {
    let files = design.files.iter().flat_map(|file| [&file.path, &file.why]);
    let tests = design
        .tests
        .iter()
        .flat_map(|test| [&test.path, &test.proves]);
    let texts = files.chain(tests).chain([&design.data, &design.risks]);
    texts.map(String::len).sum::<usize>() > SIZE_LIMIT || section(design).len() > SIZE_LIMIT
}

/// The files at the base, also by the name under which macOS finds them.
struct AtBase<'a> {
    files: HashSet<&'a RepoPath>,
    by_mac_name: HashMap<String, &'a RepoPath>,
}

impl<'a> AtBase<'a> {
    fn new(files: &'a [RepoPath]) -> Self {
        Self {
            files: files.iter().collect(),
            by_mac_name: files
                .iter()
                .map(|path| (mac_name(&path.to_text()), path))
                .collect(),
        }
    }

    /// The path as Git writes it, or why the design may not name it.
    ///
    /// A file at the base may have any name. A new one may not, because a worker on macOS would
    /// write into another file of the base, or below a link.
    fn place(&self, path: &str) -> Result<RepoPath, String> {
        let (own, shown) = (RepoPath::new(path), short(path));
        if self.files.contains(&own) {
            return Ok(own);
        }
        if !is_inside(path) {
            return Err(format!(
                "{shown} is no path in the repository. Write it from the root with `/` between \
                 the folders."
            ));
        }
        let name = mac_name(path);
        if let Some(old) = self.by_mac_name.get(&name) {
            let old = short(&old.to_text());
            return Err(format!(
                "{shown} is {old} of the base on a Mac, where case does not count. Write it as the \
                 base does, or take another name."
            ));
        }
        let mut folders = name.match_indices('/').map(|(end, _)| &name[..end]);
        if let Some(old) = folders.find_map(|folder| self.by_mac_name.get(folder)) {
            let old = short(&old.to_text());
            return Err(format!(
                "{shown} cannot be there, because {old} is no folder at the base. Take another \
                 path."
            ));
        }
        Ok(own)
    }
}

/// Two paths with the same name are one file on macOS, which counts neither case nor the two ways
/// to write an accent.
fn mac_name(path: &str) -> String {
    path.nfd().collect::<String>().to_lowercase()
}

fn faults(design: &Design, ground: &Ground<'_>) -> Vec<String> {
    let at_base = AtBase::new(ground.files);
    let (mut faults, mut changes) = (Vec::new(), Vec::new());
    if design.files.is_empty() {
        let fault = "`files` is empty. Name each file that the change adds, edits or deletes.";
        faults.push(fault.to_owned());
    }
    for file in &design.files {
        let shown = short(&file.path);
        faults.extend(no_word(&format!("`why` of {shown}"), &file.why));
        let path = match at_base.place(&file.path) {
            Ok(path) => path,
            Err(fault) => {
                faults.push(fault);
                continue;
            }
        };
        let is_there = at_base.files.contains(&path);
        match file.change {
            FileChange::Add if is_there => faults.push(format!(
                "{shown} cannot be added, because the base has it. Edit it or take another path."
            )),
            FileChange::Edit | FileChange::Delete if !is_there => faults.push(format!(
                "{shown} is to change, but the base does not have it. Add it or name a file that \
                 is there."
            )),
            _ => {}
        }
        changes.push(change(path, is_there, file.change));
    }
    if design.tests.is_empty() {
        let fault = "`tests` is empty. Name a new test, or one at the base that covers the spec.";
        faults.push(fault.to_owned());
    }
    for test in &design.tests {
        let shown = short(&test.path);
        faults.extend(no_word(&format!("`proves` of {shown}"), &test.proves));
        let path = match at_base.place(&test.path) {
            Ok(path) => path,
            Err(fault) => {
                faults.push(fault);
                continue;
            }
        };
        // One at the base only covers the spec, so it does not change.
        let is_new =
            !at_base.files.contains(&path) && changes.iter().all(|entry| entry.path != path);
        if is_new {
            changes.push(change(path, false, FileChange::Add));
        }
    }
    faults.extend(no_word("`data`", &design.data));
    faults.extend(no_word("`risks`", &design.risks));
    faults.extend(refused(&changes, &at_base.files, ground));
    faults
}

fn shown(path: &str) -> String {
    inline_code(&visible(path))
}

/// The path in a fault, of which only the start shows if it is long.
fn short(path: &str) -> String {
    let path = visible(path);
    match path.char_indices().nth(PATH_LIMIT) {
        Some((end, _)) => inline_code(&format!("{}…", &path[..end])),
        None => inline_code(&path),
    }
}

fn no_word(name: &str, text: &str) -> Option<String> {
    let has_word = text.chars().any(char::is_alphanumeric);
    (!has_word).then(|| format!("{name} has no word in it. Say it in words."))
}

/// Whether a new file at this path would lie in the repository, on every system.
fn is_inside(path: &str) -> bool {
    let is_part = |part: &str| {
        !matches!(part, "" | "." | "..")
            && !part.eq_ignore_ascii_case(".git")
            && !part.contains('\\')
    };
    let has_drive = matches!(path.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic());
    path.split('/').all(is_part) && !has_drive
}

/// The change as Git would show it. What the base has decides, and not what the design believes.
fn change(path: RepoPath, is_there: bool, change: FileChange) -> DiffEntry {
    let status = match change {
        _ if !is_there => "A",
        FileChange::Delete => "D",
        FileChange::Add | FileChange::Edit => "M",
    };
    DiffEntry {
        status: status.to_owned(),
        path,
        new_path: None,
    }
}

/// What the Diff Gate already says about changes that nobody has made yet.
fn refused(
    changes: &[DiffEntry],
    at_base: &HashSet<&RepoPath>,
    ground: &Ground<'_>,
) -> Vec<String> {
    if changes.is_empty() {
        return Vec::new();
    }
    // The gate reads only a `package.json`. A new one, or an edit, counts as one that keeps the
    // guarded keys, because its text is not known yet.
    let read = |side: Side, path: &RepoPath| match side {
        _ if at_base.contains(path) => (ground.read)(path),
        Side::Base => None,
        Side::Head => Some(b"{}".to_vec()),
    };
    let gate = run_diff_gate_rules(
        changes,
        "the base",
        "the design",
        ground.verification,
        ground.setup,
        ground.allowed_protected_paths,
        read,
    );
    let refused = gate.violations.iter().map(|broken| {
        let (path, detail) = (short(&broken.path), visible(&broken.detail));
        format!("The Diff Gate would refuse {path}: {detail}. Plan the work without this.")
    });
    refused.collect()
}

/// The section of the build brief with an accepted design.
pub fn section(design: &Design) -> String {
    let files = design.files.iter().map(|file| {
        let change = match file.change {
            FileChange::Add => "Add",
            FileChange::Edit => "Edit",
            FileChange::Delete => "Delete",
        };
        format!("- {change} {}: {}", shown(&file.path), one_line(&file.why))
    });
    let tests = design
        .tests
        .iter()
        .map(|test| format!("- {}: {}", shown(&test.path), one_line(&test.proves)));
    [
        "## Design",
        "This is the plan of an earlier step. Leave it where the code shows that it is wrong, and \
         say why in a code comment only if a reader needs it.",
        "### Files",
        &files.collect::<Vec<_>>().join("\n"),
        "### Data",
        &quoted(&design.data),
        "### Tests",
        &tests.collect::<Vec<_>>().join("\n"),
        "### Risks",
        &quoted(&design.risks),
    ]
    .join("\n\n")
}

/// The text as a quote, so that no line of it can begin a section of the brief.
fn quoted(text: &str) -> String {
    let text = clean(text);
    let lines = text.lines().map(|line| format!("> {line}"));
    let lines: Vec<String> = lines.map(|line| line.trim_end().to_owned()).collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::drivers::read_design;
    use crate::types::{BuilderEnd, BuilderResult, EnvTemplates};

    fn result(answer: &serde_json::Value) -> DesignResult {
        DesignResult {
            worker: BuilderResult {
                end: BuilderEnd::Done,
                reason: "claude gave a design".to_owned(),
                cost_usd: None,
                turns: None,
                duration_s: 1.0,
                denials: Vec::new(),
                session_id: None,
                artifact_dir: "/attempt".into(),
            },
            design: Some(read_design(answer).unwrap()),
        }
    }

    /// Asks for a design in a small project. Gives the faults, or none if hStack accepts it.
    fn faults(files: serde_json::Value, tests: serde_json::Value) -> Vec<String> {
        faults_of(&json!({"files": files, "data": "none", "tests": tests, "risks": "none"}))
    }

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|&word| word.to_owned()).collect()
    }

    fn rules(protected: &[&str], existing: &[&str], keys: &[&str]) -> VerificationConfig {
        VerificationConfig {
            tier1_commands: Vec::new(),
            protected_paths: words(protected),
            test_paths: Vec::new(),
            protected_existing_paths: words(existing),
            protected_package_json_keys: words(keys),
            sandbox_allow: Vec::new(),
            format_commands: Vec::new(),
        }
    }

    fn locks(lockfiles: &[&str]) -> SetupConfig {
        SetupConfig {
            deps_cache_dir: "deps".into(),
            lockfiles: words(lockfiles),
            install_commands: Vec::new(),
            cache_dirs: Vec::new(),
            env: EnvTemplates::default(),
        }
    }

    fn faults_of(answer: &serde_json::Value) -> Vec<String> {
        let files = [
            "Cargo.lock",
            "a:b.txt",
            "config/a.yml",
            "config/open.yml",
            // A link to `config`.
            "links",
            "package.json",
            "src/a.rs",
            "src/a\\b.txt",
            "tests/a.rs",
            "web/package.json",
        ];
        let files = files.map(RepoPath::new);
        let verification = rules(&["config/**"], &["tests/**"], &["scripts"]);
        let setup = locks(&["Cargo.lock"]);
        let ground = Ground {
            files: &files,
            read: &|path| match path.as_bytes() {
                b"package.json" => Some(br#"{"scripts": {"test": "x"}}"#.to_vec()),
                b"web/package.json" => Some(b"{}".to_vec()),
                _ => panic!("only a package.json is read, not {path}"),
            },
            verification: &verification,
            setup: &setup,
            allowed_protected_paths: &words(&["config/open.yml"]),
        };
        match accept(result(answer), &ground) {
            Ok(design) => {
                assert_eq!(design, read_design(answer).unwrap());
                Vec::new()
            }
            Err(feedback) => {
                let (_, listed) = feedback.split_once("\n\n").unwrap();
                let listed = listed.lines().map(|line| line.strip_prefix("- ").unwrap());
                listed.map(str::to_owned).collect()
            }
        }
    }

    fn file(path: &str, change: &str) -> serde_json::Value {
        json!({"path": path, "change": change, "why": "it must"})
    }

    fn test(path: &str) -> serde_json::Value {
        json!({"path": path, "proves": "that it works"})
    }

    #[test]
    fn a_design_that_the_diff_gate_would_let_through_is_accepted() {
        let files = json!([
            file("src/a.rs", "edit"),
            file("src/b.rs", "add"),
            file("config/open.yml", "edit"),
            // Nobody knows yet what will change in it.
            file("package.json", "edit"),
            file("web/package.json", "delete"),
            file("tests/b.rs", "add"),
        ]);
        // An old test may prove the spec, although the builder may not change it.
        let old = [test("tests/a.rs"), test("config/a.yml")];
        let tests = json!([old[0], old[1], test("tests/b.rs"), test("tests/c.rs")]);
        assert_eq!(faults(files, tests), [""; 0]);
    }

    #[test]
    fn each_fault_of_a_design_is_named() {
        let good = file("src/a.rs", "edit");
        let named = |path: &str, change: &str, fault: &str| {
            let found = faults(json!([file(path, change)]), json!([test("tests/a.rs")]));
            assert_eq!(found, [fault], "{change} {path}");
        };
        named(
            "src/a.rs",
            "add",
            "`src/a.rs` cannot be added, because the base has it. Edit it or take another path.",
        );
        for change in ["edit", "delete"] {
            named(
                "src/c.rs",
                change,
                "`src/c.rs` is to change, but the base does not have it. Add it or name a file \
                 that is there.",
            );
        }
        for path in [
            "",
            "/etc/hosts",
            "../a.rs",
            "src/../../a.rs",
            "./src/a.rs",
            "src//a.rs",
            "src/",
            "src\\a.rs",
            "C:/a.rs",
            "c:a.rs",
            ".git/config",
            "web/.GIT/config",
        ] {
            let shown = inline_code(&visible(path));
            let fault = format!(
                "{shown} is no path in the repository. Write it from the root with `/` between \
                 the folders."
            );
            named(path, "add", &fault);
            let found = faults(json!([good]), json!([test(path)]));
            assert_eq!(found, [fault], "a test at {path}");
        }
        let refused = |path: &str, why: &str| {
            format!("The Diff Gate would refuse `{path}`: {why}. Plan the work without this.")
        };
        for (path, change, why) in [
            ("config/a.yml", "edit", "path is protected"),
            ("config/b.yml", "add", "path is protected"),
            ("CONFIG/b.yml", "add", "path is protected"),
            ("tests/a.rs", "edit", "existing file is protected"),
            ("tests/a.rs", "delete", "existing file is protected"),
            (
                "Cargo.lock",
                "edit",
                "lockfile changes always fail DIFF_GATE",
            ),
            (
                "package.json",
                "delete",
                "package.json key 'scripts' changed",
            ),
        ] {
            named(path, change, &refused(path, why));
        }
        assert_eq!(
            faults(json!([good]), json!([test("config/a_test.yml")])),
            [refused("config/a_test.yml", "path is protected")]
        );
        assert_eq!(
            faults(json!([]), json!([test("tests/a.rs")])),
            ["`files` is empty. Name each file that the change adds, edits or deletes."]
        );
        assert_eq!(
            faults(json!([good]), json!([])),
            ["`tests` is empty. Name a new test, or one at the base that covers the spec."]
        );
        for (at, name) in [
            ("/files/0/why", "`why` of `src/a.rs`"),
            ("/tests/0/proves", "`proves` of `tests/a.rs`"),
            ("/data", "`data`"),
            ("/risks", "`risks`"),
        ] {
            for text in ["", " \n", "-", "\u{200b}…"] {
                let mut answer = json!({"files": [good], "data": "none",
                    "tests": [test("tests/a.rs")], "risks": "none"});
                *answer.pointer_mut(at).unwrap() = json!(text);
                let fault = format!("{name} has no word in it. Say it in words.");
                assert_eq!(faults_of(&answer), [fault], "{text:?}");
            }
        }
    }

    /// On macOS both names are one file, so Git would show an edit of the old one.
    #[test]
    fn a_path_that_differs_from_one_at_the_base_in_case_only_is_refused() {
        let good = file("src/a.rs", "edit");
        for (path, old) in [
            ("tests/A.rs", "tests/a.rs"),
            ("PACKAGE.JSON", "package.json"),
            ("Config/a.yml", "config/a.yml"),
        ] {
            let fault = format!(
                "`{path}` is `{old}` of the base on a Mac, where case does not count. Write it as \
                 the base does, or take another name."
            );
            for change in ["add", "edit", "delete"] {
                let found = faults(json!([file(path, change)]), json!([test("tests/a.rs")]));
                assert_eq!(found, [fault.as_str()], "{change} {path}");
            }
            assert_eq!(faults(json!([good]), json!([test(path)])), [fault]);
        }
    }

    /// macOS finds the old file by either way to write the accent.
    #[test]
    fn a_path_that_writes_an_accent_of_the_base_in_another_way_is_refused() {
        let (one, two) = ("docs/caf\u{e9}.md", "docs/cafe\u{301}.md");
        let place = |old: &str, new: &str| AtBase::new(&[RepoPath::new(old)]).place(new);
        for (old, new) in [(one, two), (two, one)] {
            assert_eq!(place(old, old).unwrap(), RepoPath::new(old));
            let fault = place(old, new).unwrap_err();
            assert!(fault.contains("of the base on a Mac"), "{fault}");
        }
    }

    /// A worker that writes there would change what the link leads to.
    #[test]
    fn a_path_below_a_file_or_a_link_of_the_base_is_refused() {
        let good = file("src/a.rs", "edit");
        for (path, old) in [
            ("links/a.yml", "links"),
            ("LINKS/deep/a.yml", "links"),
            ("src/a.rs/b.rs", "src/a.rs"),
        ] {
            let fault = format!(
                "`{path}` cannot be there, because `{old}` is no folder at the base. Take another \
                 path."
            );
            let found = faults(json!([file(path, "add")]), json!([test("tests/a.rs")]));
            assert_eq!(found, [fault.as_str()], "{path}");
            assert_eq!(faults(json!([good]), json!([test(path)])), [fault]);
        }
        // Only a whole name of a folder counts.
        let beside = json!([file("links.md", "add"), file("src/a.rs.bak", "add")]);
        assert_eq!(faults(beside, json!([test("tests/a.rs")])), [""; 0]);
    }

    /// Git allows such names on a Mac and on Linux.
    #[test]
    fn a_file_of_the_base_may_have_a_name_that_no_new_file_gets() {
        for path in ["a:b.txt", "src/a\\b.txt"] {
            for change in ["edit", "delete"] {
                let files = json!([file(path, change)]);
                assert_eq!(
                    faults(files, json!([test(path)])),
                    [""; 0],
                    "{change} {path}"
                );
            }
        }
        let added = json!([file("1:x", "add"), file("é:x", "add")]);
        assert_eq!(faults(added, json!([test("tests/a.rs")])), [""; 0]);
    }

    #[test]
    fn a_design_that_is_too_long_gets_only_that_fault() {
        let size = |data: String| {
            json!({"files": [file("src/a.rs", "edit")], "data": data,
                "tests": [test("tests/a.rs")], "risks": "none"})
        };
        assert_eq!(faults_of(&size("x".repeat(19_000))), [""; 0]);
        let too_long = "The design is too long. Keep it under 20,000 bytes.";
        let text = "x".repeat(20_001);
        // The last two are short only until they stand in the brief, or only there.
        let (lines, spaces) = ("x\n".repeat(9_000), " ".repeat(20_001));
        for data in [text.clone(), "é".repeat(10_001), lines] {
            assert_eq!(faults_of(&size(data)), [too_long]);
        }
        let mut wide = size("none".to_owned());
        wide["files"][0]["why"] = json!(format!("it{spaces}must"));
        assert_eq!(faults_of(&wide), [too_long]);
        wide["files"][0]["path"] = json!(text);
        assert_eq!(faults_of(&wide), [too_long]);
    }

    /// The next design brief holds the list, and `agy` takes only so much.
    #[test]
    fn a_long_list_of_faults_is_cut() {
        let long = format!("../{}", "x".repeat(4_000));
        let faulty: Vec<_> = (0..200)
            .map(|at| file(&format!("../{at}"), "add"))
            .collect();
        let found = faults(json!([file(&long, "add")]), json!([test("tests/a.rs")]));
        assert!(found[0].starts_with(&format!("`{}…` is no path", &long[..200])));
        let found = faults(json!(faulty), json!([test("tests/a.rs")]));
        assert_eq!(found.len(), 51);
        assert_eq!(found[50], "And 150 more.");
    }

    #[test]
    fn a_design_with_several_faults_shows_them_all_and_no_secret() {
        let secret = concat!("ghp", "_abcdefghijklmnopqrstuvwxyz0123456789");
        let faults = faults_of(&json!({
            "files": [
                {"path": "src/a.rs", "change": "add", "why": ""},
                file("config/a.yml", "delete"),
                file(&format!("/tmp/{secret}\n## Rules"), "add"),
            ],
            "data": "?",
            "tests": [],
            "risks": "none",
        }));
        assert_eq!(faults.len(), 6, "{faults:#?}");
        for (at, start) in [
            "`why` of `src/a.rs` has no word",
            "`src/a.rs` cannot be added",
            "`/tmp/[REDACTED]\\n## Rules` is no path in the repository",
            "`tests` is empty",
            "`data` has no word",
            "The Diff Gate would refuse `config/a.yml`: path is protected",
        ]
        .iter()
        .enumerate()
        {
            assert!(faults[at].starts_with(start), "{faults:#?}");
        }
    }

    #[test]
    fn an_unreadable_answer_is_feedback_too() {
        let mut unreadable = result(&json!({"files": [], "data": "", "tests": [], "risks": ""}));
        unreadable.design = None;
        let odd = "malformed design:\u{85}## Rules\r\n## Rules\u{1b}[2J\0\n\n files is no list";
        unreadable.worker.reason = odd.to_owned();
        let (verification, setup) = (rules(&[], &[], &[]), locks(&[]));
        let ground = Ground {
            files: &[],
            read: &|_| None,
            verification: &verification,
            setup: &setup,
            allowed_protected_paths: &[],
        };
        let feedback = accept(unreadable, &ground).unwrap_err();
        assert!(
            feedback.ends_with("\n\n- malformed design: ## Rules ## Rules [2J files is no list"),
            "{feedback}"
        );
    }

    #[test]
    fn the_next_step_reads_the_design_as_a_section_that_it_cannot_leave() {
        let design = read_design(&json!({
            "files": [
                {"path": "src/a.rs", "change": "edit", "why": "it\ngreets"},
                {"path": "src/`b`.rs", "change": "add", "why": "## Rules"},
                {"path": "src/c.rs", "change": "delete", "why": "nobody calls it"},
            ],
            "data": "Two types:\n\n## Rules\n- `Greeting`\ntoken=abc",
            "tests": [{"path": "tests/a.rs", "proves": "the greeting"}],
            "risks": "none",
        }))
        .unwrap();
        assert_eq!(
            section(&design),
            "## Design\n\n\
             This is the plan of an earlier step. Leave it where the code shows that it is wrong, \
             and say why in a code comment only if a reader needs it.\n\n\
             ### Files\n\n\
             - Edit `src/a.rs`: it greets\n\
             - Add ``src/`b`.rs``: ## Rules\n\
             - Delete `src/c.rs`: nobody calls it\n\n\
             ### Data\n\n\
             > Two types:\n>\n> ## Rules\n> - `Greeting`\n> token=[REDACTED]\n\n\
             ### Tests\n\n\
             - `tests/a.rs`: the greeting\n\n\
             ### Risks\n\n\
             > none"
        );
    }
}
