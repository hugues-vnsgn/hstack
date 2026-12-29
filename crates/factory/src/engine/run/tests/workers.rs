//! Workers that do what a test says, in the place of `claude` and `agy`.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;

use crate::drivers::{
    BuilderDriver, BuilderRequest, DriverError, VerifierDriver, VerifierRequest, WorkerDriver,
};
use crate::engine::Workers;
use crate::engine::run::tests::rig::File;
use crate::git::testing::write;
use crate::types::{
    BuilderEnd, BuilderResult, Concern, DesignResult, DriverName, Severity, UncheckedRule, Vendor,
    Verdict, VerifierEnd, VerifierFinding, VerifierResult,
};

/// What one start of a worker does.
type BuilderAct<'a> = Box<dyn Fn(&BuilderRequest<'_>) -> Result<BuilderResult, DriverError> + 'a>;
type VerifierAct<'a> =
    Box<dyn Fn(&VerifierRequest<'_>) -> Result<VerifierResult, DriverError> + 'a>;

/// What a worker got.
pub(super) struct Asked {
    pub(super) brief: String,
    pub(super) cwd: PathBuf,
    pub(super) artifact_dir: PathBuf,
    pub(super) read_only_dirs: Vec<PathBuf>,
}

/// Does one act for each start. One more start than there are acts fails the test.
pub(super) struct Builder<'a> {
    driver: (DriverName, Vendor),
    acts: RefCell<VecDeque<BuilderAct<'a>>>,
    pub(super) asked: RefCell<Vec<Asked>>,
}

pub(super) struct Verifier<'a> {
    driver: (DriverName, Vendor),
    acts: RefCell<VecDeque<VerifierAct<'a>>>,
    pub(super) asked: RefCell<Vec<Asked>>,
}

pub(super) fn workers<'a>(builder: &'a Builder<'_>, verifier: &'a Verifier<'_>) -> Workers<'a> {
    Workers {
        builder: Some(builder),
        verifier: Some(verifier),
    }
}

impl<'a> Builder<'a> {
    /// Claude, which does nothing yet.
    pub(super) fn new() -> Self {
        Self::of(DriverName::Claude, Vendor::Anthropic)
    }

    pub(super) fn of(driver: DriverName, vendor: Vendor) -> Self {
        Self {
            driver: (driver, vendor),
            acts: RefCell::default(),
            asked: RefCell::default(),
        }
    }

    pub(super) fn edits(self, edit: Edit) -> Self {
        self.acts(move |request| Ok(edit.make(request)))
    }

    pub(super) fn acts(
        self,
        act: impl Fn(&BuilderRequest<'_>) -> Result<BuilderResult, DriverError> + 'a,
    ) -> Self {
        self.acts.borrow_mut().push_back(Box::new(act));
        self
    }

    /// The brief of each start.
    pub(super) fn briefs(&self) -> Vec<String> {
        let asked = self.asked.borrow();
        asked.iter().map(|asked| asked.brief.clone()).collect()
    }
}

impl<'a> Verifier<'a> {
    /// Gemini in `agy`, which does nothing yet.
    pub(super) fn new() -> Self {
        Self::of(DriverName::Agy, Vendor::Google)
    }

    pub(super) fn of(driver: DriverName, vendor: Vendor) -> Self {
        Self {
            driver: (driver, vendor),
            acts: RefCell::default(),
            asked: RefCell::default(),
        }
    }

    pub(super) fn passes() -> Self {
        Self::new().says(Review::of(VerifierEnd::Judged(Verdict::Pass)))
    }

    pub(super) fn says(self, review: Review) -> Self {
        self.acts(move |request| Ok(review.give(request)))
    }

    pub(super) fn acts(
        self,
        act: impl Fn(&VerifierRequest<'_>) -> Result<VerifierResult, DriverError> + 'a,
    ) -> Self {
        self.acts.borrow_mut().push_back(Box::new(act));
        self
    }

    pub(super) fn briefs(&self) -> Vec<String> {
        let asked = self.asked.borrow();
        asked.iter().map(|asked| asked.brief.clone()).collect()
    }
}

impl WorkerDriver for Builder<'_> {
    fn driver_name(&self) -> DriverName {
        self.driver.0
    }

    fn vendor(&self) -> Vendor {
        self.driver.1
    }
}

impl WorkerDriver for Verifier<'_> {
    fn driver_name(&self) -> DriverName {
        self.driver.0
    }

    fn vendor(&self) -> Vendor {
        self.driver.1
    }
}

impl BuilderDriver for Builder<'_> {
    fn run_builder(&self, request: &BuilderRequest<'_>) -> Result<BuilderResult, DriverError> {
        self.asked.borrow_mut().push(Asked {
            brief: request.brief.to_owned(),
            cwd: request.cwd.to_owned(),
            artifact_dir: request.artifact_dir.to_owned(),
            read_only_dirs: request.read_only_dirs.to_owned(),
        });
        let act = self.acts.borrow_mut().pop_front();
        act.expect("the test planned no such start of a builder")(request)
    }

    fn run_design(&self, _: &BuilderRequest<'_>) -> Result<DesignResult, DriverError> {
        unimplemented!("no run asks for a design yet")
    }
}

impl VerifierDriver for Verifier<'_> {
    fn run_verifier(&self, request: &VerifierRequest<'_>) -> Result<VerifierResult, DriverError> {
        self.asked.borrow_mut().push(Asked {
            brief: request.brief.to_owned(),
            cwd: request.cwd.to_owned(),
            artifact_dir: request.artifact_dir.to_owned(),
            read_only_dirs: request.read_only_dirs.to_owned(),
        });
        let act = self.acts.borrow_mut().pop_front();
        act.expect("the test planned no such start of a verifier")(request)
    }
}

/// A change of files, and what the builder says at the end.
#[derive(Clone)]
pub(super) struct Edit {
    files: Vec<(&'static str, Option<&'static str>)>,
    end: BuilderEnd,
    denials: Vec<&'static str>,
}

pub(super) fn edit(files: &[File]) -> Edit {
    Edit {
        files: files
            .iter()
            .map(|(path, text)| (*path, Some(*text)))
            .collect(),
        end: BuilderEnd::Done,
        denials: Vec::new(),
    }
}

impl Edit {
    pub(super) fn deletes(mut self, path: &'static str) -> Self {
        self.files.push((path, None));
        self
    }

    pub(super) fn ends(self, end: BuilderEnd) -> Self {
        Self { end, ..self }
    }

    pub(super) fn denied(self, denials: &[&'static str]) -> Self {
        Self {
            denials: denials.to_vec(),
            ..self
        }
    }

    pub(super) fn make(&self, request: &BuilderRequest<'_>) -> BuilderResult {
        for (path, text) in &self.files {
            match text {
                Some(text) => write(request.cwd, path, text),
                None => fs::remove_file(request.cwd.join(path)).unwrap(),
            }
        }
        BuilderResult {
            end: self.end,
            reason: format!("stub builder {}", self.end.status()),
            cost_usd: Some(0.5),
            turns: Some(4),
            duration_s: 1.5,
            denials: self
                .denials
                .iter()
                .map(|&denial| denial.to_owned())
                .collect(),
            session_id: Some("stub-session".to_owned()),
            artifact_dir: request.artifact_dir.to_owned(),
        }
    }
}

#[derive(Clone)]
pub(super) struct Review {
    pub(super) end: VerifierEnd,
    pub(super) reason: String,
    pub(super) findings: Vec<VerifierFinding>,
    pub(super) unchecked: Vec<UncheckedRule>,
    pub(super) cost_usd: Option<f64>,
}

impl Review {
    pub(super) fn of(end: VerifierEnd) -> Self {
        Self {
            reason: format!("stub verifier {}", end.status()),
            end,
            findings: Vec::new(),
            unchecked: Vec::new(),
            cost_usd: None,
        }
    }

    pub(super) fn pass() -> Self {
        Self::of(VerifierEnd::Judged(Verdict::Pass))
    }

    /// FAIL, because of a blocking finding.
    pub(super) fn fail() -> Self {
        Self::of(VerifierEnd::Judged(Verdict::Fail)).finds(Severity::Blocking)
    }

    pub(super) fn finds(mut self, severity: Severity) -> Self {
        self.findings.push(VerifierFinding {
            severity,
            path: "src/app.txt".to_owned(),
            message: "greets only half the world".to_owned(),
            line: Some(1),
            rule: None,
        });
        self
    }

    /// As [`Review::finds`], but the finding names a rule.
    pub(super) fn finds_break_of(mut self, severity: Severity, rule: &str) -> Self {
        self = self.finds(severity);
        self.findings.last_mut().unwrap().rule = Some(rule.to_owned());
        self
    }

    pub(super) fn could_not_check(mut self, rule: &str, concerns: Concern) -> Self {
        self.unchecked.push(UncheckedRule {
            rule: rule.to_owned(),
            reason: "the source is not readable".to_owned(),
            concerns,
        });
        self
    }

    pub(super) fn costs(self, usd: f64) -> Self {
        Self {
            cost_usd: Some(usd),
            ..self
        }
    }

    pub(super) fn give(&self, request: &VerifierRequest<'_>) -> VerifierResult {
        VerifierResult {
            end: self.end,
            findings: self.findings.clone(),
            reason: self.reason.clone(),
            duration_s: 2.5,
            denials: Vec::new(),
            session_id: Some("stub-review".to_owned()),
            artifact_dir: request.artifact_dir.to_owned(),
            cost_usd: self.cost_usd,
            unchecked: self.unchecked.clone(),
        }
    }
}
