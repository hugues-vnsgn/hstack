//! What a repo config, a work item spec and a hidden test set say, once they are read and checked.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::os::cage::HomeLink;
use crate::types::{
    AttemptRole, DriverName, EffortLevel, GithubLogin, HoldoutColor, IssueUrl, Language, ModelName,
    Playbook, ReviewKind, SandboxAllow, Slug, TypesError, Vendor,
};

/// The variables that hStack itself sets for a Tier 1 command. `[setup] env` cannot name one.
pub const TIER1_ENV_KEYS: [&str; 8] = [
    "PATH", "HOME", "TMPDIR", "LANG", "LC_ALL", "TERM", "CI", "NO_COLOR",
];

/// A program and its arguments. It always has at least the program.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct Argv(Vec<String>);

impl Argv {
    pub fn program(&self) -> &str {
        &self.0[0]
    }

    pub fn args(&self) -> &[String] {
        &self.0[1..]
    }

    /// The program, then its arguments.
    pub fn words(&self) -> &[String] {
        &self.0
    }
}

impl TryFrom<Vec<String>> for Argv {
    type Error = TypesError;

    fn try_from(words: Vec<String>) -> Result<Self, TypesError> {
        if words.is_empty() {
            Err(TypesError::EmptyCommand)
        } else {
            Ok(Self(words))
        }
    }
}

/// Which tool runs which model in one role. The tool can run models of that vendor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerConfig {
    driver: DriverName,
    model: ModelName,
    effort: EffortLevel,
}

impl WorkerConfig {
    /// # Errors
    ///
    /// Refuses a model of an unknown vendor, and one that the driver cannot run.
    pub fn new(
        role: AttemptRole,
        driver: DriverName,
        model: &str,
        effort: EffortLevel,
    ) -> Result<Self, TypesError> {
        let model: ModelName = model.parse()?;
        if !driver.supports(model.vendor()) {
            return Err(TypesError::DriverModel {
                role,
                driver,
                model: model.to_string(),
            });
        }
        Ok(Self {
            driver,
            model,
            effort,
        })
    }

    pub fn driver(&self) -> DriverName {
        self.driver
    }

    pub fn model(&self) -> &ModelName {
        &self.model
    }

    pub fn effort(&self) -> EffortLevel {
        self.effort
    }

    pub fn vendor(&self) -> Vendor {
        self.model.vendor()
    }
}

/// `[drivers]` of a repo config.
///
/// The builder and the verifier have different vendors, unless the owner opted in to one vendor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriversConfig {
    builder: WorkerConfig,
    verifier: WorkerConfig,
    allow_same_vendor_verifier: bool,
    read_only_dirs: Vec<PathBuf>,
}

impl DriversConfig {
    /// `read_only_dirs` are folders outside the checkout that a `claude` worker may read.
    ///
    /// # Errors
    ///
    /// Refuses one vendor for both roles without the opt-in, and folders that no worker could read.
    pub fn new(
        builder: WorkerConfig,
        verifier: WorkerConfig,
        allow_same_vendor_verifier: bool,
        read_only_dirs: Vec<PathBuf>,
    ) -> Result<Self, TypesError> {
        if builder.vendor() == verifier.vendor() && !allow_same_vendor_verifier {
            return Err(TypesError::SameVendor(builder.vendor()));
        }
        let has_reader = [&builder, &verifier]
            .iter()
            .any(|role| role.driver == DriverName::Claude);
        if !read_only_dirs.is_empty() && !has_reader {
            return Err(TypesError::ReadOnlyDirs);
        }
        Ok(Self {
            builder,
            verifier,
            allow_same_vendor_verifier,
            read_only_dirs,
        })
    }

    pub fn builder(&self) -> &WorkerConfig {
        &self.builder
    }

    pub fn verifier(&self) -> &WorkerConfig {
        &self.verifier
    }

    pub fn role(&self, role: AttemptRole) -> &WorkerConfig {
        match role {
            AttemptRole::Builder => &self.builder,
            AttemptRole::Verifier => &self.verifier,
        }
    }

    pub fn allows_same_vendor_verifier(&self) -> bool {
        self.allow_same_vendor_verifier
    }

    /// The extra folders that a worker of this driver may read. `agy` gets none.
    pub fn read_only_dirs_for(&self, driver: DriverName) -> &[PathBuf] {
        match driver {
            DriverName::Claude => &self.read_only_dirs,
            DriverName::Agy => &[],
        }
    }

    pub fn review(&self) -> ReviewKind {
        ReviewKind::of(self.builder.vendor(), self.verifier.vendor())
    }
}

/// `[budgets]` of a repo config.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BudgetsConfig {
    max_fix_rounds: u64,
    max_builder_turns: NonZeroU64,
    max_builder_budget_usd: f64,
    max_worker_timeout_s: NonZeroU64,
}

impl BudgetsConfig {
    /// # Errors
    ///
    /// Refuses a number that is out of range, in the order of the arguments.
    pub fn new(
        max_fix_rounds: i64,
        max_builder_turns: i64,
        max_builder_budget_usd: f64,
        max_worker_timeout_s: i64,
    ) -> Result<Self, TypesError> {
        let above_zero = |number: i64| u64::try_from(number).ok().and_then(NonZeroU64::new);
        let max_fix_rounds = u64::try_from(max_fix_rounds)
            .map_err(|_| TypesError::Budget("max_fix_rounds must be >= 0"))?;
        let max_builder_turns = above_zero(max_builder_turns)
            .ok_or(TypesError::Budget("max_builder_turns must be > 0"))?;
        if !(max_builder_budget_usd > 0.0 && max_builder_budget_usd.is_finite()) {
            let problem = "max_builder_budget_usd must be a finite number > 0";
            return Err(TypesError::Budget(problem));
        }
        let max_worker_timeout_s = above_zero(max_worker_timeout_s)
            .ok_or(TypesError::Budget("max_worker_timeout_s must be > 0"))?;
        Ok(Self {
            max_fix_rounds,
            max_builder_turns,
            max_builder_budget_usd,
            max_worker_timeout_s,
        })
    }

    pub fn max_fix_rounds(&self) -> u64 {
        self.max_fix_rounds
    }

    pub fn max_builder_turns(&self) -> NonZeroU64 {
        self.max_builder_turns
    }

    pub fn max_builder_budget_usd(&self) -> f64 {
        self.max_builder_budget_usd
    }

    /// How long a worker, a Tier 1 command or an install command may run.
    pub fn max_worker_timeout(&self) -> Duration {
        Duration::from_secs(self.max_worker_timeout_s.get())
    }
}

/// The values of `[setup] env`, in the order of the file. Each may name `{home}` and `{tmp}`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EnvTemplates(pub Vec<(String, String)>);

impl EnvTemplates {
    /// The variables with both folders filled in.
    pub fn expand(&self, home: &Path, tmp: &Path) -> BTreeMap<String, OsString> {
        let filled = |template: &str| {
            let mut value = OsString::new();
            let mut rest = template;
            while let Some(at) = rest.find('{') {
                value.push(&rest[..at]);
                rest = &rest[at..];
                let (folder, name) = if rest.starts_with("{home}") {
                    (home.as_os_str(), "{home}")
                } else if rest.starts_with("{tmp}") {
                    (tmp.as_os_str(), "{tmp}")
                } else {
                    ("{".as_ref(), "{")
                };
                value.push(folder);
                rest = &rest[name.len()..];
            }
            value.push(rest);
            value
        };
        self.0
            .iter()
            .map(|(name, template)| (name.clone(), filled(template)))
            .collect()
    }
}

/// `[setup]` of a repo config: how to install dependencies, and where hStack keeps them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupConfig {
    pub deps_cache_dir: PathBuf,
    pub lockfiles: Vec<String>,
    pub install_commands: Vec<Argv>,
    /// Folders below `HOME` that the install commands fill and that every checkout gets.
    pub cache_dirs: Vec<String>,
    pub env: EnvTemplates,
}

/// `[verification]` of a repo config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationConfig {
    pub tier1_commands: Vec<Argv>,
    /// Patterns of paths that only a spec can open.
    pub protected_paths: Vec<String>,
    /// Patterns of test paths that a work item may add in its test step.
    pub test_paths: Vec<String>,
    /// Patterns of paths that a change may add but not edit or remove.
    pub protected_existing_paths: Vec<String>,
    pub protected_package_json_keys: Vec<String>,
    pub sandbox_allow: Vec<SandboxAllow>,
    pub format_commands: Vec<Argv>,
}

/// A folder with build tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolDir {
    /// The real folder.
    pub folder: PathBuf,
    /// Its place below the home folder as the config names it, such as `.rustup`. A tool looks for
    /// it there. `None` if the config names a place outside the home folder.
    pub name_in_home: Option<PathBuf>,
}

impl ToolDir {
    /// The link that stands for the folder in the own home of a command.
    pub fn link(&self) -> Option<HomeLink> {
        Some(HomeLink {
            name: self.name_in_home.clone()?,
            target: self.folder.clone(),
        })
    }
}

/// A repo config, `repos/<repo_id>.toml` in the hStack home.
#[derive(Debug, Clone, PartialEq)]
pub struct RepoConfig {
    pub repo_id: Slug,
    /// The owner's checkout. hStack only reads the address of its `origin` and its objects.
    pub repo_path: PathBuf,
    pub default_base_branch: String,
    /// Not checked to be a login, because a wrong one stops only what needs the token.
    pub forge_account: String,
    /// The folder that comes first on every `PATH`.
    pub toolchain_path: PathBuf,
    /// Folders with build tools that Tier 1 may read, from the optional top-level list `tool_dirs`.
    pub tool_dirs: Vec<ToolDir>,
    pub drivers: DriversConfig,
    pub budgets: BudgetsConfig,
    pub setup: SetupConfig,
    pub verification: VerificationConfig,
    pub trusted_authors: TrustedAuthors,
    /// The language skills to use instead of detecting them; `None` detects, `Some([])` uses none.
    pub skills: Option<Vec<Language>>,
}

impl RepoConfig {
    /// Whether an issue of this author may become a spec. GitHub ignores the case of a login.
    pub fn trusts(&self, author: &str) -> bool {
        let is = |login: &str| author.eq_ignore_ascii_case(login);
        author.parse::<GithubLogin>().is_ok()
            && match &self.trusted_authors {
                TrustedAuthors::ForgeAccount => is(&self.forge_account),
                TrustedAuthors::Listed(logins) => logins.iter().any(|login| is(login.as_str())),
            }
    }
}

/// Whose issues hStack may turn into a spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustedAuthors {
    /// The config has no `[intake]`, so it is the forge account alone.
    ForgeAccount,
    Listed(Vec<GithubLogin>),
}

/// A work item spec: a Markdown file whose first lines say where it belongs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkItemSpec {
    pub work_item_id: Slug,
    pub repo_id: Slug,
    pub title: String,
    pub base_branch: String,
    pub playbook: Playbook,
    /// Whether a feature begins with the step `design`.
    pub design: bool,
    pub allowed_protected_paths: Vec<String>,
    pub body: String,
    pub spec_path: PathBuf,
    /// Of the whole file. A run stops when the file changes.
    pub spec_sha256: String,
    pub source: Option<IssueUrl>,
    pub allowed_failing_base_commands: Vec<Argv>,
    /// The hidden test sets that every commit of the run must pass.
    pub holdouts: Vec<Slug>,
}

/// A hidden test set. `Debug` shows neither its files nor its commands.
#[derive(Clone, PartialEq, Eq)]
pub struct HoldoutSet {
    pub name: Slug,
    pub sha256: String,
    /// Where each file goes in the checkout, and what is in it.
    pub files: Vec<(String, Vec<u8>)>,
    pub commands: Vec<Argv>,
    /// Patches that each make the set pass on the base, with their names.
    pub references: Vec<(String, Vec<u8>)>,
}

impl fmt::Debug for HoldoutSet {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("HoldoutSet")
            .field("name", &self.name)
            .field("sha256", &self.sha256)
            .finish_non_exhaustive()
    }
}

/// The hash that a hidden test set had when the run began. The set must keep it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldoutPin {
    pub name: Slug,
    pub sha256: String,
}

/// How a hidden test set ran on the base, alone and with each reference patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldoutCheck {
    pub base: HoldoutColor,
    pub references: Vec<(String, HoldoutColor)>,
}

impl HoldoutCheck {
    /// Whether the set can tell a good change from none: red alone, green with every patch.
    pub fn passed(&self) -> bool {
        self.base == HoldoutColor::Red
            && !self.references.is_empty()
            && self
                .references
                .iter()
                .all(|(_, color)| *color == HoldoutColor::Green)
    }

    /// The result for a person, one line for the base and one for each patch.
    pub fn lines(&self) -> Vec<String> {
        let base = format!("base: {}", self.base);
        if self.references.is_empty() {
            return vec![base, "reference: none".to_owned()];
        }
        let patches = self
            .references
            .iter()
            .map(|(name, color)| format!("{name}: {color}"));
        std::iter::once(base).chain(patches).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Role<'a> = (DriverName, &'a str);
    const CLAUDE: Role<'_> = (DriverName::Claude, "claude-opus-5-5");
    const AGY: Role<'_> = (DriverName::Agy, "gemini-4-neon");

    fn drivers(
        builder: Role<'_>,
        verifier: Role<'_>,
        allow_same_vendor: bool,
        read_only_dirs: &[&str],
    ) -> Result<DriversConfig, TypesError> {
        let worker =
            |role, (driver, model)| WorkerConfig::new(role, driver, model, EffortLevel::High);
        DriversConfig::new(
            worker(AttemptRole::Builder, builder)?,
            worker(AttemptRole::Verifier, verifier)?,
            allow_same_vendor,
            read_only_dirs.iter().map(PathBuf::from).collect(),
        )
    }

    #[test]
    fn drivers_accept_two_vendors_in_either_order() {
        use Vendor::{Anthropic, Google};
        let agy_claude = (DriverName::Agy, "claude-opus-5-5");
        for (builder, verifier, vendors) in [
            (CLAUDE, AGY, (Anthropic, Google)),
            (AGY, CLAUDE, (Google, Anthropic)),
            (agy_claude, AGY, (Anthropic, Google)),
            (AGY, agy_claude, (Google, Anthropic)),
        ] {
            let config = drivers(builder, verifier, false, &[]).unwrap();
            assert_eq!(
                (config.builder().vendor(), config.verifier().vendor()),
                vendors
            );
            assert_eq!(config.review(), ReviewKind::CrossVendor);
        }
    }

    #[test]
    fn drivers_refuse_one_vendor_without_the_opt_in() {
        use DriverName::{Agy, Claude};
        for (builder, verifier) in [
            (CLAUDE, (Claude, "claude-sonnet-5-5")),
            (AGY, (Agy, "gemini-4-carbon")),
            ((Agy, "claude-opus-5-5"), (Agy, "claude-sonnet-5-5")),
            (CLAUDE, (Agy, "claude-sonnet-5-5")),
            ((Agy, "claude-opus-5-5"), (Claude, "claude-sonnet-5-5")),
        ] {
            let refused = drivers(builder, verifier, false, &[]).unwrap_err();
            assert!(matches!(refused, TypesError::SameVendor(_)), "{refused}");
            let config = drivers(builder, verifier, true, &[]).unwrap();
            assert_eq!(config.review(), ReviewKind::SameVendor);
        }
        assert_eq!(
            drivers(CLAUDE, CLAUDE, false, &[]).unwrap_err().to_string(),
            "builder and verifier share vendor 'anthropic'; verification must be cross-vendor \
             unless allow_same_vendor_verifier = true, which makes a verifier PASS advice only"
        );
    }

    #[test]
    fn the_opt_in_does_not_relabel_two_vendors() {
        assert_eq!(
            drivers(CLAUDE, AGY, true, &[]).unwrap().review(),
            ReviewKind::CrossVendor
        );
    }

    #[test]
    fn drivers_refuse_a_model_that_the_driver_cannot_run() {
        use DriverName::{Agy, Claude};
        for (builder, verifier) in [
            ((Claude, "gemini-4-neon"), (Agy, "gemini-4-carbon")),
            ((Claude, "gemini-4-neon"), (Agy, "claude-opus-5-5")),
            (AGY, (Claude, "gemini-4-carbon")),
            ((Claude, "Claude-opus-5-5"), AGY),
        ] {
            assert!(drivers(builder, verifier, true, &[]).is_err());
        }
        assert_eq!(
            drivers(AGY, (Claude, "gemini-4-carbon"), false, &[])
                .unwrap_err()
                .to_string(),
            "verifier driver 'claude' cannot run model 'gemini-4-carbon'"
        );
    }

    #[test]
    fn only_a_claude_worker_reads_the_extra_folders() {
        let config = drivers(CLAUDE, AGY, false, &["/sources"]).unwrap();
        assert_eq!(
            config.read_only_dirs_for(DriverName::Claude),
            [PathBuf::from("/sources")]
        );
        assert!(config.read_only_dirs_for(DriverName::Agy).is_empty());
        let agy_only = drivers(
            (DriverName::Agy, "claude-opus-5-5"),
            AGY,
            false,
            &["/sources"],
        );
        assert_eq!(agy_only, Err(TypesError::ReadOnlyDirs));
    }

    #[test]
    fn budgets_keep_their_limits() {
        let budgets = BudgetsConfig::new(0, 1, 0.5, 1).unwrap();
        assert_eq!(budgets.max_fix_rounds(), 0);
        assert_eq!(budgets.max_builder_turns().get(), 1);
        assert_eq!(budgets.max_builder_budget_usd(), 0.5);
        assert_eq!(budgets.max_worker_timeout(), Duration::from_secs(1));
        for (rounds, turns, usd, timeout, message) in [
            (-1, 30, 5.0, 600, "max_fix_rounds must be >= 0"),
            (2, 0, 5.0, 600, "max_builder_turns must be > 0"),
            (
                2,
                30,
                0.0,
                600,
                "max_builder_budget_usd must be a finite number > 0",
            ),
            (
                2,
                30,
                -1.0,
                600,
                "max_builder_budget_usd must be a finite number > 0",
            ),
            (
                2,
                30,
                f64::INFINITY,
                600,
                "max_builder_budget_usd must be a finite number > 0",
            ),
            (
                2,
                30,
                f64::NAN,
                600,
                "max_builder_budget_usd must be a finite number > 0",
            ),
            (2, 30, 5.0, 0, "max_worker_timeout_s must be > 0"),
        ] {
            let refused = BudgetsConfig::new(rounds, turns, usd, timeout).unwrap_err();
            assert_eq!(refused.to_string(), message);
        }
    }

    #[test]
    fn only_a_trusted_login_may_bring_a_spec() {
        let mut repo = RepoConfig {
            repo_id: "widgets".parse().unwrap(),
            repo_path: "/repo".into(),
            default_base_branch: "main".to_owned(),
            forge_account: "Octo".to_owned(),
            toolchain_path: "/tools".into(),
            tool_dirs: Vec::new(),
            drivers: drivers(CLAUDE, AGY, false, &[]).unwrap(),
            budgets: BudgetsConfig::new(2, 30, 5.0, 600).unwrap(),
            setup: SetupConfig {
                deps_cache_dir: "/cache".into(),
                lockfiles: vec![],
                install_commands: vec![],
                cache_dirs: vec![],
                env: EnvTemplates::default(),
            },
            verification: VerificationConfig {
                tier1_commands: vec![],
                protected_paths: vec![],
                test_paths: vec![],
                protected_existing_paths: vec![],
                protected_package_json_keys: vec![],
                sandbox_allow: vec![],
                format_commands: vec![],
            },
            trusted_authors: TrustedAuthors::ForgeAccount,
            skills: None,
        };
        assert!(repo.trusts("octo"));
        assert!(!repo.trusts("Acme"));
        repo.trusted_authors = TrustedAuthors::Listed(vec!["acme".parse().unwrap()]);
        assert!(repo.trusts("Acme"));
        assert!(!repo.trusts("octo"));
        repo.forge_account = "not_a_login".to_owned();
        repo.trusted_authors = TrustedAuthors::ForgeAccount;
        assert!(!repo.trusts("not_a_login"));
    }

    #[test]
    fn a_command_has_a_program() {
        let command = Argv::try_from(vec!["npm".to_owned(), "test".to_owned()]).unwrap();
        assert_eq!(
            (command.program(), command.args()),
            ("npm", &["test".to_owned()][..])
        );
        assert_eq!(Argv::try_from(vec![]), Err(TypesError::EmptyCommand));
    }

    #[test]
    fn env_templates_fill_in_both_folders_once() {
        let templates = EnvTemplates(vec![
            ("GRADLE_USER_HOME".to_owned(), "{home}/.gradle".to_owned()),
            ("BOTH".to_owned(), "a={tmp}:{home}:{other}".to_owned()),
            ("PLAIN".to_owned(), "1".to_owned()),
        ]);
        let env = templates.expand(Path::new("/h{tmp}"), Path::new("/t"));
        let pairs: Vec<(&str, &str)> = env
            .iter()
            .map(|(name, value)| (name.as_str(), value.to_str().unwrap()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("BOTH", "a=/t:/h{tmp}:{other}"),
                ("GRADLE_USER_HOME", "/h{tmp}/.gradle"),
                ("PLAIN", "1"),
            ]
        );
    }

    #[test]
    fn a_holdout_check_passes_only_when_red_alone_and_green_with_every_patch() {
        use HoldoutColor::{Green, Red};
        let check = |base, colors: &[HoldoutColor]| HoldoutCheck {
            base,
            references: colors
                .iter()
                .map(|color| ("reference".to_owned(), *color))
                .collect(),
        };
        assert!(check(Red, &[Green]).passed());
        assert!(check(Red, &[Green, Green]).passed());
        for failed in [
            check(Red, &[]),
            check(Green, &[Green]),
            check(Red, &[Green, Red]),
        ] {
            assert!(!failed.passed(), "{failed:?}");
        }
        assert_eq!(
            check(Red, &[Green]).lines(),
            ["base: red", "reference: green"]
        );
        assert_eq!(check(Red, &[]).lines(), ["base: red", "reference: none"]);
    }

    #[test]
    fn a_holdout_set_keeps_its_content_out_of_debug_text() {
        let set = HoldoutSet {
            name: "greets".parse().unwrap(),
            sha256: "ab".to_owned(),
            files: vec![("hidden-path".to_owned(), b"hidden-data".to_vec())],
            commands: vec![Argv::try_from(vec!["hidden-command".to_owned()]).unwrap()],
            references: vec![("reference".to_owned(), b"hidden-patch".to_vec())],
        };
        assert_eq!(
            format!("{set:?}"),
            r#"HoldoutSet { name: Slug("greets"), sha256: "ab", .. }"#
        );
    }
}
