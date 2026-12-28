//! Hiding the paths of this computer, before a text goes to GitHub.
//!
//! From `factory/private_paths.py`. A path below a home folder, a temporary folder or the hStack
//! home becomes `[path]`. A pattern such as `src/**/*.ts`, a web address and a path inside a repo
//! stay.

use std::path::{Path, PathBuf};

use crate::os;
use crate::text::pattern::{GaveUp, Pattern, SPACE, WORD, any_case};
use crate::text::redact::{ODD, Span, lines_that_show};
use crate::types::HstackHome;

/// What stands in the place of a private path.
const HIDDEN: &str = "[path]";

/// An HTML tag that can stand without a closing tag right after its text.
const TAG: &str = "a|abbr|b|bdo|blockquote|br|caption|cite|code|dd|del|details|dfn|div|dl|dt|em\
    |figcaption|figure|h[1-6]|hr|i|img|ins|kbd|li|mark|ol|p|picture|pre|q|rp|rt|ruby|s|samp|small\
    |span|strike|strong|sub|summary|sup|table|tbody|td|tfoot|th|thead|tr|tt|u|ul|wbr";

/// A slash after any of these continues a repo path, such as `src/tmp/x`, and `://` starts a URL.
const START: &str = r"(?<![0-9A-Za-z_./\\%)\]}])(?!(?<=:)//)";

const PREFIX: &str = r"(?:file://(?:localhost)?|-[A-Z]|/+System/+Volumes/+Data|/+mnt/+[a-z])?";

/// Knows the folders of the user who runs hStack, and hides what lies in them.
#[derive(Debug, Clone)]
pub struct PathHider {
    /// Finds private paths, and in group 1 what stays although it holds one.
    strict: Pattern,
    /// Finds a private path in the middle of a word too.
    loose: Pattern,
}

impl PathHider {
    /// For the user who runs hStack. An unknown user home or a relative `TMPDIR` counts as none.
    pub fn new(hstack_home: &HstackHome) -> Self {
        let both = |path: PathBuf| [path.clone(), os::fs::resolve(&path)];
        let mut homes = Vec::new();
        if let Ok(user_home) = os::user::home() {
            homes.extend(both(user_home));
        }
        homes.extend(both(hstack_home.root().to_owned()));
        let temporary = std::env::var_os("TMPDIR").map(PathBuf::from);
        let temporary = temporary.filter(|path| path.is_absolute()).map(both);
        Self::knowing(&homes, temporary.as_ref().map_or(&[], |both| both))
    }

    /// For the given folders, so that a test does not depend on the computer it runs on. It follows
    /// no link, so a folder with two names counts only under the given one.
    pub fn for_folders(user_home: &Path, hstack_home: &Path, temporary: Option<&Path>) -> Self {
        let homes = [user_home.to_owned(), hstack_home.to_owned()];
        let temporary: Vec<PathBuf> = temporary.map(Path::to_owned).into_iter().collect();
        Self::knowing(&homes, &temporary)
    }

    /// Of each folder only the absolute form counts, and none may be the root.
    fn knowing(homes: &[PathBuf], temporary: &[PathBuf]) -> Self {
        let homes: Vec<String> = homes.iter().filter_map(|home| folder(home)).collect();
        let known = os::fs::TEMPORARY_FOLDERS.map(PathBuf::from);
        let temporary: Vec<String> = known
            .iter()
            .chain(temporary)
            .filter_map(|t| folder(t))
            .collect();

        let end = format!(r"(?!\.?[{WORD}-])");
        let child = format!(r"/+[.@+-]?[{WORD}]");
        let drive = format!(r"[A-Za-z]:[\\/]+{}[\\/]+[{WORD}]", any_case("users"));
        let variable = format!(r"\$(?:HOME|\{{HOME\}}){child}");
        let own: Vec<String> = homes.iter().map(|home| format!("{home}{end}")).collect();
        let below_temporary: Vec<String> =
            temporary.iter().map(|t| format!("{t}{child}")).collect();

        // A slash after `*` continues a glob, unless the same stars close it as Markdown emphasis.
        // In a glob the stars differ or the path goes on after them, as in `**/tmp/x*.ts`.
        let text = format!(r"[^\n*]*[^{SPACE}*/]");
        let closed = format!(r"(?!\.?[{WORD}/{{*-])");
        let not_glob = format!(
            r"(?:(?<!\*)|(?<=\*\*)(?={text}\*\*++{closed})|(?<!\*\*)(?<=\*)(?={text}\*{closed}))"
        );
        // A space stays inside the path only when the next word is a folder, as in
        // `Application Support/`. The path does not end with one of the closing characters.
        let closing = r".!?)\]}";
        let rest = format!(
            r#"(?:[{closing}]*+(?:\\[ ]|[^{SPACE}"'`<>|*:;,{closing}]|[ ](?=[^{SPACE}/"'`:]+/)))*+"#
        );

        // A web address or a path after a placeholder, such as `<repo>`, is no local path, unless
        // it is in our own home. A U+FFFD ends it, because something else may stand behind that.
        let web = any_case("https?");
        let tag = any_case(&format!("(?:{TAG})>"));
        let placed = format!(r"<(?!{tag})[{WORD}.-]+>(?!{})/", own.join("|"));
        let keep = format!(r#"((?:{web}://|{placed})[^{SPACE}"'`<>()\[\]{{}}|,;*\x{{fffd}}]*)"#);
        // After `@` a path in `/home` or `/root` is an import alias, such as `@/home/page`.
        let anywhere = [
            format!("/+Users/+[{WORD}]"),
            format!("(?<!@)/+home/+[{WORD}]"),
            format!("(?<!@)/+root{end}"),
        ];
        let rooted = [&anywhere[..], &own, &below_temporary].concat().join("|");
        let private = [
            format!("{START}{not_glob}{PREFIX}(?:{rooted})"),
            format!("(?<![0-9A-Za-z_]){drive}"),
            format!("{START}~{child}"),
            variable.clone(),
        ]
        .join("|");
        let strict = format!("{keep}|(?:{private}){rest}");

        let anywhere = [
            format!("/+Users/+[{WORD}]"),
            format!("/+home/+[{WORD}]"),
            "/+root".to_owned(),
        ];
        let folders = [&anywhere[..], &homes, &below_temporary].concat().join("|");
        // The first slash of a row is enough. To try each one takes too long.
        let loose =
            format!(r"(?:(?<!/)|(?=[f-])){PREFIX}(?:{folders})|{drive}|~{child}|{variable}");
        Self {
            strict: Pattern::new(&strict),
            loose: Pattern::new(&loose),
        }
    }

    /// The text with `[path]` in the place of each private path. A path that shows only without the
    /// U+FFFD characters of its line takes the whole line away. If a text is too much for the
    /// patterns, all of it goes away.
    pub fn hide(&self, text: &str) -> String {
        self.try_hide(text)
            .unwrap_or_else(|GaveUp| HIDDEN.to_owned())
    }

    /// Whether the text shows no private path.
    pub fn is_clean(&self, text: &str) -> bool {
        self.hide(text) == text
    }

    fn try_hide(&self, text: &str) -> Result<String, GaveUp> {
        let mut hidden = String::with_capacity(text.len());
        let mut pos = 0;
        for span in self.strict_spans(text)? {
            hidden.extend([&text[pos..span.start], HIDDEN]);
            pos = span.end;
        }
        hidden.push_str(&text[pos..]);
        if !text.contains(ODD) {
            return Ok(hidden);
        }
        let lines: Vec<String> = text.split('\n').map(str::to_owned).collect();
        let shown = lines_that_show(
            &lines,
            "\n",
            |seen| self.strict_spans(seen),
            |seen| self.loose_spans(seen),
        )?;
        let lines = hidden.split('\n').enumerate();
        let lines = lines.map(|(number, line)| match shown.contains(&number) {
            true => HIDDEN,
            false => line,
        });
        Ok(lines.collect::<Vec<_>>().join("\n"))
    }

    fn strict_spans(&self, text: &str) -> Result<Vec<Span>, GaveUp> {
        let mut spans = Vec::new();
        let mut groups = self.strict.groups();
        let mut pos = 0;
        while let Some(found) = groups.find(text, pos)? {
            pos = found.end;
            if groups.get(1).is_none() {
                spans.push(span(found.start, found.end));
            } else if is_closed_tag(&text[found.start..]) {
                pos = found.start + 1;
            }
        }
        Ok(spans)
    }

    fn loose_spans(&self, text: &str) -> Result<Vec<Span>, GaveUp> {
        let mut spans = Vec::new();
        let mut pos = 0;
        while let Some(found) = self.loose.find(text, pos)? {
            pos = found.end;
            spans.push(span(found.start, found.end));
        }
        Ok(spans)
    }
}

fn span(start: usize, end: usize) -> Span {
    Span {
        start,
        secret: start,
        end,
    }
}

/// The pattern for a folder, which may have more than one slash between two names.
fn folder(path: &Path) -> Option<String> {
    let path: PathBuf = path.components().collect();
    let is_known = path.is_absolute() && path.parent().is_some();
    is_known.then(|| pcre2::escape(&path.to_string_lossy()).replace('/', "/+"))
}

/// Whether the text starts with a tag that closes right after its text, as in `<x>...</x>`. Then it
/// is no placeholder.
///
/// This is no part of the pattern, because PCRE2 compares two names in another way than Python.
fn is_closed_tag(text: &str) -> bool {
    let Some((name, rest)) = text.strip_prefix('<').and_then(|tag| tag.split_once('>')) else {
        return false;
    };
    let Some((_, closing)) = rest.split_once('<') else {
        return false;
    };
    let Some((other, _)) = closing
        .strip_prefix('/')
        .and_then(|tag| tag.split_once('>'))
    else {
        return false;
    };
    name.chars().map(lower).eq(other.chars().map(lower))
}

/// The lowercase letter as Python's `re` compares it, always a single one.
fn lower(ch: char) -> char {
    if ch == 'İ' {
        return 'i';
    }
    ch.to_lowercase().next().unwrap_or(ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hider(user_home: &str, hstack_home: &str, temporary: Option<&str>) -> PathHider {
        PathHider::for_folders(
            user_home.as_ref(),
            hstack_home.as_ref(),
            temporary.map(Path::new),
        )
    }

    #[test]
    fn the_folders_of_the_user_are_private_wherever_they_are() {
        let hider = hider("/opt/My Robin", "/srv/h.stack/", Some("/scratch"));
        let text =
            "/opt/My Robin/x, /srv//h.stack /srv/h.stack-docs /srv/hxstack /scratch/a /scratch";
        assert_eq!(
            hider.hide(text),
            "[path], [path] /srv/h.stack-docs /srv/hxstack [path] /scratch"
        );
        assert!(!hider.is_clean(text));
        assert!(hider.is_clean("/srv/h.stack-docs and /tmp and src/tmp/x"));
    }

    #[test]
    #[ignore = "needs os::user::home and os::fs::resolve, which have no body on this branch"]
    fn the_folders_of_this_computer_are_private() {
        let hider = PathHider::new(&HstackHome::new("/srv/hstack".into()));
        let mut folders = vec![os::user::home().unwrap(), "/srv/hstack".into()];
        folders.extend(std::env::var_os("TMPDIR").map(PathBuf::from));
        for folder in folders {
            for spelling in [os::fs::resolve(&folder), folder] {
                let text = format!("see {}/x", spelling.display());
                assert_eq!(hider.hide(&text), "see [path]");
            }
        }
        assert!(hider.is_clean("see /srv/hstack-docs/x"));
    }

    #[test]
    fn a_folder_that_names_no_place_hides_nothing() {
        for (user_home, temporary) in [("/", Some("/")), ("home", Some("scratch")), ("", None)] {
            let hider = hider(user_home, "/", temporary);
            assert_eq!(
                hider.hide("/ /etc/x home scratch/x"),
                "/ /etc/x home scratch/x"
            );
            assert_eq!(hider.hide("<repo>/tmp/x /tmp/x"), "<repo>[path] [path]");
        }
    }

    #[test]
    fn tags_close_in_the_cases_that_python_knows() {
        let hider = hider("/Users/robin", "/Users/robin/.hstack", None);
        for (text, hidden) in [
            ("<x>/tmp/a</x>", "<x>[path]</x>"),
            ("<X1.y>/tmp/a</x1.Y>", "<X1.y>[path]</x1.Y>"),
            ("<İ>/tmp/a</i>", "<İ>[path]</i>"),
            ("<\u{212a}>/tmp/a</k>", "<\u{212a}>[path]</k>"),
            ("<x>/tmp/a</y>", "<x>/tmp/a</y>"),
            ("<x>/tmp/a</x", "<x>/tmp/a</x"),
            ("<xſ>/tmp/a</xs>", "<xſ>/tmp/a</xs>"),
            ("<ς>/tmp/a</σ>", "<ς>/tmp/a</σ>"),
            ("<lı>/tmp/a", "<lı>[path]"),
        ] {
            assert_eq!(hider.hide(text), hidden);
        }
    }

    #[test]
    fn a_text_that_is_too_much_goes_away_whole() {
        let hider = hider("/Users/robin", "/Users/robin/.hstack", None);
        let long = |length: usize| format!("see /Users/robin/{}", "a".repeat(length));
        assert_eq!(hider.hide(&long(1_000_000)), "see [path]");
        assert_eq!(hider.hide(&long(11_000_000)), "[path]");
        assert!(!hider.is_clean(&long(11_000_000)));
    }
}
