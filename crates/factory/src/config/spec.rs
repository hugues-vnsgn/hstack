use std::collections::HashMap;
use std::path::Path;

use sha2::{Digest, Sha256};

use super::{
    ConfigError, hex_bytes, invalid, line_invalid, relative_path_text, resolve_repo_config,
    slug_text, string_text, token_text, unreadable,
};
use crate::pystr::{lines_with_ends, repr, strip};
use crate::types::{
    Argv, HstackHome, IssueUrl, Playbook, RepoConfig, Slug, TypesError, WorkItemSpec,
};

pub const SPEC_KEYS: &[&str] = &[
    "id",
    "repo",
    "title",
    "base_branch",
    "allowed_protected_paths",
    "allowed_failing_base_commands",
    "source",
    "holdouts",
    "playbook",
    "design",
];
const SPEC_REQUIRED: &[&str] = &["id", "repo", "title"];
const SPEC_LIST_KEYS: &[&str] = &[
    "allowed_protected_paths",
    "allowed_failing_base_commands",
    "holdouts",
];
const FENCE: &str = "---";
const QUOTES: &str = "'\"";
const LIST_STOPS: &str = ",[]'\"";

type Scalars = HashMap<String, String>;
type Lists = HashMap<String, Vec<String>>;

/// Reads a work item spec from the bytes of its file.
///
/// `path` becomes part of the spec and of each message. `default_base_branch` is for a spec that
/// names no `base_branch`.
///
/// # Errors
///
/// If the bytes are no UTF-8, if the first lines are no valid header, if a key is missing, unknown
/// or twice there, and if there is no text below the header.
pub fn parse_work_item_spec(
    raw: &[u8],
    path: &Path,
    default_base_branch: Option<&str>,
) -> Result<WorkItemSpec, ConfigError> {
    let parsed = parse_spec_bytes(raw, path)?;
    build_spec(raw, path, &parsed, default_base_branch)
}

/// Reads a work item spec from its file. See [`parse_work_item_spec`].
///
/// # Errors
///
/// As [`parse_work_item_spec`], and if the file cannot be read.
pub fn load_work_item_spec(
    path: &Path,
    default_base_branch: Option<&str>,
) -> Result<WorkItemSpec, ConfigError> {
    let raw = read_spec_file(path)?;
    parse_work_item_spec(&raw, path, default_base_branch)
}

fn read_spec_file(path: &Path) -> Result<Vec<u8>, ConfigError> {
    std::fs::read(path).map_err(|err| unreadable(path, "spec", err))
}

fn parse_spec_bytes(raw: &[u8], path: &Path) -> Result<ParsedSpec, ConfigError> {
    let text = std::str::from_utf8(raw)
        .map_err(|err| invalid(path, format!("spec is not UTF-8: {err}")))?;
    let lines = lines_with_ends(text);
    if lines.is_empty() || trim_end_crlf(lines[0]) != FENCE {
        return Err(invalid(
            path,
            "spec must start with a '---' frontmatter line",
        ));
    }
    let closing = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| trim_end_crlf(line) == FENCE)
        .map(|(index, _)| index);
    let Some(closing) = closing else {
        return Err(invalid(path, "frontmatter is not closed with '---'"));
    };
    let front_lines: Vec<&str> = lines[1..closing]
        .iter()
        .map(|line| trim_end_crlf(line))
        .collect();
    let (scalars, lists, playbook, design) = parse_frontmatter(&front_lines, path)?;
    let mut missing: Vec<&str> = SPEC_REQUIRED
        .iter()
        .copied()
        .filter(|key| !scalars.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        missing.sort_unstable();
        return Err(invalid(
            path,
            format!("missing frontmatter key(s) {}", missing.join(", ")),
        ));
    }
    let body = lines[closing + 1..].join("");
    if strip(&body).is_empty() {
        return Err(invalid(path, "spec body is empty"));
    }
    Ok(ParsedSpec {
        scalars,
        lists,
        body,
        playbook,
        design,
    })
}

struct ParsedSpec {
    scalars: Scalars,
    lists: Lists,
    body: String,
    playbook: Playbook,
    design: bool,
}

fn parse_frontmatter(
    lines: &[&str],
    path: &Path,
) -> Result<(Scalars, Lists, Playbook, bool), ConfigError> {
    let mut scalars = Scalars::new();
    let mut lists = Lists::new();
    let mut playbook = Playbook::Feature;
    let mut design = false;
    let mut design_line = 0;
    let mut block: Option<String> = None;
    for (index, line) in lines.iter().enumerate() {
        let number = index + 2;
        if line.contains('\0') {
            return Err(line_invalid(path, number, "NUL byte in frontmatter"));
        }
        if let Some(item) = match_item_line(line)
            && let Some(key) = &block
        {
            let value = parse_value(item, LIST_STOPS, path, number)?;
            lists
                .get_mut(key)
                .expect("block list key inserted before use")
                .push(value);
            continue;
        }
        if strip(line).is_empty() {
            continue;
        }
        let Some((key, raw_value)) = match_key_line(line) else {
            return Err(line_invalid(
                path,
                number,
                format!("unsupported frontmatter line {}", repr(line)),
            ));
        };
        let value = strip(raw_value).to_owned();
        if !SPEC_KEYS.contains(&key) {
            return Err(line_invalid(
                path,
                number,
                format!("unknown frontmatter key {}", repr(key)),
            ));
        }
        if scalars.contains_key(key) || lists.contains_key(key) {
            return Err(line_invalid(
                path,
                number,
                format!("duplicate frontmatter key {}", repr(key)),
            ));
        }
        block = None;
        if SPEC_LIST_KEYS.contains(&key) {
            if value.is_empty() {
                lists.insert(key.to_string(), Vec::new());
                block = Some(key.to_string());
            } else if value.starts_with('[') {
                let items = parse_inline_list(&value, path, number)?;
                lists.insert(key.to_string(), items);
            } else {
                return Err(line_invalid(path, number, format!("{key} must be a list")));
            }
        } else if key == "playbook" {
            let parsed = if value.is_empty() {
                String::new()
            } else {
                parse_value(&value, "", path, number)?
            };
            playbook = parse_playbook(&parsed, path, number)?;
            scalars.insert(key.to_string(), parsed);
        } else if key == "design" {
            let parsed = if value.is_empty() {
                String::new()
            } else {
                parse_value(&value, "", path, number)?
            };
            design = parse_design(&parsed, path, number)?;
            design_line = number;
            scalars.insert(key.to_string(), parsed);
        } else if value.is_empty() {
            return Err(line_invalid(
                path,
                number,
                format!("{key} must not be empty"),
            ));
        } else {
            let parsed = parse_value(&value, "", path, number)?;
            scalars.insert(key.to_string(), parsed);
        }
    }
    if design && playbook != Playbook::Feature {
        return Err(line_invalid(
            path,
            design_line,
            format!(
                "design is only for playbook feature, and this spec has playbook {}",
                playbook.as_str()
            ),
        ));
    }
    Ok((scalars, lists, playbook, design))
}

fn parse_design(text: &str, path: &Path, line: usize) -> Result<bool, ConfigError> {
    match text {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(line_invalid(
            path,
            line,
            format!("design must be true or false, got {}", repr(text)),
        )),
    }
}

fn parse_playbook(text: &str, path: &Path, line: usize) -> Result<Playbook, ConfigError> {
    text.parse::<Playbook>().map_err(|_| {
        let mut allowed: Vec<&str> = Playbook::ALL
            .iter()
            .map(|playbook| playbook.as_str())
            .collect();
        allowed.sort_unstable();
        line_invalid(
            path,
            line,
            format!(
                "playbook must be one of {}, got {}",
                allowed.join(", "),
                repr(text)
            ),
        )
    })
}

fn parse_value(text: &str, stops: &str, path: &Path, line: usize) -> Result<String, ConfigError> {
    let (value, end) = scan(text, 0, stops, path, line)?;
    if skip_spaces(text, end) != text.len() {
        return Err(line_invalid(
            path,
            line,
            "unexpected text after the closing quote or list item",
        ));
    }
    if strip(&value).is_empty() {
        return Err(ConfigError::Line {
            path: path.to_path_buf(),
            line,
            problem: " must not be empty".to_owned(),
        });
    }
    Ok(value)
}

fn parse_inline_list(text: &str, path: &Path, line: usize) -> Result<Vec<String>, ConfigError> {
    let mut items = Vec::new();
    let mut pos = skip_spaces(text, 1);
    let mut closed = text[pos..].starts_with(']');
    if closed {
        pos += 1;
    }
    while !closed {
        let (item, next_pos) = scan(text, pos, LIST_STOPS, path, line)?;
        if strip(&item).is_empty() {
            return Err(line_invalid(path, line, "empty list item"));
        }
        items.push(item);
        pos = skip_spaces(text, next_pos);
        let separator = text[pos..].chars().next();
        if separator != Some(',') && separator != Some(']') {
            return Err(line_invalid(
                path,
                line,
                format!("malformed list near {}", repr(&text[pos..])),
            ));
        }
        closed = separator == Some(']');
        pos = skip_spaces(text, pos + 1);
    }
    if pos != text.len() {
        return Err(line_invalid(
            path,
            line,
            "unexpected text after the closing ']'",
        ));
    }
    Ok(items)
}

fn scan(
    text: &str,
    pos: usize,
    stops: &str,
    path: &Path,
    line: usize,
) -> Result<(String, usize), ConfigError> {
    if let Some(quote @ ('\'' | '"')) = text[pos..].chars().next() {
        let mut value = String::new();
        let start = pos + quote.len_utf8();
        let mut chars = text[start..].char_indices().peekable();
        while let Some((relative, ch)) = chars.next() {
            let index = start + relative;
            if ch == quote
                && quote == '\''
                && let Some(&(_, '\'')) = chars.peek()
            {
                value.push('\'');
                chars.next();
                continue;
            }
            if ch == quote {
                return Ok((value, index + ch.len_utf8()));
            }
            if ch == '\\' && quote == '"' {
                let escaped = match chars.next() {
                    Some((_, '"')) => '"',
                    Some((_, '\\')) => '\\',
                    Some((_, 'n')) => '\n',
                    Some((_, 't')) => '\t',
                    Some((_, other)) => {
                        return Err(line_invalid(
                            path,
                            line,
                            format!("unsupported escape {}", repr(&format!("\\{other}"))),
                        ));
                    }
                    None => {
                        return Err(line_invalid(
                            path,
                            line,
                            format!("unsupported escape {}", repr("\\")),
                        ));
                    }
                };
                value.push(escaped);
                continue;
            }
            value.push(ch);
        }
        return Err(line_invalid(path, line, "unbalanced quotes"));
    }
    let mut end = pos;
    for (relative, ch) in text[pos..].char_indices() {
        if stops.contains(ch) {
            break;
        }
        end = pos + relative + ch.len_utf8();
    }
    let value = strip(&text[pos..end]).to_owned();
    if value.chars().last().is_some_and(|ch| QUOTES.contains(ch)) {
        return Err(line_invalid(path, line, "unbalanced quotes"));
    }
    Ok((value, end))
}

fn skip_spaces(text: &str, mut pos: usize) -> usize {
    while let Some(ch) = text[pos..].chars().next() {
        if ch != ' ' && ch != '\t' {
            break;
        }
        pos += ch.len_utf8();
    }
    pos
}

fn match_key_line(line: &str) -> Option<(&str, &str)> {
    if line.contains('\n') {
        return None;
    }
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() && (bytes[index].is_ascii_lowercase() || bytes[index] == b'_') {
        index += 1;
    }
    if index == 0 || index >= bytes.len() || bytes[index] != b':' {
        return None;
    }
    let key = &line[..index];
    index += 1;
    if index == bytes.len() {
        return Some((key, ""));
    }
    if bytes[index] != b' ' && bytes[index] != b'\t' {
        return None;
    }
    while index < bytes.len() && (bytes[index] == b' ' || bytes[index] == b'\t') {
        index += 1;
    }
    Some((key, &line[index..]))
}

fn match_item_line(line: &str) -> Option<&str> {
    if line.contains('\n') {
        return None;
    }
    let bytes = line.as_bytes();
    let mut index = 0;
    while index < bytes.len() && (bytes[index] == b' ' || bytes[index] == b'\t') {
        index += 1;
    }
    if index >= bytes.len() || bytes[index] != b'-' {
        return None;
    }
    index += 1;
    let spaces_start = index;
    while index < bytes.len() && (bytes[index] == b' ' || bytes[index] == b'\t') {
        index += 1;
    }
    if index == spaces_start {
        return None;
    }
    Some(&line[index..])
}

fn trim_end_crlf(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

fn build_spec(
    raw: &[u8],
    path: &Path,
    parsed: &ParsedSpec,
    default_base_branch: Option<&str>,
) -> Result<WorkItemSpec, ConfigError> {
    let base_branch = parsed
        .scalars
        .get("base_branch")
        .map(String::as_str)
        .or(default_base_branch);
    let Some(base_branch) = base_branch else {
        return Err(invalid(
            path,
            "base_branch is missing and no default was given",
        ));
    };
    let work_item_id = slug_text(
        parsed.scalars.get("id").expect("required key checked"),
        "id",
    )
    .map_err(|err| invalid(path, err))?;
    let repo_id = slug_text(
        parsed.scalars.get("repo").expect("required key checked"),
        "repo",
    )
    .map_err(|err| invalid(path, err))?;
    let title = parsed
        .scalars
        .get("title")
        .expect("required key checked")
        .clone();
    let base_branch = token_text(base_branch, "base_branch").map_err(|err| invalid(path, err))?;
    let playbook = parsed.playbook;
    let design = parsed.design;
    let mut allowed_protected_paths = Vec::new();
    if let Some(items) = parsed.lists.get("allowed_protected_paths") {
        for item in items {
            allowed_protected_paths.push(
                relative_path_text(item, "allowed_protected_paths")
                    .map_err(|err| invalid(path, err))?,
            );
        }
    }
    let digest = Sha256::digest(raw);
    let spec_sha256 = hex_bytes(&digest);
    let source = match parsed.scalars.get("source") {
        None => None,
        Some(value) => {
            let url = value
                .parse::<IssueUrl>()
                .map_err(|err: TypesError| invalid(path, format!("source: {err}")))?;
            Some(url)
        }
    };
    let mut allowed_failing_base_commands: Vec<Argv> = Vec::new();
    if let Some(items) = parsed.lists.get("allowed_failing_base_commands") {
        for item in items {
            let command = spec_command(item, path)?;
            if !allowed_failing_base_commands.contains(&command) {
                allowed_failing_base_commands.push(command);
            }
        }
    }
    let holdout_items = parsed.lists.get("holdouts").map_or(&[][..], Vec::as_slice);
    let holdouts = parse_holdouts(holdout_items, path)?;
    Ok(WorkItemSpec {
        work_item_id,
        repo_id,
        title,
        base_branch,
        playbook,
        design,
        allowed_protected_paths,
        body: parsed.body.clone(),
        spec_path: path.to_path_buf(),
        spec_sha256,
        source,
        allowed_failing_base_commands,
        holdouts,
    })
}

fn parse_holdouts(items: &[String], path: &Path) -> Result<Vec<Slug>, ConfigError> {
    let mut names = Vec::with_capacity(items.len());
    for item in items {
        names.push(slug_text(item, "holdouts").map_err(|err| invalid(path, err))?);
    }
    for (index, name) in names.iter().enumerate() {
        if names[..index].contains(name) {
            return Err(invalid(path, "holdouts names a duplicate set"));
        }
    }
    Ok(names)
}

fn spec_command(value: &str, path: &Path) -> Result<Argv, ConfigError> {
    let parts = shlex_split(value).map_err(|reason| {
        invalid(
            path,
            format!(
                "allowed_failing_base_commands: invalid command {}: {reason}",
                repr(value)
            ),
        )
    })?;
    if parts.is_empty() {
        return Err(invalid(
            path,
            "allowed_failing_base_commands must be a non-empty command",
        ));
    }
    let mut words = Vec::with_capacity(parts.len());
    for part in parts {
        string_text(&part, "allowed_failing_base_commands").map_err(|err| invalid(path, err))?;
        words.push(part);
    }
    Argv::try_from(words).map_err(|err| invalid(path, err.to_string()))
}

/// Reads a spec and the config of the repo that it names. The base branch of the repo stands in for
/// one that the spec does not name.
///
/// # Errors
///
/// As [`load_work_item_spec`] and [`super::resolve_repo_config`].
pub fn load_spec_and_repo(
    path: &Path,
    home: &HstackHome,
) -> Result<(WorkItemSpec, RepoConfig), ConfigError> {
    let raw = read_spec_file(path)?;
    let parsed = parse_spec_bytes(&raw, path)?;
    let repo_id = slug_text(
        parsed.scalars.get("repo").expect("required key checked"),
        "repo",
    )
    .map_err(|err| invalid(path, err))?;
    let repo = resolve_repo_config(&repo_id, home)?;
    let spec = build_spec(&raw, path, &parsed, Some(&repo.default_base_branch))?;
    Ok((spec, repo))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShlexState {
    Start,
    Word,
    Quote(char),
    Escape,
    End,
}

fn shlex_split(text: &str) -> Result<Vec<String>, &'static str> {
    let chars: Vec<char> = text.chars().collect();
    let mut pos = 0;
    let mut state = ShlexState::Start;
    let mut tokens = Vec::new();
    while let Some(token) = next_shlex_token(&chars, &mut pos, &mut state)? {
        tokens.push(token);
    }
    Ok(tokens)
}

fn next_shlex_token(
    chars: &[char],
    pos: &mut usize,
    state: &mut ShlexState,
) -> Result<Option<String>, &'static str> {
    let mut token = String::new();
    let mut quoted = false;
    let mut escaped_state = ShlexState::Word;
    loop {
        let next = chars.get(*pos).copied();
        if next.is_some() {
            *pos += 1;
        }
        match *state {
            ShlexState::End => return Ok(None),
            ShlexState::Start => match next {
                None => {
                    *state = ShlexState::End;
                    break;
                }
                Some(' ' | '\t' | '\r' | '\n') => continue,
                Some('\\') => {
                    escaped_state = ShlexState::Word;
                    *state = ShlexState::Escape;
                }
                Some('\'') => *state = ShlexState::Quote('\''),
                Some('"') => *state = ShlexState::Quote('"'),
                Some(ch) => {
                    token.push(ch);
                    *state = ShlexState::Word;
                }
            },
            ShlexState::Quote(quote) => {
                quoted = true;
                match next {
                    None => return Err("No closing quotation"),
                    Some(ch) if ch == quote => *state = ShlexState::Word,
                    Some('\\') if quote == '"' => {
                        escaped_state = ShlexState::Quote(quote);
                        *state = ShlexState::Escape;
                    }
                    Some(ch) => token.push(ch),
                }
            }
            ShlexState::Escape => {
                let Some(ch) = next else {
                    return Err("No escaped character");
                };
                if let ShlexState::Quote(quote) = escaped_state
                    && ch != '\\'
                    && ch != quote
                {
                    token.push('\\');
                }
                token.push(ch);
                *state = escaped_state;
            }
            ShlexState::Word => match next {
                None => {
                    *state = ShlexState::End;
                    break;
                }
                Some(' ' | '\t' | '\r' | '\n') => {
                    *state = ShlexState::Start;
                    if !token.is_empty() || quoted {
                        break;
                    }
                }
                Some('\'') => *state = ShlexState::Quote('\''),
                Some('"') => *state = ShlexState::Quote('"'),
                Some('\\') => {
                    escaped_state = ShlexState::Word;
                    *state = ShlexState::Escape;
                }
                Some(ch) => token.push(ch),
            },
        }
    }
    if token.is_empty() && !quoted {
        Ok(None)
    } else {
        Ok(Some(token))
    }
}
