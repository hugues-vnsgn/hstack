//! The hStack rules that a worker gets with its brief.
//!
//! The texts are the skills of `plugin/skills` as they were when this program was built, so a
//! worker needs no plugin.

use sha2::{Digest as _, Sha256};

use crate::config::hex_bytes;
use crate::types::{Language, Playbook, RepoPath, Step};

/// The sections of a skill that only a chat with the plugin can follow.
const CHAT_SECTIONS: [&str; 2] = ["Host invocation contract", "References"];

/// The folders whose files are not the project's own work.
const FOREIGN_FOLDERS: [&str; 5] = ["node_modules", "vendor", "third_party", "dist", "build"];

/// One skill of `plugin/skills`.
#[derive(Debug, PartialEq, Eq)]
struct Skill {
    name: &'static str,
    source: &'static str,
    /// Where a passage begins that sends the reader to files which a worker does not have. It ends
    /// with its paragraph.
    pointers: &'static [&'static str],
}

macro_rules! principles {
    ($($id:ident = $name:literal,)+) => {
        $(
            const $id: &Skill = &Skill {
                name: $name,
                source: include_str!(concat!(
                    "../../../plugin/skills/principle-", $name, "/SKILL.md"
                )),
                pointers: &[],
            };
        )+

        const PRINCIPLES: &[&Skill] = &[$($id,)+];
    };
}

principles! {
    BOUNDARY_DISCIPLINE = "boundary-discipline",
    FIX_ROOT_CAUSES = "fix-root-causes",
    FOUNDATIONAL_THINKING = "foundational-thinking",
    LAZINESS_PROTOCOL = "laziness-protocol",
    MAKE_OPERATIONS_IDEMPOTENT = "make-operations-idempotent",
    MINIMIZE_READER_LOAD = "minimize-reader-load",
    MODEL_THE_DOMAIN = "model-the-domain",
    REDESIGN_FROM_FIRST_PRINCIPLES = "redesign-from-first-principles",
    SUBTRACT_BEFORE_YOU_ADD = "subtract-before-you-add",
    TEST_BEHAVIOR = "test-behavior-not-implementation",
    TYPE_SYSTEM_DISCIPLINE = "type-system-discipline",
}

macro_rules! language {
    ($name:literal, $pointers:expr) => {
        &Skill {
            name: $name,
            source: include_str!(concat!(
                "../../../plugin/skills/",
                $name,
                "-best-practices/SKILL.md"
            )),
            pointers: &$pointers,
        }
    };
}

const RUST: &Skill = language!("rust", []);
const TYPESCRIPT: &Skill = language!("typescript", ["Examples: `references/"]);
const KOTLIN: &Skill = language!(
    "kotlin",
    [
        "Load only the applicable references.",
        "- Android lifecycle or Android Compose UI requires",
        "Common Kotlin without UI requires no Compose reference.",
    ]
);
const SWIFT: &Skill = language!(
    "swift",
    [
        "Load only the references the affected declarations require.",
        "- SwiftUI state, navigation or task lifetime requires",
    ]
);
const SQL: &Skill = language!(
    "sql",
    [
        "Then read that engine's\nreference:",
        "Writing a query, a migration or a write path: read",
    ]
);

const fn skill_of(language: Language) -> &'static Skill {
    match language {
        Language::Rust => RUST,
        Language::TypeScript => TYPESCRIPT,
        Language::Kotlin => KOTLIN,
        Language::Swift => SWIFT,
        Language::Sql => SQL,
    }
}

/// The principles for the first step of a playbook, and those for its last one, [`Step::Build`].
const fn principles_of(playbook: Playbook) -> [&'static [&'static Skill]; 2] {
    match playbook {
        Playbook::Feature => [
            &[
                FOUNDATIONAL_THINKING,
                MODEL_THE_DOMAIN,
                BOUNDARY_DISCIPLINE,
                TYPE_SYSTEM_DISCIPLINE,
                REDESIGN_FROM_FIRST_PRINCIPLES,
                LAZINESS_PROTOCOL,
            ],
            &[
                LAZINESS_PROTOCOL,
                BOUNDARY_DISCIPLINE,
                TYPE_SYSTEM_DISCIPLINE,
                MINIMIZE_READER_LOAD,
                MAKE_OPERATIONS_IDEMPOTENT,
                TEST_BEHAVIOR,
            ],
        ],
        Playbook::BugFix => [
            &[TEST_BEHAVIOR, FIX_ROOT_CAUSES],
            &[
                FIX_ROOT_CAUSES,
                LAZINESS_PROTOCOL,
                BOUNDARY_DISCIPLINE,
                MINIMIZE_READER_LOAD,
            ],
        ],
        Playbook::Refactoring => [
            &[TEST_BEHAVIOR],
            &[
                SUBTRACT_BEFORE_YOU_ADD,
                MINIMIZE_READER_LOAD,
                LAZINESS_PROTOCOL,
                MODEL_THE_DOMAIN,
                TYPE_SYSTEM_DISCIPLINE,
            ],
        ],
    }
}

/// The rules in one brief.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    principles: Vec<&'static Skill>,
    languages: Vec<Language>,
}

impl Rules {
    /// The rules for a builder. Each step but [`Step::Build`] counts as the first of the playbook.
    pub fn for_step(playbook: Playbook, step: Step, languages: &[Language]) -> Self {
        let [first, build] = principles_of(playbook);
        let principles = match step {
            Step::Design | Step::Test => first,
            Step::Build => build,
        };
        Self {
            principles: principles.to_vec(),
            languages: languages.to_vec(),
        }
    }

    /// The rules for a verifier, which are those of both steps.
    pub fn for_review(playbook: Playbook, languages: &[Language]) -> Self {
        let mut principles: Vec<&'static Skill> = Vec::new();
        for skill in principles_of(playbook).concat() {
            if !principles.contains(&skill) {
                principles.push(skill);
            }
        }
        Self {
            principles,
            languages: languages.to_vec(),
        }
    }

    /// The section of the brief, with its heading.
    pub fn text(&self) -> String {
        let intro = format!(
            "These rules come from hStack {}. The project's `AGENTS.md` and `CLAUDE.md` win where \
             they disagree, and the spec wins over both. You have no shell. Where a rule tells you \
             to run a command, the Control Plane runs the checks for you.",
            env!("CARGO_PKG_VERSION")
        );
        let mut parts = vec!["## hStack rules".to_owned(), intro];
        let languages = self.languages.iter().copied().map(skill_of);
        for skill in self.principles.iter().copied().chain(languages) {
            parts.push(format!("### {}", skill.name));
            parts.push(skill.shown());
        }
        parts.join("\n\n")
    }

    /// Whether this is the name of one of these rules, such as `boundary-discipline` or
    /// `rust: errors`.
    pub fn has(&self, name: &str) -> bool {
        self.names().any(|known| known == name)
    }

    /// The name of each of these rules, as [`Rules::has`] knows it.
    pub fn names(&self) -> impl Iterator<Item = String> {
        let principles = self.principles.iter().map(|skill| skill.name.to_owned());
        principles.chain(
            self.languages
                .iter()
                .copied()
                .flat_map(|language| skill_of(language).rows()),
        )
    }
}

/// The name of every rule that a brief can have.
pub fn names() -> Vec<String> {
    let all = Rules {
        principles: PRINCIPLES.to_vec(),
        languages: Language::ALL.to_vec(),
    };
    all.names().collect()
}

/// The SHA-256 of all embedded texts, first the principles and then the languages.
pub fn checksum() -> String {
    let languages = Language::ALL.iter().copied().map(skill_of);
    let mut hash = Sha256::new();
    for skill in PRINCIPLES.iter().copied().chain(languages) {
        hash.update(unix(skill.source));
    }
    hex_bytes(&hash.finalize())
}

/// The text with the line ends of Unix. Git for Windows may have given the file others.
fn unix(source: &str) -> String {
    source.replace("\r\n", "\n")
}

impl Skill {
    /// The name of each rule in its table, which is the first cell of a row.
    fn rows(&self) -> Vec<String> {
        let table = self
            .source
            .lines()
            .filter_map(|line| line.strip_prefix('|'));
        let rows = table.skip(2);
        let cells = rows.filter_map(|row| row.split('|').next());
        cells
            .map(|cell| {
                let row = cell.trim().replace('`', "").to_lowercase();
                format!("{}: {row}", self.name)
            })
            .collect()
    }

    /// What a worker sees of it. Its headings go below the one that the brief gives it.
    fn shown(&self) -> String {
        let text = unix(self.source);
        let front_matter = text
            .strip_prefix("---\n")
            .and_then(|rest| rest.split_once("\n---\n"));
        let body = front_matter.map_or(text.as_str(), |(_, body)| body);
        let mut kept = String::new();
        let mut is_for_chats = false;
        for line in body.lines() {
            if let Some(title) = line.strip_prefix("## ").or(line.strip_prefix("# ")) {
                is_for_chats = CHAT_SECTIONS.contains(&title);
            }
            if is_for_chats {
                continue;
            }
            if line.starts_with('#') {
                kept.push_str("###");
            }
            kept.push_str(line);
            kept.push('\n');
        }
        let paragraphs = kept.split("\n\n").map(|paragraph| {
            let pointer = self
                .pointers
                .iter()
                .find_map(|pointer| paragraph.find(pointer));
            paragraph[..pointer.unwrap_or(paragraph.len())]
                .trim_start_matches('\n')
                .trim_end()
        });
        let paragraphs: Vec<&str> = paragraphs.filter(|text| !text.is_empty()).collect();
        paragraphs.join("\n\n")
    }
}

/// The languages of a project with these files.
///
/// One counts if it has at least a tenth of all files in a language that hStack knows. One file is
/// enough for SQL, because a project has few of them.
pub fn languages_of(files: &[RepoPath]) -> Vec<Language> {
    let own: Vec<&[u8]> = files
        .iter()
        .map(RepoPath::as_bytes)
        .filter(|path| !is_foreign(path))
        .collect();
    let count = |&language: &Language| {
        let is_in = |path: &&&[u8]| endings(language).iter().any(|end| path.ends_with(end));
        own.iter().filter(is_in).count()
    };
    let counts: Vec<(Language, usize)> = Language::ALL.iter().map(|l| (*l, count(l))).collect();
    let all: usize = counts.iter().map(|(_, count)| count).sum();
    counts
        .into_iter()
        .filter(|&(language, count)| count > 0 && (language == Language::Sql || count * 10 >= all))
        .map(|(language, _)| language)
        .collect()
}

const fn endings(language: Language) -> &'static [&'static [u8]] {
    match language {
        Language::Rust => &[b".rs"],
        Language::TypeScript => &[b".ts", b".tsx", b".mts", b".cts"],
        Language::Kotlin => &[b".kt", b".kts"],
        Language::Swift => &[b".swift"],
        Language::Sql => &[b".sql"],
    }
}

/// Whether a folder on the way to this file holds the work of others.
fn is_foreign(path: &[u8]) -> bool {
    let mut names = path.split(|&byte| byte == b'/');
    names.next_back();
    names.any(|name| FOREIGN_FOLDERS.iter().any(|known| known.as_bytes() == name))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs;
    use std::path::Path;

    use super::*;

    fn text_of(playbook: Playbook, step: Step, languages: &[Language]) -> String {
        Rules::for_step(playbook, step, languages).text()
    }

    fn whole_text() -> String {
        let all = Rules {
            principles: PRINCIPLES.to_vec(),
            languages: Language::ALL.to_vec(),
        };
        all.text()
    }

    /// The parts of a section, by their headings.
    fn parts(text: &str) -> Vec<&str> {
        text.lines()
            .filter_map(|line| line.strip_prefix("### "))
            .collect()
    }

    #[test]
    fn a_worker_reads_each_skill_from_its_first_words_to_its_last() {
        let text = whole_text();
        for sentence in [
            "Get the data shape right before writing logic.",
            "Keep commits small and single-purpose.",
            "Encode the domain in a data structure instead of scattering it across conditionals.",
            "a second boolean that must stay in sync with the first.",
            "Validate, narrow types, and handle errors where data crosses a system boundary",
            "Can this be a pure function the shell just calls? If yes, extract it.",
            "Make the compiler reject impossible states",
            "- **Derive types from authoritative schemas.**",
            "When integrating a change, don't bolt it onto the existing design.",
            "preserving option value when integrating changes into an existing design.",
            "- **Consolidate decisions.** Do not repeat the same choice in several places.",
            "Fewer lines beat \"elegant\" boilerplate.",
            "Reader load is the work a reader must do to understand code.",
            "If not, cut layers or cut state.",
            "Design every state-changing operation to converge to the correct state",
            "If the answer depends on what was left behind, add a reconciliation step.",
            "A test is a claim about what users of the code can observe through its interface",
            "Assert the error type that callers branch on, not the message.",
            "Fix the fault, not the place where it surfaced.",
            "propose the cheap, always-on signal that would have shown it at first look.",
            "When evolving a system, remove complexity first, then build.",
            "delete it rather than leaving a stub",
            // Rust
            "Before you write Rust, read the crate's and the workspace's `Cargo.toml`",
            "else a table of edge cases.",
            // TypeScript
            "Apply the **type-system-discipline** principle skill first.",
            "No `console.log` in shipped code. |",
            // Kotlin
            "Read this body before Kotlin source or scripts.",
            "experimental annotations against the consumer's dependency versions.",
            // Swift
            "Read this body before Swift source.",
            "against the actual Swift version and enabled features before applying them.",
            "native proof and consumer verification recipe.",
            // SQL
            "**Safety line.** Never run schema or data changes against a shared",
            "compose or CI service images and existing migrations.\n\n",
            "1. Model the domain: entities, relations, cardinality.",
            "Follow the project's own config first.",
        ] {
            assert!(text.contains(sentence), "{sentence}");
        }
    }

    #[test]
    fn a_worker_reads_nothing_that_needs_the_plugin() {
        let text = whole_text();
        for words in [
            "host contract",
            "Host invocation",
            "disable-model-invocation",
            "description:",
            "references/",
            "SKILL.md",
            "Load only the",
            "Combine them when",
            "Compose reference",
            "patterns](",
            "when an ORM writes the SQL",
        ] {
            assert!(!text.contains(words), "{words}");
        }
        for (at, _) in text.match_indices("](") {
            let target = &text[at + 2..];
            assert!(target.starts_with("https://"), "{target:.60}");
        }
        assert!(!text.contains("\n\n\n"));
    }

    /// A passage whose words have changed in the skill would come back into the text.
    #[test]
    fn each_passage_that_is_left_out_is_still_in_its_skill() {
        for skill in Language::ALL.iter().copied().map(skill_of) {
            for pointer in skill.pointers {
                assert_eq!(unix(skill.source).matches(pointer).count(), 1, "{pointer}");
            }
        }
    }

    #[test]
    fn a_section_says_who_wins_and_has_one_part_for_each_skill() {
        let text = text_of(
            Playbook::BugFix,
            Step::Test,
            &[Language::Rust, Language::Sql],
        );
        let opening = format!(
            "## hStack rules\n\nThese rules come from hStack {}. The project's `AGENTS.md` and \
             `CLAUDE.md` win where they disagree, and the spec wins over both. You have no shell. \
             Where a rule tells you to run a command, the Control Plane runs the checks for \
             you.\n\n### test-behavior-not-implementation\n\n",
            env!("CARGO_PKG_VERSION")
        );
        assert!(text.starts_with(&opening), "{text:.500}");
        assert_eq!(
            parts(&text),
            [
                "test-behavior-not-implementation",
                "fix-root-causes",
                "rust",
                "sql"
            ]
        );
        // A heading of a skill may not end the section or a part of it.
        let sections = text.lines().filter(|line| line.starts_with("## "));
        assert_eq!(sections.count(), 1);
        assert!(text.contains("\n#### Rust best practices\n"));
        assert!(text.contains("\n##### Gates\n"));
    }

    #[test]
    fn a_review_has_the_rules_of_both_steps_once() {
        for &playbook in Playbook::ALL {
            let review = Rules::for_review(playbook, &[Language::Swift]);
            let text = review.text();
            let shown = parts(&text);
            let mut expected = HashSet::new();
            for step in [playbook.first_step(), Step::Build] {
                let step = text_of(playbook, step, &[Language::Swift]);
                expected.extend(parts(&step).into_iter().map(str::to_owned));
            }
            assert_eq!(shown.len(), expected.len(), "{playbook}");
            for name in shown {
                assert!(expected.contains(name), "{playbook}: {name}");
            }
        }
        let review = Rules::for_review(Playbook::Feature, &[]);
        assert_eq!(parts(&review.text()).len(), 9);
    }

    #[test]
    fn a_brief_knows_the_names_of_its_own_rules_only() {
        let rules = Rules::for_step(Playbook::Feature, Step::Build, Language::ALL);
        for name in [
            "boundary-discipline",
            "rust: types do the work",
            "rust: speed",
            "typescript: discriminated unions",
            "typescript: unknown over any",
            "typescript: no as casts",
            "typescript: structured telemetry",
            "kotlin: contracts",
            "kotlin: tests",
            "swift: api",
            "swift: tests",
            "sql: sets",
            "sql: n+1",
            "sql: columns",
        ] {
            assert!(rules.has(name), "{name}");
        }
        for name in [
            "",
            "fix-root-causes",
            "principle-boundary-discipline",
            "rust",
            "errors",
            "Rust: errors",
            "rust: ",
            "rust: rule",
            "rust: ------",
            "kotlin: decision",
            "sql: ---",
            "typescript: `unknown` over `any`",
        ] {
            assert!(!rules.has(name), "{name}");
        }
        let rust = Rules::for_review(Playbook::BugFix, &[Language::Rust]);
        assert!(rust.has("rust: errors") && rust.has("fix-root-causes"));
        assert!(!rust.has("sql: sets") && !rust.has("model-the-domain"));
    }

    #[test]
    fn no_two_rules_share_a_name() {
        let names = names();
        let distinct: HashSet<&String> = names.iter().collect();
        assert_eq!(distinct.len(), names.len());
        for language in Language::ALL {
            let prefix = format!("{language}: ");
            assert!(names.iter().any(|name| name.starts_with(&prefix)));
        }
        for &playbook in Playbook::ALL {
            let review = Rules::for_review(playbook, Language::ALL);
            for name in review.names() {
                assert!(names.contains(&name), "{name}");
            }
        }
    }

    #[test]
    fn the_checksum_is_that_of_the_files_with_unix_line_ends() {
        let skills = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugin/skills");
        let mut all = String::new();
        for folder in [
            "principle-boundary-discipline",
            "principle-fix-root-causes",
            "principle-foundational-thinking",
            "principle-laziness-protocol",
            "principle-make-operations-idempotent",
            "principle-minimize-reader-load",
            "principle-model-the-domain",
            "principle-redesign-from-first-principles",
            "principle-subtract-before-you-add",
            "principle-test-behavior-not-implementation",
            "principle-type-system-discipline",
            "rust-best-practices",
            "typescript-best-practices",
            "kotlin-best-practices",
            "swift-best-practices",
            "sql-best-practices",
        ] {
            let text = fs::read_to_string(skills.join(folder).join("SKILL.md")).unwrap();
            all.push_str(&text.replace("\r\n", "\n"));
        }
        assert_eq!(checksum(), hex_bytes(&Sha256::digest(all)));
    }

    /// Git for Windows can give the files such line ends.
    #[test]
    fn a_skill_with_windows_line_ends_reads_the_same() {
        let windows: &'static str = unix(SQL.source).replace('\n', "\r\n").leak();
        let skill = Skill {
            source: windows,
            ..*SQL
        };
        assert_eq!(skill.shown(), SQL.shown());
        assert_eq!(skill.rows(), SQL.rows());
    }

    fn languages(files: &[(&str, usize)]) -> Vec<Language> {
        let files: Vec<RepoPath> = files
            .iter()
            .flat_map(|&(path, count)| std::iter::repeat_n(RepoPath::new(path), count))
            .collect();
        languages_of(&files)
    }

    #[test]
    fn a_language_counts_from_a_tenth_of_the_files_on() {
        use Language::{Kotlin, Rust, Sql, Swift, TypeScript};

        assert_eq!(languages(&[]), []);
        assert_eq!(
            languages(&[("README.md", 5), ("rs", 1), ("a.rs.txt", 1)]),
            []
        );
        assert_eq!(languages(&[("a.rs", 9), ("b.ts", 1)]), [Rust, TypeScript]);
        assert_eq!(languages(&[("a.rs", 10), ("b.ts", 1)]), [Rust]);
        // Files without rules do not make a language smaller, and those with SQL do.
        assert_eq!(
            languages(&[("a.rs", 9), ("b.ts", 1), ("c.py", 90)]),
            [Rust, TypeScript]
        );
        assert_eq!(
            languages(&[("a.rs", 9), ("b.ts", 1), ("c.sql", 1)]),
            [Rust, Sql]
        );
        assert_eq!(languages(&[("a.rs", 500), ("db/1.sql", 1)]), [Rust, Sql]);
        assert_eq!(
            languages(&[("a.tsx", 1), ("a.mts", 1), ("a.cts", 1), ("b.swift", 1)]),
            [TypeScript, Swift]
        );
        assert_eq!(languages(&[("build.gradle.kts", 1), ("A.kt", 1)]), [Kotlin]);
    }

    #[test]
    fn the_files_of_others_do_not_count() {
        for folder in ["node_modules", "vendor", "third_party", "dist", "build"] {
            let files = [
                (format!("{folder}/a.ts"), 50),
                (format!("app/{folder}/deep/a.sql"), 50),
                (format!("src/{folder}.rs"), 1),
                (format!("my-{folder}/a.rs"), 1),
            ];
            let files = files
                .each_ref()
                .map(|(path, count)| (path.as_str(), *count));
            assert_eq!(languages(&files), [Language::Rust], "{folder}");
        }
    }
}
