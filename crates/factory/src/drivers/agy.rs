use std::path::Path;

use crate::drivers::{
    BuilderDriver, BuilderRequest, DriverError, VerifierDriver, VerifierRequest, WorkerDriver,
    WorkerTools,
};
use crate::os::process::Env;
use crate::os::stop::Stopped;
use crate::types::{BuilderResult, DriverName, EffortLevel, ModelName, Vendor, VerifierResult};

/// Google Antigravity. It gets a home folder of its own with a copy of the login. If it renews the
/// login, the driver copies the new one back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyDriver {
    vendor: Vendor,
    tools: WorkerTools,
}

impl AgyDriver {
    /// # Errors
    ///
    /// [`DriverError::Vendor`] if `agy` runs no model of that vendor.
    pub fn new(vendor: Vendor, tools: WorkerTools) -> Result<Self, DriverError> {
        if DriverName::Agy.supports(vendor) {
            Ok(Self { vendor, tools })
        } else {
            Err(DriverError::Vendor {
                driver: DriverName::Agy,
                vendor,
            })
        }
    }
}

impl WorkerDriver for AgyDriver {
    fn driver_name(&self) -> DriverName {
        DriverName::Agy
    }

    fn vendor(&self) -> Vendor {
        self.vendor
    }
}

impl BuilderDriver for AgyDriver {
    /// Asks for the quota first, and does not start a builder without any.
    fn run_builder(&self, request: &BuilderRequest<'_>) -> Result<BuilderResult, DriverError> {
        let _ = (&self.tools, request);
        todo!()
    }
}

impl VerifierDriver for AgyDriver {
    /// Asks for the quota first, and does not start a verifier without any.
    fn run_verifier(&self, request: &VerifierRequest<'_>) -> Result<VerifierResult, DriverError> {
        let _ = (&self.tools, request);
        todo!()
    }
}

/// What `agy usage` says about the models of one vendor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgyQuota {
    Left,
    /// Which limits are used up, and when each one resets.
    Exhausted(String),
    /// Why nobody can tell.
    Unreadable(String),
}

/// Asks `agy` for the quota of a model, without a cage. For `hstack doctor`.
///
/// `agy` is the path of the program, `env` that of [`super::worker_env`]. `cwd` is an empty folder.
///
/// # Errors
///
/// [`Stopped`]. An `agy` that fails or answers something else is [`AgyQuota::Unreadable`].
pub fn check_agy_quota(
    model_id: &str,
    agy: &Path,
    env: &Env,
    cwd: &Path,
) -> Result<AgyQuota, Stopped> {
    let _ = (model_id, agy, env, cwd);
    todo!()
}

/// The name of a model as `agy` wants it, with the effort at its end.
///
/// # Errors
///
/// If the name ends with another effort, and if it is nothing but a vendor and an effort.
pub fn agy_model_id(model: &ModelName, effort: EffortLevel) -> Result<String, DriverError> {
    let _ = (model, effort);
    todo!()
}
