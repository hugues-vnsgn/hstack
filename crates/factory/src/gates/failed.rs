//! Which test files failed, from command output and Gradle XML reports.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use roxmltree::{Document, NodeType, ParsingOptions};

use crate::pystr::is_space;

use super::paths::suffix_match;

const ANSI_ESCAPE: char = '\u{1b}';
const CROSS: char = '\u{2716}';
const GRADLE_TEST_FAILURE: &str = "> There were failing tests.";

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        if text[at..].starts_with(ANSI_ESCAPE) {
            let mut scan = at + ANSI_ESCAPE.len_utf8();
            if text[scan..].starts_with('[') {
                scan += 1;
                while scan < text.len() {
                    let Some((ch, length)) =
                        text[scan..].chars().next().map(|ch| (ch, ch.len_utf8()))
                    else {
                        break;
                    };
                    if ch.is_ascii_digit() || matches!(ch, ';' | '?') {
                        scan += length;
                    } else {
                        break;
                    }
                }
                if scan < text.len() {
                    let Some((ch, length)) =
                        text[scan..].chars().next().map(|ch| (ch, ch.len_utf8()))
                    else {
                        unreachable!();
                    };
                    if ch.is_ascii_alphabetic() {
                        at = scan + length;
                        continue;
                    }
                }
            }
        }
        let Some((ch, length)) = text[at..].chars().next().map(|ch| (ch, ch.len_utf8())) else {
            break;
        };
        out.push(ch);
        at += length;
    }
    out
}

fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn decimal_pair(text: &str, at: usize) -> Option<usize> {
    if !text[at..].starts_with(':') {
        return None;
    }
    let mut scan = at + 1;
    let digits_start = scan;
    while scan < text.len() {
        let ch = text[scan..].chars().next()?;
        if !ch.is_ascii_digit() {
            break;
        }
        scan += ch.len_utf8();
    }
    if scan == digits_start || !text[scan..].starts_with(':') {
        return None;
    }
    scan += 1;
    let second_start = scan;
    while scan < text.len() {
        let ch = text[scan..].chars().next()?;
        if !ch.is_ascii_digit() {
            break;
        }
        scan += ch.len_utf8();
    }
    if scan == second_start {
        None
    } else {
        Some(scan)
    }
}

/// The group `(\S+?):\d+:\d+` starting at `start`, with the match end.
fn colon_location(text: &str, start: usize) -> Option<(usize, usize)> {
    if start >= text.len() {
        return None;
    }
    let first = text[start..].chars().next()?;
    if is_space(first) {
        return None;
    }
    let mut end = start;
    while end < text.len() {
        let ch = text[end..].chars().next()?;
        if is_space(ch) {
            break;
        }
        end += ch.len_utf8();
        if let Some(finish) = decimal_pair(text, end) {
            return Some((end, finish));
        }
    }
    None
}

fn candidate_test_at(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let prefix = "test at ";
        if text[at..].starts_with(prefix) {
            let boundary = at == 0
                || text[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|before| !is_word(before));
            if boundary {
                let mut start = at + prefix.len();
                if text[start..].starts_with("file://") {
                    start += "file://".len();
                }
                if let Some((path_end, finish)) = colon_location(text, start) {
                    found.push(text[start..path_end].to_owned());
                    at = finish;
                    continue;
                }
            }
        }
        let Some(ch) = text[at..].chars().next() else {
            break;
        };
        at += ch.len_utf8();
    }
    found
}

fn candidate_cross(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let Some(relative) = text[at..].find(CROSS) else {
            break;
        };
        let mark = at + relative;
        let mut scan = mark + CROSS.len_utf8();
        let mut had_space = false;
        while scan < text.len() {
            let Some(ch) = text[scan..].chars().next() else {
                break;
            };
            if is_space(ch) {
                had_space = true;
                scan += ch.len_utf8();
            } else {
                break;
            }
        }
        if had_space {
            let start = scan;
            while scan < text.len() {
                let Some(ch) = text[scan..].chars().next() else {
                    break;
                };
                if is_space(ch) {
                    break;
                }
                scan += ch.len_utf8();
            }
            if scan > start {
                found.push(text[start..scan].to_owned());
                at = scan;
                continue;
            }
        }
        at = mark + CROSS.len_utf8();
    }
    found
}

fn unquote(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    let nibble = |byte: u8| -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    };
    while at < bytes.len() {
        if bytes[at] == b'%'
            && at + 2 < bytes.len()
            && let (Some(high), Some(low)) = (nibble(bytes[at + 1]), nibble(bytes[at + 2]))
        {
            out.push((high << 4) | low);
            at += 3;
            continue;
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn candidate_file_url(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let Some(relative) = text[at..].find("file://") else {
            break;
        };
        let mark = at + relative;
        let start = mark + "file://".len();
        if let Some((path_end, finish)) = colon_location(text, start) {
            found.push(unquote(&text[start..path_end]));
            at = finish;
            continue;
        }
        at = mark + 1;
    }
    found
}

fn candidate_pytest(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut start = 0;
    while start <= text.len() {
        let end = text[start..].find('\n').map_or(text.len(), |at| start + at);
        let line = &text[start..end];
        let prefixed = line
            .strip_prefix("FAILED ")
            .or_else(|| line.strip_prefix("ERROR "));
        if let Some(rest) = prefixed {
            let path_start = line.len() - rest.len();
            let mut scan = path_start;
            while scan < line.len() {
                let Some(ch) = line[scan..].chars().next() else {
                    break;
                };
                if is_space(ch) {
                    break;
                }
                if scan > path_start && line[scan..].starts_with(".py") {
                    let after = scan + 3;
                    let delimiter = after == line.len()
                        || line[after..].starts_with("::")
                        || line[after..].chars().next().is_some_and(is_space);
                    if delimiter {
                        found.push(line[path_start..after].to_owned());
                        break;
                    }
                }
                scan += ch.len_utf8();
            }
        }
        if end == text.len() {
            break;
        }
        start = end + 1;
    }
    found
}

fn looks_like_test(relative: &str) -> bool {
    let parts: Vec<&str> = relative
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let Some((file, directories)) = parts.split_last() else {
        return false;
    };
    if directories
        .iter()
        .any(|part| matches!(*part, "test" | "tests" | "__tests__"))
    {
        return true;
    }
    let chars: Vec<char> = file.chars().collect();
    for start in 0..chars.len() {
        if start > 0 && !matches!(chars[start - 1], '.' | '_' | '-') {
            continue;
        }
        for word in ["test", "spec"] {
            let wanted: Vec<char> = word.chars().collect();
            if chars.get(start..start + wanted.len()) != Some(wanted.as_slice()) {
                continue;
            }
            let mut after = start + wanted.len();
            if chars.get(after) == Some(&'s') {
                after += 1;
            }
            if after == chars.len() || matches!(chars[after], '.' | '_' | '-') {
                return true;
            }
        }
    }
    false
}

fn decode_utf16(bytes: &[u8], little: bool) -> Option<String> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            if little {
                u16::from_le_bytes([pair[0], pair[1]])
            } else {
                u16::from_be_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    char::decode_utf16(units)
        .collect::<Result<String, _>>()
        .ok()
}

fn declared_encoding(bytes: &[u8]) -> Option<String> {
    if !bytes.starts_with(b"<?xml") {
        return None;
    }
    let end = bytes.windows(2).position(|pair| pair == b"?>")?;
    let header: String = bytes[..end].iter().map(|byte| char::from(*byte)).collect();
    let lower = header.to_ascii_lowercase();
    let mut at = lower.find("encoding")? + "encoding".len();
    let bytes_lower = lower.as_bytes();
    while at < bytes_lower.len() && bytes_lower[at].is_ascii_whitespace() {
        at += 1;
    }
    if bytes_lower.get(at) != Some(&b'=') {
        return None;
    }
    at += 1;
    while at < bytes_lower.len() && bytes_lower[at].is_ascii_whitespace() {
        at += 1;
    }
    let quote = *bytes_lower.get(at)?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    at += 1;
    let finish = bytes_lower[at..].iter().position(|byte| *byte == quote)? + at;
    let encoding: String = header[at..finish].to_owned();
    Some(encoding.to_ascii_lowercase())
}

fn decode_xml(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let text = std::str::from_utf8(rest).ok()?;
        return Some(text.strip_prefix('\u{feff}').unwrap_or(text).to_owned());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let text = decode_utf16(rest, true)?;
        return Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let text = decode_utf16(rest, false)?;
        return Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned());
    }
    let encoding = declared_encoding(bytes);
    let text = match encoding.as_deref() {
        None | Some("utf-8" | "utf8") => std::str::from_utf8(bytes).ok()?.to_owned(),
        Some("iso-8859-1" | "iso_8859-1" | "latin-1" | "latin1") => {
            bytes.iter().map(|byte| char::from(*byte)).collect()
        }
        Some("us-ascii" | "ascii") => {
            if bytes.iter().any(|byte| !byte.is_ascii()) {
                return None;
            }
            std::str::from_utf8(bytes).ok()?.to_owned()
        }
        Some("utf-16" | "utf-16le" | "utf-16be" | "utf16") => {
            if encoding.as_deref() == Some("utf-16le") || encoding.as_deref() == Some("utf16") {
                decode_utf16(bytes, true)?
            } else if encoding.as_deref() == Some("utf-16be") {
                decode_utf16(bytes, false)?
            } else {
                return None;
            }
        }
        Some(_) => return None,
    };
    Some(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
}

fn has_failed_testcase(report: &Path) -> bool {
    let Ok(metadata) = std::fs::symlink_metadata(report) else {
        return true;
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return true;
    }
    let Ok(bytes) = std::fs::read(report) else {
        return true;
    };
    let Some(text) = decode_xml(&bytes) else {
        return true;
    };
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let Ok(document) = Document::parse_with_options(&text, options) else {
        return true;
    };
    document.descendants().any(|node| {
        node.is_element()
            && node.tag_name().namespace().is_none()
            && node.tag_name().name() == "testcase"
            && node.children().any(|child| {
                child.node_type() == NodeType::Element
                    && child.tag_name().namespace().is_none()
                    && matches!(child.tag_name().name(), "failure" | "error")
            })
    })
}

struct GradleFailure {
    task: Option<String>,
    cause: String,
}

fn gradle_failures(text: &str) -> Vec<GradleFailure> {
    let mut failures = Vec::new();
    let prefix = "* What went wrong:\n";
    let execution = "Execution failed for task '";
    let registered = " (registered by ";
    let mut at = 0;
    while at < text.len() {
        if text[at..].starts_with(prefix) {
            let after = at + prefix.len();
            let mut consumed = false;
            if text[after..].starts_with(execution) {
                let content_start = after + execution.len();
                let content = &text[content_start..];
                let mut task_end = 0;
                let mut first = true;
                for (offset, ch) in content.char_indices() {
                    let allowed = if first {
                        ch == ':'
                    } else {
                        is_word(ch) || matches!(ch, '.' | ':' | '-')
                    };
                    if !allowed {
                        task_end = offset;
                        break;
                    }
                    first = false;
                    task_end = offset + ch.len_utf8();
                }
                let task_text = &content[..task_end];
                let stop = task_end;
                let after_task_quote = content_start + stop;
                let task_ok = task_text.len() >= 2
                    && task_text.starts_with(':')
                    && text[after_task_quote..].starts_with('\'');
                if task_ok {
                    let quote = after_task_quote + 1;
                    let rest = &text[quote..];
                    let mut cause_start = None;
                    if rest.starts_with(".\n") {
                        cause_start = Some(quote + 2);
                    } else if rest.starts_with(registered) {
                        let search_start = quote + registered.len();
                        if let Some(close) = text[search_start..].find(')') {
                            let close_at = search_start + close;
                            if !text[search_start..close_at].contains('\n')
                                && text[close_at + 1..].starts_with(".\n")
                            {
                                cause_start = Some(close_at + 3);
                            }
                        }
                    }
                    if let Some(cause_start) = cause_start {
                        let cause_end = text[cause_start..]
                            .find('\n')
                            .map_or(text.len(), |offset| cause_start + offset);
                        failures.push(GradleFailure {
                            task: Some(task_text.to_owned()),
                            cause: text[cause_start..cause_end].to_owned(),
                        });
                        at = if cause_end < text.len() {
                            cause_end + 1
                        } else {
                            text.len()
                        };
                        consumed = true;
                    }
                }
            }
            if !consumed {
                let line_end = text[after..]
                    .find('\n')
                    .map_or(text.len(), |offset| after + offset);
                failures.push(GradleFailure {
                    task: None,
                    cause: text[after..line_end].to_owned(),
                });
                at = if line_end < text.len() {
                    line_end + 1
                } else {
                    text.len()
                };
                consumed = true;
            }
            if consumed {
                continue;
            }
        }
        let Some(ch) = text[at..].chars().next() else {
            break;
        };
        if ch == '\n' {
            at += 1;
        } else {
            at += ch.len_utf8();
            // Jump to the next line start; matches are anchored by `^`.
            if let Some(next) = text[at..].find('\n') {
                at += next + 1;
            } else {
                break;
            }
        }
    }
    failures
}

fn relative_posix(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            std::path::Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn gradle_failed_reports(text: &str, root: &Path) -> Option<Vec<String>> {
    let failures = gradle_failures(text);
    if failures.is_empty() {
        return None;
    }
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for failure in failures {
        let Some(task) = failure.task else {
            return Some(Vec::new());
        };
        if task.is_empty() || !failure.cause.starts_with(GRADLE_TEST_FAILURE) {
            return Some(Vec::new());
        }
        let Some(colon) = task.rfind(':') else {
            return Some(Vec::new());
        };
        let project = &task[..colon];
        let name = &task[colon + 1..];
        let mut results = root.to_path_buf();
        for part in project.split(':').skip(1) {
            results.push(part);
        }
        results.push("build");
        results.push("test-results");
        results.push(name);
        let results = crate::os::fs::resolve(&results);
        if results.strip_prefix(root).is_err() || !results.is_dir() {
            return Some(Vec::new());
        }
        let Ok(entries) = std::fs::read_dir(&results) else {
            return Some(Vec::new());
        };
        let mut reports: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| suffix_match(name, "TEST-*.xml"))
            })
            .collect();
        reports.sort();
        let failed: Vec<PathBuf> = reports
            .into_iter()
            .filter(|report| has_failed_testcase(report))
            .collect();
        if failed.is_empty() {
            return Some(Vec::new());
        }
        for report in failed {
            let Ok(relative) = report.strip_prefix(root) else {
                return Some(Vec::new());
            };
            let relative = relative_posix(relative);
            if seen.insert(relative.clone()) {
                found.push(relative);
            }
        }
    }
    Some(found)
}

/// The failed test files named by a command's output, in first-seen order.
pub fn parse_failed_test_files(output: &str, repo_dir: &Path) -> Vec<String> {
    let root = crate::os::fs::resolve(repo_dir);
    let text = strip_ansi(output);
    if let Some(gradle) = gradle_failed_reports(&text, &root) {
        return gradle;
    }
    let mut candidates = Vec::new();
    for raw in candidate_test_at(&text) {
        candidates.push((raw, false));
    }
    for raw in candidate_cross(&text) {
        candidates.push((raw, false));
    }
    for raw in candidate_file_url(&text) {
        candidates.push((raw, true));
    }
    for raw in candidate_pytest(&text) {
        candidates.push((raw, false));
    }
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for (raw, needs_test_name) in candidates {
        if raw.contains('\0') {
            continue;
        }
        let joined = root.join(&raw);
        let resolved = crate::os::fs::resolve(&joined);
        let Ok(relative) = resolved.strip_prefix(&root) else {
            continue;
        };
        if !resolved.is_file() {
            continue;
        }
        let relative = relative_posix(relative);
        if relative.is_empty() || (needs_test_name && !looks_like_test(&relative)) {
            continue;
        }
        if seen.insert(relative.clone()) {
            found.push(relative);
        }
    }
    found
}
