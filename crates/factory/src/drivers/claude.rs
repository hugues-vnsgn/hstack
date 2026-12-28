use crate::drivers::{
    BuilderDriver, BuilderRequest, DriverError, VerifierDriver, VerifierRequest, WorkerDriver,
    WorkerTools,
};
use crate::scratch::Scratch;
use crate::types::{BuilderResult, DriverName, Vendor, VerifierResult};

/// Claude Code. It uses the user's own login, so its `HOME` is the user's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeDriver {
    tools: WorkerTools,
}

impl ClaudeDriver {
    /// # Errors
    ///
    /// [`DriverError::Vendor`] for any vendor but Anthropic.
    pub fn new(vendor: Vendor, tools: WorkerTools) -> Result<Self, DriverError> {
        if DriverName::Claude.supports(vendor) {
            Ok(Self { tools })
        } else {
            Err(DriverError::Vendor {
                driver: DriverName::Claude,
                vendor,
            })
        }
    }
}

impl WorkerDriver for ClaudeDriver {
    fn driver_name(&self) -> DriverName {
        DriverName::Claude
    }

    fn vendor(&self) -> Vendor {
        Vendor::Anthropic
    }
}

impl BuilderDriver for ClaudeDriver {
    fn run_builder(&self, request: &BuilderRequest<'_>) -> Result<BuilderResult, DriverError> {
        let _ = (&self.tools, request);
        todo!()
    }
}

impl VerifierDriver for ClaudeDriver {
    fn run_verifier(&self, request: &VerifierRequest<'_>) -> Result<VerifierResult, DriverError> {
        let _ = (&self.tools, request);
        todo!()
    }
}

/// Lets `claude` answer one short question without a cage, so that it can save a new login.
///
/// Gives `Some` with the reason if that failed. The engine puts it into a sentence.
///
/// # Errors
///
/// If hStack must end, and if there is no temporary folder for it.
pub fn renew_claude_login(
    tools: &WorkerTools,
    scratch: &Scratch,
) -> Result<Option<String>, DriverError> {
    let _ = (tools, scratch);
    todo!()
}
