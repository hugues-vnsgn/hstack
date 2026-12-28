//! The pages below `plugin/` may name only commands, flags, states and keys that the program has.
//!
//! The name lists come from the built program's clap help, `RunState`, and the keys that the config
//! reader knows. See `tests/test_plugin_drift.py` in 0.3.1.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use hstack_factory::config::{
    BUDGETS_KEYS, DRIVERS_KEYS, DRIVERS_OPTIONAL_KEYS, HOLDOUT_KEYS, INTAKE_KEYS,
    OPTIONAL_TOP_KEYS, SETUP_KEYS, SETUP_OPTIONAL_KEYS, SPEC_KEYS, TOP_KEYS, VERIFICATION_KEYS,
    VERIFICATION_OPTIONAL_KEYS,
};
use hstack_factory::pystr;
use hstack_factory::types::RunState;
use pcre2::bytes::{Regex, RegexBuilder};

const SPACE: &str = concat!(
    r"\x{9}-\x{d}\x{1c}-\x{20}\x{85}\x{a0}\x{1680}\x{2000}-\x{200a}\x{2028}\x{2029}",
    r"\x{202f}\x{205f}\x{3000}"
);
const WORD: &str = r"\p{L}\p{N}_";

fn regex(pattern: &str) -> Regex {
    RegexBuilder::new()
        .utf(true)
        .ucp(true)
        .build(pattern)
        .unwrap_or_else(|error| panic!("pattern {pattern:?}: {error}"))
}

fn full_regex(pattern: &str) -> Regex {
    regex(&format!(r"\A(?:{pattern})\z"))
}

fn utf8(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Finding {
    path: String,
    line: usize,
    kind: &'static str,
    name: String,
}

impl std::fmt::Display for Finding {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "{}:{}: unknown {} {}",
            self.path,
            self.line,
            self.kind,
            pystr::repr(&self.name)
        )
    }
}

#[derive(Debug)]
struct Code {
    line: usize,
    text: String,
    lang: Option<String>,
    in_factory_run: bool,
}

#[derive(Debug, Default)]
struct Parser {
    /// The long option names that this parser knows, and whether each takes a value.
    options: BTreeMap<String, bool>,
    subcommands: BTreeMap<String, Parser>,
}

fn help(args: &[&str]) -> String {
    let done = Command::new(env!("CARGO_BIN_EXE_hstack"))
        .args(args)
        .arg("--help")
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&done.stderr)
    );
    String::from_utf8(done.stdout).unwrap()
}

fn parse_help(said: &str) -> (BTreeMap<String, bool>, Vec<String>) {
    let mut options = BTreeMap::new();
    let mut commands = Vec::new();
    let mut section = "";
    for line in said.lines() {
        match line {
            "Commands:" => {
                section = "commands";
                continue;
            }
            "Options:" => {
                section = "options";
                continue;
            }
            "Arguments:" => {
                section = "arguments";
                continue;
            }
            _ => {}
        }
        if line.is_empty() {
            section = "";
            continue;
        }
        match section {
            "commands" => {
                if let Some(rest) = line.strip_prefix("  ")
                    && !rest.starts_with(' ')
                {
                    let name = rest.split_whitespace().next().unwrap_or_default();
                    if !name.is_empty() && name != "help" {
                        commands.push(name.to_owned());
                    }
                }
            }
            "options" => {
                let words: Vec<&str> = line.split_whitespace().collect();
                let mut at = 0;
                while at < words.len() {
                    let word = words[at];
                    if let Some(flag) = word.strip_prefix("--") {
                        let flag = flag.trim_end_matches(',');
                        if flag.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
                            && flag
                                .bytes()
                                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                        {
                            let takes_value = words
                                .get(at + 1)
                                .is_some_and(|next| next.starts_with('<') || next.starts_with('['));
                            options.insert(format!("--{flag}"), takes_value);
                            if takes_value {
                                at += 1;
                            }
                        }
                    }
                    at += 1;
                }
            }
            _ => {}
        }
    }
    (options, commands)
}

fn build_parser(path: &[String]) -> Parser {
    let args: Vec<&str> = path.iter().map(String::as_str).collect();
    let said = help(&args);
    let (options, commands) = parse_help(&said);
    let mut parser = Parser {
        options,
        subcommands: BTreeMap::new(),
    };
    for command in commands {
        let mut child = path.to_vec();
        child.push(command.clone());
        parser.subcommands.insert(command, build_parser(&child));
    }
    parser
}

#[derive(Debug, Clone)]
enum SchemaNode {
    Scalar,
    Table(Schema),
}

type Schema = BTreeMap<String, SchemaNode>;

fn scalar_keys(keys: &[&str]) -> Schema {
    keys.iter()
        .map(|key| ((*key).to_owned(), SchemaNode::Scalar))
        .collect()
}

fn table_of(lists: &[&[&str]]) -> SchemaNode {
    let mut table = Schema::new();
    for list in lists {
        for key in *list {
            table.insert((*key).to_owned(), SchemaNode::Scalar);
        }
    }
    SchemaNode::Table(table)
}

fn repo_schema() -> Schema {
    let mut schema = scalar_keys(TOP_KEYS);
    schema.extend(scalar_keys(OPTIONAL_TOP_KEYS));
    schema.insert(
        "drivers".to_owned(),
        table_of(&[DRIVERS_KEYS, DRIVERS_OPTIONAL_KEYS]),
    );
    schema.insert("budgets".to_owned(), table_of(&[BUDGETS_KEYS]));
    schema.insert(
        "setup".to_owned(),
        table_of(&[SETUP_KEYS, SETUP_OPTIONAL_KEYS]),
    );
    schema.insert(
        "verification".to_owned(),
        table_of(&[VERIFICATION_KEYS, VERIFICATION_OPTIONAL_KEYS]),
    );
    schema.insert("intake".to_owned(), table_of(&[INTAKE_KEYS]));
    schema
}

fn unknown(data: &toml::Table, schema: &Schema, prefix: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (key, value) in data {
        match schema.get(key) {
            None => found.push(format!("{prefix}{key}")),
            Some(SchemaNode::Table(table)) => {
                if let toml::Value::Table(inner) = value {
                    found.extend(unknown(inner, table, &format!("{prefix}{key}.")));
                }
            }
            Some(SchemaNode::Scalar) => {}
        }
    }
    found
}

fn config_keys(block: &str) -> Vec<String> {
    let data = match block.parse::<toml::Table>() {
        Ok(data) => data,
        Err(error) => return vec![format!("invalid TOML: {}", error.message())],
    };
    let repo = unknown(&data, &repo_schema(), "");
    let holdout = unknown(&data, &scalar_keys(HOLDOUT_KEYS), "");
    if repo.len() <= holdout.len() {
        repo
    } else {
        holdout
    }
}

fn top_level_key() -> Regex {
    full_regex(&format!(r"([^{SPACE}:#-][^{SPACE}:]*):(?:[ \t].*)?"))
}

fn spec_keys(block: &str, lang: &str) -> Vec<(usize, String)> {
    let lines: Vec<&str> = block.split('\n').collect();
    let frontmatter: Vec<usize> = if pystr::strip(lines[0]) == "---" {
        let end = lines
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, line)| pystr::strip(line) == "---")
            .map(|(index, _)| index);
        let end = end.unwrap_or(lines.len());
        (1..end).collect()
    } else if lang == "yaml" || lang == "yml" {
        (0..lines.len()).collect()
    } else {
        return Vec::new();
    };
    let key_pattern = top_level_key();
    let mut found = Vec::new();
    for index in frontmatter {
        if let Some(caps) = key_pattern.captures(lines[index].as_bytes()).unwrap() {
            let key = utf8(caps.get(1).unwrap().as_bytes()).to_owned();
            if !SPEC_KEYS.contains(&key.as_str()) {
                found.push((index, key));
            }
        }
    }
    found
}

fn spans(lines: &[&str], first: usize) -> Vec<Code> {
    let pattern = regex(r"(?s)(?<!`)(`+)(?!`)(.+?)(?<!`)\1(?!`)");
    let joined = lines.join("\n");
    pattern
        .captures_iter(joined.as_bytes())
        .map(|caps| {
            let caps = caps.unwrap();
            let inner = caps.get(2).unwrap();
            let before = &joined.as_bytes()[..inner.start()];
            Code {
                line: first + before.iter().filter(|&&byte| byte == b'\n').count(),
                text: utf8(inner.as_bytes()).to_owned(),
                lang: None,
                in_factory_run: false,
            }
        })
        .collect()
}

fn regions(text: &str) -> Vec<Code> {
    let fence_pattern = full_regex(r"[ \t]*(`{3,}|~{3,})(.*)");
    let heading_pattern = full_regex(r" {0,3}(#{1,6})[ \t]+(.*?)[ \t#]*");
    let lines = pystr::lines(text);
    let mut regions = Vec::new();
    let mut headings: Vec<(usize, String)> = Vec::new();
    let mut paragraph: Vec<&str> = Vec::new();
    let mut paragraph_line = 0usize;
    let mut fence: Option<String> = None;
    let mut lang = String::new();
    let mut body: Vec<&str> = Vec::new();
    let mut body_line = 0usize;
    let mut under = false;
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        if let Some(marker) = &fence {
            if let Some(caps) = fence_pattern.captures(line.as_bytes()).unwrap() {
                let candidate = utf8(caps.get(1).unwrap().as_bytes());
                let rest = utf8(caps.get(2).unwrap().as_bytes());
                if candidate.as_bytes()[0] == marker.as_bytes()[0]
                    && candidate.len() >= marker.len()
                    && pystr::strip(rest).is_empty()
                {
                    regions.push(Code {
                        line: body_line,
                        text: body.join("\n"),
                        lang: Some(lang.clone()),
                        in_factory_run: under,
                    });
                    fence = None;
                    continue;
                }
            }
            body.push(line);
            continue;
        }
        let opened = fence_pattern.captures(line.as_bytes()).unwrap();
        if let Some(caps) = opened {
            let marker = utf8(caps.get(1).unwrap().as_bytes());
            let rest = utf8(caps.get(2).unwrap().as_bytes());
            if !(marker.starts_with('`') && rest.contains('`')) {
                regions.extend(spans(&paragraph, paragraph_line));
                paragraph.clear();
                fence = Some(marker.to_owned());
                lang = pystr::words(rest).next().unwrap_or("").to_lowercase();
                body = Vec::new();
                body_line = number + 1;
                under = headings
                    .iter()
                    .any(|(_, title)| pystr::casefold(title).contains("factory run"));
                continue;
            }
        }
        let heading = heading_pattern.captures(line.as_bytes()).unwrap();
        if heading.is_some() || pystr::strip(line).is_empty() {
            regions.extend(spans(&paragraph, paragraph_line));
            paragraph.clear();
        }
        if let Some(caps) = heading {
            let level = utf8(caps.get(1).unwrap().as_bytes()).len();
            let title = utf8(caps.get(2).unwrap().as_bytes()).to_owned();
            headings.retain(|(depth, _)| *depth < level);
            headings.push((level, title));
            regions.extend(spans(&[line], number));
        } else if !pystr::strip(line).is_empty() {
            if paragraph.is_empty() {
                paragraph_line = number;
            }
            paragraph.push(line);
        }
    }
    if fence.is_some() {
        regions.push(Code {
            line: body_line,
            text: body.join("\n"),
            lang: Some(lang),
            in_factory_run: under,
        });
    }
    regions.extend(spans(&paragraph, paragraph_line));
    regions
}

fn valid_word(word: &str) -> bool {
    let mut bytes = word.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_lowercase()
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn commands(code: &str, root: &Parser) -> Vec<(usize, String)> {
    let hstack = regex(&format!(r"(?<![{WORD}@./-])hstack(?=[ \t])"));
    let comment = regex(&format!(r"(?:\A|[{SPACE}])#"));
    let mut found = Vec::new();
    for caps in hstack.captures_iter(code.as_bytes()) {
        let whole = caps.unwrap().get(0).unwrap();
        let start = whole.start();
        let line = code.as_bytes()[..start]
            .iter()
            .filter(|&&byte| byte == b'\n')
            .count();
        let line_start = code.as_bytes()[..start]
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(0, |at| at + 1);
        if comment
            .is_match(&code.as_bytes()[line_start..start])
            .unwrap()
        {
            continue;
        }
        let after = &code[whole.end()..];
        let stop = after
            .find(|ch| [';', '|', '&', ')', '#', '\n', '"', '\'', ','].contains(&ch))
            .unwrap_or(after.len());
        let tokens: Vec<&str> = pystr::words(&after[..stop]).collect();
        let mut path: Vec<&str> = vec!["hstack"];
        let mut parser = root;
        let mut at = 0;
        while at < tokens.len() {
            let word = tokens[at];
            at += 1;
            if word.starts_with("--") {
                let (flag, has_equals) = match word.split_once('=') {
                    Some((flag, _)) => (flag, true),
                    None => (word, false),
                };
                match parser.options.get(flag) {
                    None => {
                        if path.len() > 1 {
                            found.push((line, format!("{} {flag}", path.join(" "))));
                        }
                        break;
                    }
                    Some(takes_value) => {
                        if *takes_value && !has_equals {
                            at += 1;
                        }
                        continue;
                    }
                }
            }
            if parser.subcommands.is_empty() {
                continue;
            }
            if !valid_word(word) {
                break;
            }
            path.push(word);
            match parser.subcommands.get(word) {
                Some(child) => parser = child,
                None => {
                    found.push((line, path.join(" ")));
                    break;
                }
            }
        }
    }
    found
}

fn scan(text: &str, path: &str, parser: &Parser) -> Vec<Finding> {
    let states: Vec<&str> = RunState::ALL.iter().map(|state| state.as_str()).collect();
    let state_shape = regex(
        r"(?<![A-Za-z0-9_])(?:(?:BLOCKED|FAILED)_[A-Z0-9_]*[A-Z0-9]|[A-Z][A-Z0-9_]*_(?:CHECKING|REVIEWING))(?![A-Za-z0-9_])",
    );
    let spec_langs = ["yaml", "yml", "md", "markdown", "text", "txt", ""];
    let mut findings = Vec::new();
    for region in regions(text) {
        for (offset, command) in commands(&region.text, parser) {
            findings.push(Finding {
                path: path.to_owned(),
                line: region.line + offset,
                kind: "command",
                name: command,
            });
        }
        if region.lang.as_deref() == Some("toml") && region.in_factory_run {
            for key in config_keys(&region.text) {
                findings.push(Finding {
                    path: path.to_owned(),
                    line: region.line - 1,
                    kind: "config key",
                    name: key,
                });
            }
        }
        if region.in_factory_run
            && region
                .lang
                .as_deref()
                .is_some_and(|lang| spec_langs.contains(&lang))
        {
            let lang = region.lang.as_deref().unwrap_or("");
            for (offset, key) in spec_keys(&region.text, lang) {
                findings.push(Finding {
                    path: path.to_owned(),
                    line: region.line + offset,
                    kind: "spec key",
                    name: key,
                });
            }
        }
    }
    for caps in state_shape.captures_iter(text.as_bytes()) {
        let caps = caps.unwrap();
        let whole = caps.get(0).unwrap();
        let word = utf8(whole.as_bytes());
        if !states.contains(&word) {
            let line = text.as_bytes()[..whole.start()]
                .iter()
                .filter(|&&byte| byte == b'\n')
                .count()
                + 1;
            findings.push(Finding {
                path: path.to_owned(),
                line,
                kind: "state",
                name: word.to_owned(),
            });
        }
    }
    findings.sort();
    findings
}

fn markdown_pages(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut left = vec![folder.to_owned()];
    while let Some(path) = left.pop() {
        for entry in fs::read_dir(&path).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                left.push(path);
            } else if path.extension().is_some_and(|ext| ext == "md") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

#[test]
fn restored_plugin_names_only_real_commands_states_and_keys() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let pages = markdown_pages(&root.join("plugin"));
    assert!(
        pages
            .iter()
            .any(|page| page.file_name().is_some_and(|name| name == "SKILL.md"))
    );
    let parser = build_parser(&[]);
    let mut findings = Vec::new();
    for page in &pages {
        let text = fs::read_to_string(page).unwrap();
        let relative = page.strip_prefix(root).unwrap();
        let path = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        findings.extend(scan(&text, &path, &parser));
    }
    assert!(
        findings.is_empty(),
        "{}",
        findings
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    );
}

fn temporary_root() -> String {
    format!("/{}", ["tmp"].join(""))
}

const FIXTURE: &str = r#"# Notes

Start with `hstack run spec.md`, then `hstack frobnicate --all`.
Issues enter through `hstack ingest gh demo 7`, never `hstack ingest jira 7`.
In prose, hstack frobnicate is not a command.
Install `claude plugin install hstack@hstack`, keep `.hstack/models.md`, add
`hugues-vnsgn/hstack`, run `setup-hstack default`. hStack frobnicate is prose.
Install with `uv tool install hstack --from .`, then `hstack statsu, hstack resume`.
A run can stop at BLOCKED_DIFF_GATE, FAILED_WORKER or BLOCKED_NOPE.
Any BLOCKED_* state needs triage, and TIER1_CHECKING is not one of them.

```bash
hstack status && hstack resume r-1; ls
hstack merge r-1 --sha abc | tee out.txt
hstack publish r-1 --shaa abc
hstack --home TMP/h frobnicate
hstack --home=TMP/h overide-verifier r-1
out=$(hstack frobnicat)
echo "next: hstack doctr"
bash -c 'hstack resum'
# hstack prints the run id
```

```toml
[package]
name = "demo"
```

```markdown
---
id: wi-0
outside_heading: true
---
```

## Then `hstack frobnicate-all`

## Factory run

```toml
nope_key = 1
repo_id = "demo"

[budgets]
max_fix_rounds = 2

[setup.env]
GRADLE_USER_HOME = "{home}/.gradle"
```

```toml
files = ["tests/hidden/test_empty.py"]
commands = [["python3", "-m", "pytest"]]
```

```toml
[package]
name = "demo"
```

```markdown
---
id: wi-1
repo: demo
title: Reject empty input
holdouts: [hidden]
nope_spec: yes
---

The body is not frontmatter: nope_body: still fine.
```

```text
---
id: wi-2
nope_text: yes
---
```

```
---
id: wi-3
nope_bare: yes
---
```

```txt
nope_plain: not frontmatter without a leading rule
```
"#;

fn line_of(text: &str, needle: &str, nth: usize) -> usize {
    pystr::lines(text)
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains(needle))
        .nth(nth)
        .unwrap_or_else(|| panic!("no line {nth} with {needle:?}"))
        .0
        + 1
}

#[test]
fn fake_command_flag_state_and_key_are_each_reported() {
    let parser = build_parser(&[]);
    let text = FIXTURE.replace("TMP", &temporary_root());
    let findings: Vec<(usize, &str, String)> = scan(&text, "fixture.md", &parser)
        .into_iter()
        .map(|finding| (finding.line, finding.kind, finding.name))
        .collect();
    let plain = line_of(&text, "--home ", 0);
    let equals = line_of(&text, "--home=", 0);
    let expected = [
        (
            line_of(&text, "frobnicate --all", 0),
            "command",
            "hstack frobnicate",
        ),
        (
            line_of(&text, "ingest jira", 0),
            "command",
            "hstack ingest jira",
        ),
        (line_of(&text, "statsu,", 0), "command", "hstack statsu"),
        (line_of(&text, "BLOCKED_NOPE", 0), "state", "BLOCKED_NOPE"),
        (
            line_of(&text, "--shaa", 0),
            "command",
            "hstack publish --shaa",
        ),
        (plain, "command", "hstack frobnicate"),
        (equals, "command", "hstack overide-verifier"),
        (line_of(&text, "out=$(", 0), "command", "hstack frobnicat"),
        (line_of(&text, "doctr", 0), "command", "hstack doctr"),
        (line_of(&text, "resum'", 0), "command", "hstack resum"),
        (
            line_of(&text, "## Then", 0),
            "command",
            "hstack frobnicate-all",
        ),
        (line_of(&text, "nope_key", 0) - 1, "config key", "nope_key"),
        (line_of(&text, "[package]", 1) - 1, "config key", "package"),
        (line_of(&text, "nope_spec", 0), "spec key", "nope_spec"),
        (line_of(&text, "nope_text", 0), "spec key", "nope_text"),
        (line_of(&text, "nope_bare", 0), "spec key", "nope_bare"),
    ];
    let mut expected: Vec<(usize, &str, String)> = expected
        .into_iter()
        .map(|(line, kind, name)| (line, kind, name.to_owned()))
        .collect();
    expected.sort();
    assert_eq!(findings, expected);
}

#[test]
fn a_misspelt_table_key_and_broken_toml_are_reported() {
    let parser = build_parser(&[]);
    let mut text = "## Factory run\n\n```toml\n[budgets]\nmax_turns = 3\n```\n\n".to_owned();
    text.push_str("```toml\nrepo_id = <id>\n```\n");
    let findings = scan(&text, "t.md", &parser);
    let lines: Vec<(usize, &str)> = findings
        .iter()
        .map(|finding| (finding.line, finding.kind))
        .collect();
    assert_eq!(lines, [(3, "config key"), (8, "config key")]);
    assert_eq!(findings[0].name, "budgets.max_turns");
    assert!(
        findings[1].name.starts_with("invalid TOML"),
        "{}",
        findings[1].name
    );
}
