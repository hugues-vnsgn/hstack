//! Names and numbers that are valid from the moment they exist.

use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, SecondsFormat, SubsecRound, Utc};
use serde::{Serialize, Serializer};

use crate::pystr;
use crate::types::{TypesError, Vendor};

/// Gives a type that wraps a checked text the traits that a text has.
macro_rules! checked_text {
    ($name:ident, $error:ident, $is_valid:path) => {
        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.pad(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = TypesError;

            fn from_str(text: &str) -> Result<Self, TypesError> {
                if $is_valid(text) {
                    Ok(Self(text.to_owned()))
                } else {
                    Err(TypesError::$error(text.to_owned()))
                }
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.0)
            }
        }
    };
}

/// The name of a run: 1 to 64 letters, digits, `-` or `_`, with a letter or digit first.
///
/// So it is safe as a folder name and in a branch name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RunId(String);
checked_text!(RunId, RunId, is_run_id);

impl RunId {
    /// A new random name of 32 characters.
    pub fn random() -> Self {
        Self(uuid::Uuid::new_v4().simple().to_string())
    }

    /// The first characters, which the name of the run's branch shows.
    pub fn short(&self) -> &str {
        self.0.get(..8).unwrap_or(&self.0)
    }
}

fn is_run_id(text: &str) -> bool {
    text.len() <= 64
        && text.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

/// The full name of a Git commit: 40 or 64 lowercase hex digits.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CommitId(String);
checked_text!(CommitId, CommitId, is_commit_id);

fn is_commit_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64)
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// A name of lowercase letters and digits, in groups that one `-` or `_` joins.
///
/// Repos, work items and hidden test sets have such names, because each one is a file name too.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slug(String);
checked_text!(Slug, Slug, is_slug);

fn is_slug(text: &str) -> bool {
    text.split(['-', '_']).all(|group| {
        !group.is_empty()
            && group
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    })
}

/// The name of a GitHub account: 1 to 39 letters, digits or `-`, with a letter or digit first.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GithubLogin(String);
checked_text!(GithubLogin, GithubLogin, is_github_login);

fn is_github_login(text: &str) -> bool {
    text.len() <= 39
        && text.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// A repository on GitHub. It shows as `<owner>/<name>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GithubRepo {
    owner: GithubLogin,
    name: String,
}

impl GithubRepo {
    /// Checks both parts. A name that ends in `.` or `.git` or holds `..` gives `None`.
    pub fn new(owner: &str, name: &str) -> Option<Self> {
        let is_name = matches!(name.len(), 1..=100)
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
            && !name.contains("..")
            && !name.ends_with('.')
            && !name.to_ascii_lowercase().ends_with(".git");
        let owner = owner.parse().ok().filter(|_| is_name)?;
        Some(Self {
            owner,
            name: name.to_owned(),
        })
    }

    pub fn owner(&self) -> &GithubLogin {
        &self.owner
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The address that Git fetches from and pushes to.
    pub fn https_url(&self) -> String {
        format!("https://github.com/{self}.git")
    }

    /// Whether GitHub sees both as one repository. It ignores the case of a name.
    pub fn is_same_as(&self, other: &Self) -> bool {
        self.to_string().eq_ignore_ascii_case(&other.to_string())
    }
}

impl fmt::Display for GithubRepo {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}/{}", self.owner, self.name)
    }
}

/// The address of a GitHub issue, exactly `https://github.com/<owner>/<repo>/issues/<n>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueUrl {
    url: String,
    repo: GithubRepo,
    /// A text, because GitHub's numbers have no largest one.
    number: String,
}

impl IssueUrl {
    pub fn as_str(&self) -> &str {
        &self.url
    }

    /// The short form that GitHub turns into a link: `<owner>/<repo>#<n>`.
    pub fn reference(&self) -> String {
        format!("{}#{}", self.repo, self.number)
    }
}

impl FromStr for IssueUrl {
    type Err = TypesError;

    fn from_str(url: &str) -> Result<Self, TypesError> {
        let parse = || {
            let path = url.strip_prefix("https://github.com/")?;
            let mut parts = path.split('/');
            let repo = GithubRepo::new(parts.next()?, parts.next()?)?;
            let is_issue = parts.next()? == "issues";
            let number = parts.next()?;
            let is_number =
                number.bytes().all(|byte| byte.is_ascii_digit()) && !number.starts_with('0');
            let is_whole = is_issue && is_number && !number.is_empty() && parts.next().is_none();
            is_whole.then(|| Self {
                url: url.to_owned(),
                repo,
                number: number.to_owned(),
            })
        };
        parse().ok_or_else(|| TypesError::IssueUrl(url.to_owned()))
    }
}

/// The name of a model, whose vendor is known from how it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelName {
    name: String,
    vendor: Vendor,
}

impl ModelName {
    pub fn as_str(&self) -> &str {
        &self.name
    }

    pub fn vendor(&self) -> Vendor {
        self.vendor
    }
}

impl fmt::Display for ModelName {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.pad(&self.name)
    }
}

impl FromStr for ModelName {
    type Err = TypesError;

    fn from_str(name: &str) -> Result<Self, TypesError> {
        if name.contains(pystr::is_space) {
            return Err(TypesError::ModelSpace(name.to_owned()));
        }
        let vendor = match name.split_once('-') {
            Some(("claude", rest)) if !rest.is_empty() => Vendor::Anthropic,
            Some(("gemini", rest)) if !rest.is_empty() => Vendor::Google,
            _ => return Err(TypesError::ModelVendor(name.to_owned())),
        };
        Ok(Self {
            name: name.to_owned(),
            vendor,
        })
    }
}

/// A path below the top of a repository, as Git names it.
///
/// Git allows any bytes but NUL, so this may not be UTF-8. Give Git the bytes, and show a person or
/// the ledger the text, in which U+FFFD stands for each byte that is no text.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoPath(Vec<u8>);

impl RepoPath {
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The path with one U+FFFD for each byte that is no text, as 0.3.1 shows it. The standard
    /// library gives only one for the bytes of a cut-off character.
    pub fn to_text(&self) -> Cow<'_, str> {
        if let Ok(text) = std::str::from_utf8(&self.0) {
            return text.into();
        }
        let mut text = String::new();
        for chunk in self.0.utf8_chunks() {
            text.push_str(chunk.valid());
            text.extend(chunk.invalid().iter().map(|_| char::REPLACEMENT_CHARACTER));
        }
        text.into()
    }
}

impl fmt::Display for RepoPath {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.pad(&self.to_text())
    }
}

/// Why the owner closes a run or accepts it without a verifier: one line that is not empty.
///
/// It can hold a secret, so whoever writes it down hides that first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason(String);

impl Reason {
    /// The reason as the owner typed it.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Reason {
    type Err = TypesError;

    fn from_str(text: &str) -> Result<Self, TypesError> {
        if pystr::strip(text).is_empty() {
            Err(TypesError::Reason("must not be empty"))
        } else if text.contains(['\r', '\n', '\0']) {
            Err(TypesError::Reason("must be one line with no NUL byte"))
        } else {
            Ok(Self(text.to_owned()))
        }
    }
}

/// A login token for GitHub. It has no `Display`, and `Debug` hides it.
#[derive(Clone, PartialEq, Eq)]
pub struct ForgeToken(String);

impl ForgeToken {
    /// # Errors
    ///
    /// Refuses an empty text, one with space around it, and one with a line break or a NUL byte.
    pub fn new(text: String) -> Result<Self, TypesError> {
        let is_one_line = !text.contains(['\n', '\r', '\0']);
        if is_one_line && !text.is_empty() && pystr::strip(&text) == text {
            Ok(Self(text))
        } else {
            Err(TypesError::ForgeToken)
        }
    }

    /// The token itself, only for the environment of `git` and `gh` and to mask it in their output.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ForgeToken {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("ForgeToken([REDACTED])")
    }
}

/// A moment, as the ledger writes it: `2026-12-18T10:00:00.000000+00:00`.
///
/// It keeps the text it was read from, so a row that is written back does not change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timestamp {
    text: String,
    at: DateTime<Utc>,
}

impl From<DateTime<Utc>> for Timestamp {
    /// Drops what is finer than the text, so that a moment equals itself once it was read back.
    fn from(at: DateTime<Utc>) -> Self {
        let at = at.trunc_subsecs(6);
        Self {
            text: at.to_rfc3339_opts(SecondsFormat::Micros, false),
            at,
        }
    }
}

impl Timestamp {
    pub fn now() -> Self {
        Self::from(Utc::now())
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The moment itself, to sort by.
    pub fn at(&self) -> DateTime<Utc> {
        self.at
    }

    /// How long after `earlier` this is. A negative number if it is before.
    pub fn seconds_since(&self, earlier: &Self) -> f64 {
        (self.at - earlier.at).as_seconds_f64()
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.pad(&self.text)
    }
}

impl FromStr for Timestamp {
    type Err = TypesError;

    fn from_str(text: &str) -> Result<Self, TypesError> {
        let at = DateTime::parse_from_rfc3339(text)
            .map_err(|_| TypesError::Timestamp(text.to_owned()))?;
        Ok(Self {
            text: text.to_owned(),
            at: at.to_utc(),
        })
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_equals_itself_once_it_was_read_back() {
        let at = DateTime::from_timestamp(1_798_444_635, 683_873_375).unwrap();
        let moment = Timestamp::from(at);
        assert_eq!(moment.as_str(), "2026-12-28T07:57:15.683873+00:00");
        assert_eq!(moment.as_str().parse::<Timestamp>().unwrap(), moment);
    }

    #[test]
    fn a_path_shows_one_mark_for_each_byte_that_is_no_text() {
        assert_eq!(RepoPath::new("é.ts").to_text(), "é.ts");
        let cut = RepoPath::new(*b"a\xf0\x9f\x98.ts");
        assert_eq!(cut.to_text(), "a\u{fffd}\u{fffd}\u{fffd}.ts");
    }

    #[test]
    fn run_ids_are_safe_as_a_file_name() {
        for text in ["r", "ecd80f1a", "Run_1-b", &"a".repeat(64)] {
            assert_eq!(text.parse::<RunId>().unwrap().as_str(), text);
        }
        for text in [
            "",
            "-a",
            "_a",
            ".a",
            "a/b",
            "a b",
            "a.b",
            "é",
            &"a".repeat(65),
        ] {
            assert_eq!(
                text.parse::<RunId>(),
                Err(TypesError::RunId(text.to_owned()))
            );
        }
        assert_eq!(
            "../x".parse::<RunId>().unwrap_err().to_string(),
            "run id '../x' must be 1-64 letters, digits, '-' or '_', starting with a letter or digit"
        );
    }

    #[test]
    fn a_random_run_id_is_new_and_valid() {
        let (one, other) = (RunId::random(), RunId::random());
        assert_ne!(one, other);
        assert_eq!(one.as_str().len(), 32);
        assert_eq!(one.as_str().parse(), Ok(one.clone()));
        assert_eq!(one.short(), &one.as_str()[..8]);
        assert_eq!("abc".parse::<RunId>().unwrap().short(), "abc");
    }

    #[test]
    fn commit_ids_are_full_and_lowercase() {
        for text in ["a".repeat(40), "0123456789abcdef".repeat(4)] {
            assert_eq!(text.parse::<CommitId>().unwrap().as_str(), text);
        }
        for text in [
            "",
            "HEAD",
            &"A".repeat(40),
            &"a".repeat(39),
            &"a".repeat(41),
            &"g".repeat(40),
        ] {
            assert!(text.parse::<CommitId>().is_err(), "{text}");
        }
        assert_eq!(
            "abc".parse::<CommitId>().unwrap_err().to_string(),
            "'abc' is not a full lowercase hex commit sha"
        );
    }

    #[test]
    fn slugs_are_lowercase_groups_with_one_joint() {
        for text in ["a", "wi-1", "a_b-c9", "0"] {
            assert_eq!(text.parse::<Slug>().unwrap().as_str(), text);
        }
        for text in [
            "", "-a", "a-", "a--b", "a-_b", "A", "a.b", "a/b", "é", "a b", "..",
        ] {
            assert!(text.parse::<Slug>().is_err(), "{text}");
        }
    }

    #[test]
    fn logins_are_those_that_github_allows() {
        for text in ["a", "Acme-Co", "0", "a-", &"a".repeat(39)] {
            assert_eq!(text.parse::<GithubLogin>().unwrap().as_str(), text);
        }
        for text in ["", "-a", "a_b", "a.b", "a/b", &"a".repeat(40)] {
            assert!(text.parse::<GithubLogin>().is_err(), "{text}");
        }
    }

    #[test]
    fn a_github_repo_has_an_owner_and_a_plain_name() {
        let repo = GithubRepo::new("Acme-Co", "my.repo_v2").unwrap();
        assert_eq!(
            (repo.owner().as_str(), repo.name()),
            ("Acme-Co", "my.repo_v2")
        );
        assert_eq!(
            repo.https_url(),
            "https://github.com/Acme-Co/my.repo_v2.git"
        );
        assert!(repo.is_same_as(&GithubRepo::new("acme-co", "My.Repo_v2").unwrap()));
        assert!(!repo.is_same_as(&GithubRepo::new("acme-co", "other").unwrap()));
        for name in [
            "",
            "a..b",
            "a.",
            "a.git",
            "a.GIT",
            "a b",
            "a/b",
            &"a".repeat(101),
        ] {
            assert_eq!(GithubRepo::new("acme", name), None, "{name}");
        }
        assert_eq!(GithubRepo::new("-acme", "widgets"), None);
    }

    #[test]
    fn an_issue_url_names_its_issue_in_short() {
        for (url, reference) in [
            ("https://github.com/acme/widgets/issues/1", "acme/widgets#1"),
            (
                "https://github.com/Acme-Co/my.repo_v2/issues/420",
                "Acme-Co/my.repo_v2#420",
            ),
            ("https://github.com/a/.github/issues/9", "a/.github#9"),
        ] {
            let issue: IssueUrl = url.parse().unwrap();
            assert_eq!(
                (issue.as_str(), issue.reference().as_str()),
                (url, reference)
            );
        }
    }

    #[test]
    fn an_issue_url_has_no_other_form() {
        for url in [
            "",
            "http://github.com/acme/widgets/issues/1",
            "https://GITHUB.COM/acme/widgets/issues/1",
            "https://gitlab.com/acme/widgets/issues/1",
            "https://github.com/acme/widgets/pull/1",
            "https://github.com/acme/widgets/issues/",
            "https://github.com/acme/widgets/issues/0",
            "https://github.com/acme/widgets/issues/01",
            "https://github.com/acme/widgets/issues/-1",
            "https://github.com/acme/widgets/issues/1/",
            "https://github.com/acme/widgets/issues/1#issuecomment-2",
            "https://github.com/acme/widgets/issues/1?foo=1",
            "https://github.com/-acme/widgets/issues/1",
            "https://github.com/acme/widgets.git/issues/1",
            "https://github.com/acme/a..b/issues/1",
            "https://github.com/acme/widgets./issues/1",
            "https://user:pass@github.com/acme/widgets/issues/1",
        ] {
            assert_eq!(
                url.parse::<IssueUrl>(),
                Err(TypesError::IssueUrl(url.to_owned()))
            );
        }
        assert_eq!(
            "x".parse::<IssueUrl>().unwrap_err().to_string(),
            "'x' is not a https://github.com/<owner>/<repo>/issues/<n> URL"
        );
    }

    #[test]
    fn a_model_names_its_vendor_in_lowercase() {
        for (name, vendor) in [
            ("claude-opus-5-5", Vendor::Anthropic),
            ("claude-haiku-5-5", Vendor::Anthropic),
            ("gemini-4-neon", Vendor::Google),
            ("gemini-4-neon-high", Vendor::Google),
        ] {
            let model: ModelName = name.parse().unwrap();
            assert_eq!((model.as_str(), model.vendor()), (name, vendor));
        }
        for name in [
            "Claude-opus-5-5",
            "CLAUDE-opus",
            "Gemini-4-neon",
            "gpt-6",
            "opus",
            "claude",
            "claude-",
            "gemini-",
            "",
            "anthropic/claude-opus",
        ] {
            assert_eq!(
                name.parse::<ModelName>(),
                Err(TypesError::ModelVendor(name.to_owned()))
            );
        }
        for name in [
            " claude-opus-5-5",
            "claude-   ",
            "claude-opus ",
            "claude-opus\t5",
            "gemini-\n",
            "claude-\u{1f}",
        ] {
            assert_eq!(
                name.parse::<ModelName>(),
                Err(TypesError::ModelSpace(name.to_owned()))
            );
        }
    }

    #[test]
    fn a_repo_path_keeps_the_bytes_that_are_no_text() {
        let path = RepoPath::new(*b"src/\xff.txt");
        assert_eq!(path.as_bytes(), b"src/\xff.txt");
        assert_eq!(path.to_string(), "src/\u{fffd}.txt");
    }

    #[test]
    fn a_forge_token_is_one_line_and_never_shows_itself() {
        let token = ForgeToken::new("gho_example".to_owned()).unwrap();
        assert_eq!(token.expose(), "gho_example");
        assert_eq!(format!("{token:?}"), "ForgeToken([REDACTED])");
        for text in ["", " ", "a ", " a", "a\nb", "a\rb", "a\0b"] {
            let refused = ForgeToken::new(text.to_owned()).unwrap_err();
            assert_eq!(
                refused.to_string(),
                "forge token must be non-empty and single-line"
            );
        }
    }

    #[test]
    fn a_reason_is_one_line_with_words() {
        assert_eq!(" done ".parse::<Reason>().unwrap().as_str(), " done ");
        for (text, message) in [
            ("", "reason must not be empty"),
            (" \n", "reason must not be empty"),
            ("a\nb", "reason must be one line with no NUL byte"),
            ("a\0", "reason must be one line with no NUL byte"),
        ] {
            assert_eq!(text.parse::<Reason>().unwrap_err().to_string(), message);
        }
    }

    #[test]
    fn now_is_written_in_utc_with_microseconds() {
        let now = Timestamp::now();
        let (date, rest) = now.as_str().split_at(19);
        assert_eq!(date.len(), "2026-12-18T10:00:00".len());
        assert!(rest.starts_with('.') && rest.ends_with("+00:00"), "{now}");
        assert_eq!(rest.len(), ".000000+00:00".len());
        let read: Timestamp = now.as_str().parse().unwrap();
        assert!(now.seconds_since(&read).abs() < 0.000_001);
    }

    #[test]
    fn a_timestamp_keeps_its_text_and_needs_an_offset() {
        let there: Timestamp = "2026-12-18T12:00:00+02:00".parse().unwrap();
        let here: Timestamp = "2026-12-18T10:00:01.500000+00:00".parse().unwrap();
        assert_eq!(there.as_str(), "2026-12-18T12:00:00+02:00");
        assert_eq!(here.seconds_since(&there), 1.5);
        assert!(there.at() < here.at());
        for text in ["", "yesterday", "2026-12-18", "2026-12-18T10:00:00"] {
            assert!(text.parse::<Timestamp>().is_err(), "{text}");
        }
    }
}
