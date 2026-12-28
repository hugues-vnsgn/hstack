//! Which test files failed, from command output and Gradle XML reports.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use quick_xml::events::{BytesStart, Event};
use quick_xml::name::{NamespaceResolver, ResolveResult};
use quick_xml::reader::NsReader;

use crate::text::pattern::{GaveUp, Groups, Pattern, SPACE, WORD};

use super::paths::suffix_match;

const GRADLE_TEST_FAILURE: &str = "> There were failing tests.";
const MAX_REPORT_BYTES: u64 = 16 * 1024 * 1024;

static ANSI: LazyLock<Pattern> = LazyLock::new(|| Pattern::new(r"\x1b\[[0-9;?]*[A-Za-z]"));
static TEST_AT: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(&format!(
        r"(?<![{WORD}])test at (?:file://)?([^{SPACE}]+?):\d+:\d+"
    ))
});
static CROSS: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(&format!("\\x{{2716}}[{SPACE}]+([^{SPACE}]+)")));
static FILE_URL: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(&format!(r"file://([^{SPACE}]+?):\d+:\d+")));
static PYTEST_FAILED: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(&format!(
        r"(?m)^(?:FAILED|ERROR) ([^{SPACE}]+?\.py)(?:::|[{SPACE}]|$)"
    ))
});
static TEST_NAME: LazyLock<Pattern> =
    LazyLock::new(|| Pattern::new(r"(^|[._-])(test|spec)s?([._-]|$)"));
static GRADLE_FAILURE: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(&format!(
        r"(?m)^\* What went wrong:\n(?:Execution failed for task '(:[{WORD}.:-]+)'(?: \(registered by [^)\n]*\))?\.\n)?(.*)$"
    ))
});

fn strip_ansi(text: &str) -> Result<String, GaveUp> {
    let mut out = String::with_capacity(text.len());
    let mut copy = 0;
    let mut from = 0;
    while let Some(found) = ANSI.find(text, from)? {
        out.push_str(&text[copy..found.start]);
        copy = found.end;
        from = found.end;
        if found.end == found.start {
            let Some(ch) = text[from..].chars().next() else {
                break;
            };
            from += ch.len_utf8();
        }
    }
    out.push_str(&text[copy..]);
    Ok(out)
}

fn walk_groups(
    pattern: &Pattern,
    text: &str,
    mut visit: impl FnMut(&Groups<'_>, std::ops::Range<usize>),
) -> Result<(), GaveUp> {
    let mut groups = pattern.groups();
    let mut from = 0;
    loop {
        let Some(whole) = groups.find(text, from)? else {
            return Ok(());
        };
        let next = if whole.end == from {
            let Some(ch) = text[from..].chars().next() else {
                return Ok(());
            };
            from + ch.len_utf8()
        } else {
            whole.end
        };
        visit(&groups, whole);
        from = next;
    }
}

fn group_matches(pattern: &Pattern, text: &str) -> Result<Vec<String>, GaveUp> {
    let mut found = Vec::new();
    walk_groups(pattern, text, |groups, _| {
        if let Some(place) = groups.get(1) {
            found.push(text[place].to_owned());
        }
    })?;
    Ok(found)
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

fn looks_like_test(relative: &str) -> Result<bool, GaveUp> {
    let parts: Vec<&str> = relative
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let Some((file, directories)) = parts.split_last() else {
        return Ok(false);
    };
    if directories
        .iter()
        .any(|part| matches!(*part, "test" | "tests" | "__tests__"))
    {
        return Ok(true);
    }
    Ok(TEST_NAME.find(file, 0)?.is_some())
}

fn utf8_declaration(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("<?xml") else {
        return true;
    };
    let Some(end) = rest.find("?>") else {
        return true;
    };
    let header = rest[..end].to_ascii_lowercase();
    let Some(at) = header.find("encoding") else {
        return true;
    };
    let tail = &header[at + "encoding".len()..];
    let Some(equals) = tail.find('=') else {
        return true;
    };
    let tail = tail[equals + 1..].trim_start();
    let quote = tail.chars().next();
    if !matches!(quote, Some('"' | '\'')) {
        return true;
    }
    let Some(quote) = quote else {
        return true;
    };
    let tail = &tail[quote.len_utf8()..];
    let Some(end) = tail.find(quote) else {
        return true;
    };
    matches!(&tail[..end], "utf-8" | "utf8")
}

fn valid_attributes(resolver: &NamespaceResolver, start: &BytesStart<'_>) -> bool {
    for attribute in start.attributes() {
        let Ok(attribute) = attribute else {
            return false;
        };
        if matches!(
            resolver.resolve_attribute(attribute.key).0,
            ResolveResult::Unknown(_)
        ) {
            return false;
        }
    }
    true
}

fn has_failed_testcase(report: &Path) -> bool {
    let Ok(metadata) = std::fs::symlink_metadata(report) else {
        return true;
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return true;
    }
    if metadata.len() > MAX_REPORT_BYTES {
        return true;
    }
    let Ok(file) = std::fs::File::open(report) else {
        return true;
    };
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    let Ok(_) = file.take(MAX_REPORT_BYTES + 1).read_to_end(&mut bytes) else {
        return true;
    };
    if bytes.len() as u64 > MAX_REPORT_BYTES {
        return true;
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return true;
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if !utf8_declaration(text) {
        return true;
    }
    let mut reader = NsReader::from_str(text);
    let mut in_testcase: Vec<bool> = Vec::new();
    let mut seen_root = false;
    let mut seen_declaration = false;
    loop {
        let (namespace, event) = match reader.read_resolved_event() {
            Ok(pair) => pair,
            Err(_) => return true,
        };
        match event {
            Event::DocType(_) => return true,
            Event::Start(start) => {
                let unknown = matches!(namespace, ResolveResult::Unknown(_));
                let unbound = matches!(namespace, ResolveResult::Unbound);
                if unknown || !valid_attributes(reader.resolver(), &start) {
                    return true;
                }
                if in_testcase.is_empty() {
                    if seen_root {
                        return true;
                    }
                    seen_root = true;
                }
                let local = start.local_name().into_inner();
                if unbound
                    && matches!(local, "failure" | "error")
                    && in_testcase.last() == Some(&true)
                {
                    return true;
                }
                in_testcase.push(unbound && local == "testcase");
            }
            Event::Empty(start) => {
                let unknown = matches!(namespace, ResolveResult::Unknown(_));
                let unbound = matches!(namespace, ResolveResult::Unbound);
                if unknown || !valid_attributes(reader.resolver(), &start) {
                    return true;
                }
                if in_testcase.is_empty() {
                    if seen_root {
                        return true;
                    }
                    seen_root = true;
                }
                let local = start.local_name().into_inner();
                if unbound
                    && matches!(local, "failure" | "error")
                    && in_testcase.last() == Some(&true)
                {
                    return true;
                }
            }
            Event::End(_) => {
                if matches!(namespace, ResolveResult::Unknown(_)) || in_testcase.pop().is_none() {
                    return true;
                }
            }
            Event::Text(text) => {
                if in_testcase.is_empty()
                    && !text
                        .as_ref()
                        .bytes()
                        .all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
                {
                    return true;
                }
            }
            Event::CData(_) => {
                if in_testcase.is_empty() {
                    return true;
                }
            }
            Event::GeneralRef(reference) => {
                if in_testcase.is_empty() {
                    return true;
                }
                match reference.resolve_char_ref() {
                    Ok(Some(_)) => {}
                    Ok(None) => {
                        if !matches!(reference.as_ref(), "amp" | "lt" | "gt" | "quot" | "apos") {
                            return true;
                        }
                    }
                    Err(_) => return true,
                }
            }
            Event::Decl(_) => {
                if seen_declaration || seen_root || !in_testcase.is_empty() {
                    return true;
                }
                seen_declaration = true;
            }
            Event::Eof => break,
            Event::Comment(_) | Event::PI(_) => {}
        }
    }
    !in_testcase.is_empty() || !seen_root
}

struct GradleFailure {
    task: Option<String>,
    cause: String,
}

fn gradle_failures(text: &str) -> Result<Vec<GradleFailure>, GaveUp> {
    let mut failures = Vec::new();
    walk_groups(&GRADLE_FAILURE, text, |groups, _| {
        let task = groups.get(1).map(|place| text[place].to_owned());
        let cause = groups
            .get(2)
            .map(|place| text[place].to_owned())
            .unwrap_or_default();
        failures.push(GradleFailure { task, cause });
    })?;
    Ok(failures)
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

fn gradle_failed_reports(text: &str, root: &Path) -> Result<Option<Vec<String>>, GaveUp> {
    let failures = gradle_failures(text)?;
    if failures.is_empty() {
        return Ok(None);
    }
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for failure in failures {
        let Some(task) = failure.task else {
            return Ok(Some(Vec::new()));
        };
        if task.is_empty() || !failure.cause.starts_with(GRADLE_TEST_FAILURE) {
            return Ok(Some(Vec::new()));
        }
        let Some(colon) = task.rfind(':') else {
            return Ok(Some(Vec::new()));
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
            return Ok(Some(Vec::new()));
        }
        let Ok(entries) = std::fs::read_dir(&results) else {
            return Ok(Some(Vec::new()));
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
            return Ok(Some(Vec::new()));
        }
        for report in failed {
            let Ok(relative) = report.strip_prefix(root) else {
                return Ok(Some(Vec::new()));
            };
            let relative = relative_posix(relative);
            if seen.insert(relative.clone()) {
                found.push(relative);
            }
        }
    }
    Ok(Some(found))
}

/// The failed test files named by a command's output, in first-seen order.
pub fn parse_failed_test_files(output: &str, repo_dir: &Path) -> Vec<String> {
    let root = crate::os::fs::resolve(repo_dir);
    let Ok(text) = strip_ansi(output) else {
        return Vec::new();
    };
    let gradle = match gradle_failed_reports(&text, &root) {
        Ok(gradle) => gradle,
        Err(GaveUp) => return Vec::new(),
    };
    if let Some(gradle) = gradle {
        return gradle;
    }
    let mut candidates = Vec::new();
    let Ok(found) = group_matches(&TEST_AT, &text) else {
        return Vec::new();
    };
    for raw in found {
        candidates.push((raw, false));
    }
    let Ok(found) = group_matches(&CROSS, &text) else {
        return Vec::new();
    };
    for raw in found {
        candidates.push((raw, false));
    }
    let Ok(found) = group_matches(&FILE_URL, &text) else {
        return Vec::new();
    };
    for raw in found {
        candidates.push((unquote(&raw), true));
    }
    let Ok(found) = group_matches(&PYTEST_FAILED, &text) else {
        return Vec::new();
    };
    for raw in found {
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
        if relative.is_empty() {
            continue;
        }
        if needs_test_name {
            let Ok(looks_like) = looks_like_test(&relative) else {
                return Vec::new();
            };
            if !looks_like {
                continue;
            }
        }
        if seen.insert(relative.clone()) {
            found.push(relative);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::os::testing::make_link;

    const GRADLE: &str = "* What went wrong:\nExecution failed for task ':core:test'.\n\
                        > There were failing tests.\n";

    #[test]
    fn a_report_over_the_limit_or_with_a_document_type_counts_as_failed() {
        let folder = tempfile::tempdir().unwrap();
        let big = folder.path().join("big.xml");
        fs::write(&big, b"").unwrap();
        fs::OpenOptions::new()
            .write(true)
            .open(&big)
            .unwrap()
            .set_len(MAX_REPORT_BYTES + 1)
            .unwrap();
        assert!(has_failed_testcase(&big));
        let doctype = folder.path().join("doctype.xml");
        fs::write(
            &doctype,
            "<!DOCTYPE a [<!ENTITY e \"x\">]><testsuite><testcase>&e;</testcase></testsuite>",
        )
        .unwrap();
        assert!(has_failed_testcase(&doctype));
    }

    #[test]
    fn a_linked_report_is_not_followed() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let reports = root.join("core/build/test-results/test");
        fs::create_dir_all(&reports).unwrap();
        let target = root.join("target.xml");
        fs::write(&target, "<testsuite><testcase/></testsuite>").unwrap();
        make_link(&target, &reports.join("TEST-a.xml"));
        assert_eq!(
            parse_failed_test_files(GRADLE, root),
            ["core/build/test-results/test/TEST-a.xml"]
        );
    }

    #[test]
    fn a_pattern_that_gives_up_returns_no_files() {
        let folder = tempfile::tempdir().unwrap();
        let tests = folder.path().join("tests");
        fs::create_dir_all(&tests).unwrap();
        fs::write(tests.join("a.test.ts"), "x\n").unwrap();
        fs::write(tests.join("b.test.ts"), "x\n").unwrap();
        let output = format!(
            "file://tests/a.test.ts:1:1 file://{} ✖ tests/b.test.ts",
            "a".repeat(11_000_000)
        );
        assert!(parse_failed_test_files(&output, folder.path()).is_empty());
    }
}
