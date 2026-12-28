//! Path patterns as Python 3.13 `PurePosixPath.full_match` and `match` read them.

use std::collections::HashMap;

const SLASH: u32 = '/' as u32;
const STAR: u32 = '*' as u32;
const OPEN: u32 = '[' as u32;
const CLOSE: u32 = ']' as u32;
const BANG: u32 = '!' as u32;
const HYPHEN: u32 = '-' as u32;
const DOT: u32 = '.' as u32;

/// Decode bytes as Python's `os.fsdecode`: invalid bytes become low surrogates, one by one.
fn decode_tokens(bytes: &[u8]) -> Vec<u32> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match std::str::from_utf8(&bytes[at..]) {
            Ok(rest) => {
                out.extend(rest.chars().map(|found| found as u32));
                break;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                if valid > 0 {
                    let prefix = std::str::from_utf8(&bytes[at..at + valid]).expect("valid prefix");
                    out.extend(prefix.chars().map(|found| found as u32));
                    at += valid;
                }
                match error.error_len() {
                    Some(length) => {
                        for &byte in &bytes[at..at + length] {
                            out.push(0xDC00 + u32::from(byte));
                        }
                        at += length;
                    }
                    None => {
                        for &byte in &bytes[at..] {
                            out.push(0xDC00 + u32::from(byte));
                        }
                        break;
                    }
                }
            }
        }
    }
    out
}

fn str_tokens(text: &str) -> Vec<u32> {
    text.chars().map(|found| found as u32).collect()
}

fn lower_tokens(tokens: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(tokens.len());
    for &code in tokens {
        match char::from_u32(code) {
            Some(ch) => out.extend(ch.to_lowercase().map(|found| found as u32)),
            None => out.push(code),
        }
    }
    out
}

fn normalize(tokens: &[u32]) -> Vec<u32> {
    let mut root = Vec::new();
    let mut at = 0;
    if tokens.first() == Some(&SLASH) {
        if tokens.len() >= 2 && tokens[1] == SLASH && (tokens.len() == 2 || tokens[2] != SLASH) {
            root.extend_from_slice(&[SLASH, SLASH]);
            at = 2;
        } else {
            root.push(SLASH);
            at = 1;
            while at < tokens.len() && tokens[at] == SLASH {
                at += 1;
            }
        }
    }
    let rest = &tokens[at..];
    let mut out = root;
    let mut first = true;
    for part in rest.split(|code| *code == SLASH) {
        if part.is_empty() || part == [DOT] {
            continue;
        }
        if !first {
            out.push(SLASH);
        }
        out.extend_from_slice(part);
        first = false;
    }
    out
}

fn root_len(tokens: &[u32]) -> usize {
    if tokens.first() != Some(&SLASH) {
        0
    } else if tokens.get(1) == Some(&SLASH) {
        2
    } else {
        1
    }
}

fn body_segments(tokens: &[u32]) -> Vec<&[u32]> {
    let body = &tokens[root_len(tokens)..];
    if body.is_empty() {
        Vec::new()
    } else {
        body.split(|code| *code == SLASH)
            .filter(|part| !part.is_empty())
            .collect()
    }
}

#[derive(Debug, Clone)]
enum ClassItem {
    Literal(u32),
    Range(u32, u32),
}

#[derive(Debug, Clone)]
enum Token {
    Literal(u32),
    Slash,
    AnyNotSlash,
    StarNotSlash,
    StarPlusNotSlash,
    StarDirs,
    StarAll,
    Class {
        negated: bool,
        items: Vec<ClassItem>,
        empty: bool,
    },
}

fn parse_class(segment: &[u32], start: usize) -> Option<(usize, Token)> {
    let length = segment.len();
    let mut end = start;
    if end < length && segment[end] == BANG {
        end += 1;
    }
    if end < length && segment[end] == CLOSE {
        end += 1;
    }
    while end < length && segment[end] != CLOSE {
        end += 1;
    }
    if end >= length {
        return None;
    }
    let stuff = &segment[start..end];
    let negated = stuff.first() == Some(&BANG);
    let content = if negated { &stuff[1..] } else { stuff };
    let mut items = Vec::new();
    if content.contains(&HYPHEN) {
        // Match `fnmatch._translate` splitting on hyphen, moving invalid ranges into their
        // neighbours, and then reading the joined chunks as a regular expression class.
        let length = content.len();
        let mut chunks: Vec<Vec<u32>> = Vec::new();
        let mut cursor = 0;
        let mut search = 1;
        loop {
            if search >= length {
                break;
            }
            let Some(found) = content[search..]
                .iter()
                .position(|code| *code == HYPHEN)
                .map(|offset| search + offset)
            else {
                break;
            };
            chunks.push(content[cursor..found].to_vec());
            cursor = found + 1;
            search = found + 3;
        }
        let chunk = content[cursor..].to_vec();
        if !chunk.is_empty() {
            chunks.push(chunk);
        } else if let Some(last) = chunks.last_mut() {
            last.push(HYPHEN);
        }
        for index in (1..chunks.len()).rev() {
            let (Some(previous), Some(current)) = (
                chunks[index - 1].last().copied(),
                chunks[index].first().copied(),
            ) else {
                continue;
            };
            if previous > current {
                chunks[index - 1].pop();
                let rest = chunks[index][1..].to_vec();
                chunks[index - 1].extend(rest);
                chunks.remove(index);
            }
        }
        enum Piece {
            Code(u32),
            Hyphen,
        }
        let mut pieces = Vec::new();
        for (index, chars) in chunks.iter().enumerate() {
            for &code in chars {
                pieces.push(Piece::Code(code));
            }
            if index + 1 < chunks.len() {
                pieces.push(Piece::Hyphen);
            }
        }
        let mut at = 0;
        while at < pieces.len() {
            if at + 2 < pieces.len()
                && let (Piece::Code(low), Piece::Hyphen, Piece::Code(high)) =
                    (&pieces[at], &pieces[at + 1], &pieces[at + 2])
            {
                items.push(ClassItem::Range(*low, *high));
                at += 3;
                continue;
            }
            match &pieces[at] {
                Piece::Code(code) => items.push(ClassItem::Literal(*code)),
                Piece::Hyphen => items.push(ClassItem::Literal(HYPHEN)),
            }
            at += 1;
        }
    } else {
        for &code in content {
            items.push(ClassItem::Literal(code));
        }
    }
    Some((
        end + 1,
        Token::Class {
            negated,
            empty: items.is_empty(),
            items,
        },
    ))
}

fn compile_segment(segment: &[u32], out: &mut Vec<Token>) {
    let mut at = 0;
    while at < segment.len() {
        let code = segment[at];
        at += 1;
        match char::from_u32(code) {
            Some('*') => {
                if !matches!(out.last(), Some(Token::StarNotSlash)) {
                    out.push(Token::StarNotSlash);
                }
                while at < segment.len() && segment[at] == STAR {
                    at += 1;
                }
            }
            Some('?') => out.push(Token::AnyNotSlash),
            Some('[') => {
                if let Some((next, token)) = parse_class(segment, at) {
                    out.push(token);
                    at = next;
                } else {
                    out.push(Token::Literal(OPEN));
                }
            }
            _ => out.push(Token::Literal(code)),
        }
    }
}

fn compile_pattern(tokens: &[u32]) -> Vec<Token> {
    let root = root_len(tokens);
    let segments = body_segments(tokens);
    let mut out = vec![Token::Slash; root];
    for (index, segment) in segments.iter().enumerate() {
        let last = index + 1 == segments.len();
        if *segment == [STAR] {
            out.push(Token::StarPlusNotSlash);
            if !last {
                out.push(Token::Slash);
            }
        } else if *segment == [STAR, STAR] {
            if last {
                out.push(Token::StarAll);
            } else if segments
                .get(index + 1)
                .is_none_or(|next| *next != &[STAR, STAR][..])
            {
                out.push(Token::StarDirs);
            }
        } else {
            compile_segment(segment, &mut out);
            if !last {
                out.push(Token::Slash);
            }
        }
    }
    out
}

fn class_has(token: &Token, code: u32) -> bool {
    let Token::Class {
        negated,
        items,
        empty,
    } = token
    else {
        unreachable!("called on a class");
    };
    let contained = if *empty {
        false
    } else {
        items.iter().any(|item| match item {
            ClassItem::Literal(wanted) => *wanted == code,
            ClassItem::Range(low, high) => *low <= code && code <= *high,
        })
    };
    if *negated { !contained } else { contained }
}

fn match_tokens(path: &[u32], pattern: &[Token]) -> bool {
    fn visit(
        path: &[u32],
        pattern: &[Token],
        pi: usize,
        ti: usize,
        seen: &mut HashMap<(usize, usize), bool>,
    ) -> bool {
        if let Some(found) = seen.get(&(pi, ti)) {
            return *found;
        }
        let answer = if pi == pattern.len() {
            ti == path.len()
        } else {
            match &pattern[pi] {
                Token::Literal(wanted) => {
                    path.get(ti) == Some(wanted) && visit(path, pattern, pi + 1, ti + 1, seen)
                }
                Token::Slash => {
                    path.get(ti) == Some(&SLASH) && visit(path, pattern, pi + 1, ti + 1, seen)
                }
                Token::AnyNotSlash => {
                    path.get(ti).is_some_and(|code| *code != SLASH)
                        && visit(path, pattern, pi + 1, ti + 1, seen)
                }
                Token::StarNotSlash => {
                    visit(path, pattern, pi + 1, ti, seen)
                        || (path.get(ti).is_some_and(|code| *code != SLASH)
                            && visit(path, pattern, pi, ti + 1, seen))
                }
                Token::StarPlusNotSlash => {
                    path.get(ti).is_some_and(|code| *code != SLASH)
                        && (visit(path, pattern, pi + 1, ti + 1, seen)
                            || visit(path, pattern, pi, ti + 1, seen))
                }
                Token::StarDirs => {
                    if visit(path, pattern, pi + 1, ti, seen) {
                        true
                    } else {
                        let mut end = ti + 2;
                        let mut found = false;
                        while end <= path.len() {
                            if path[end - 1] == SLASH && visit(path, pattern, pi + 1, end, seen) {
                                found = true;
                                break;
                            }
                            end += 1;
                        }
                        found
                    }
                }
                Token::StarAll => {
                    (ti..=path.len()).any(|end| visit(path, pattern, pi + 1, end, seen))
                }
                Token::Class { .. } => {
                    path.get(ti)
                        .is_some_and(|code| class_has(&pattern[pi], *code))
                        && visit(path, pattern, pi + 1, ti + 1, seen)
                }
            }
        };
        seen.insert((pi, ti), answer);
        answer
    }
    visit(path, pattern, 0, 0, &mut HashMap::new())
}

pub(crate) fn full_match_bytes(path: &[u8], pattern: &str, lower: bool) -> bool {
    let mut path_tokens = normalize(&decode_tokens(path));
    let mut pattern_tokens = normalize(&str_tokens(pattern));
    if lower {
        path_tokens = lower_tokens(&path_tokens);
        pattern_tokens = lower_tokens(&pattern_tokens);
    }
    let compiled = compile_pattern(&pattern_tokens);
    match_tokens(&path_tokens, &compiled)
}

fn segment_match(path: &[u32], pattern: &[u32]) -> bool {
    let mut compiled = Vec::new();
    compile_segment(pattern, &mut compiled);
    match_tokens(path, &compiled)
}

/// `PurePosixPath(path).match(pattern)` for a relative pattern.
pub(crate) fn suffix_match(path: &str, pattern: &str) -> bool {
    let path_tokens = normalize(&str_tokens(path));
    let pattern_tokens = normalize(&str_tokens(pattern));
    if root_len(&pattern_tokens) != 0 {
        return full_match_bytes(path.as_bytes(), pattern, false);
    }
    let path_segments = body_segments(&path_tokens);
    let pattern_segments = body_segments(&pattern_tokens);
    if pattern_segments.is_empty() || path_segments.len() < pattern_segments.len() {
        return false;
    }
    let from = path_segments.len() - pattern_segments.len();
    path_segments[from..]
        .iter()
        .zip(pattern_segments.iter())
        .all(|(path_segment, pattern_segment)| segment_match(path_segment, pattern_segment))
}

pub fn path_matches(path: &str, patterns: &[String]) -> bool {
    patterns
        .iter()
        .any(|pattern| full_match_bytes(path.as_bytes(), pattern, false))
}

pub fn path_protected(path: &str, patterns: &[String]) -> bool {
    patterns
        .iter()
        .any(|pattern| full_match_bytes(path.as_bytes(), pattern, true))
}

pub fn repo_path_matches(path: &crate::types::RepoPath, patterns: &[String]) -> bool {
    patterns
        .iter()
        .any(|pattern| full_match_bytes(path.as_bytes(), pattern, false))
}

pub fn repo_path_protected(path: &crate::types::RepoPath, patterns: &[String]) -> bool {
    patterns
        .iter()
        .any(|pattern| full_match_bytes(path.as_bytes(), pattern, true))
}

pub fn is_package_json(path: &crate::types::RepoPath) -> bool {
    let tokens = normalize(&decode_tokens(path.as_bytes()));
    let root = root_len(&tokens);
    let body = &tokens[root..];
    if body.is_empty() {
        return false;
    }
    let name = match body.iter().rposition(|code| *code == SLASH) {
        Some(at) => &body[at + 1..],
        None => body,
    };
    let lower = lower_tokens(name);
    lower == str_tokens("package.json")
}

pub fn is_package_json_str(path: &str) -> bool {
    is_package_json(&crate::types::RepoPath::new(path.as_bytes().to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globstar_alone_matches_absolute_and_root_paths() {
        for pattern in ["**", "**/", "**//", "**/**"] {
            for path in ["/a", "/", "//", "/a/b", "a", "a/b", ""] {
                assert!(
                    full_match_bytes(path.as_bytes(), pattern, false),
                    "{path:?} matches {pattern:?}"
                );
            }
        }
        for path in ["/", "//", "/a", "//a", "/a/b"] {
            assert!(full_match_bytes(path.as_bytes(), "/**", false));
        }
        assert!(!full_match_bytes(b"a", "/**", false));
        assert!(full_match_bytes(b"//", "//**", false));
        assert!(full_match_bytes(b"//a", "//**", false));
        assert!(!full_match_bytes(b"/a", "//**", false));
        assert!(!full_match_bytes(b"/a", "**/a", false));
        assert!(full_match_bytes(b"//a", "**/a", false));
        assert!(full_match_bytes(b"/a", "/**/*", false));
        assert!(!full_match_bytes(b"//a", "/**/*", false));
    }
}
