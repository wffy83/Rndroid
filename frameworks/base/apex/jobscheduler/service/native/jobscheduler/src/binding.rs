// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobServiceContext's exact Context.bindServiceAsUser boundary.
//! ActiveServices/ActivityThread own activation; this module owns only Job's requested flags,
//! connection identity, and explicit unbind obligation.

use binder::SpIBinder;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

const BIND_AUTO_CREATE: u64 = 0x0001;
const BIND_NOT_FOREGROUND: u64 = 0x0004;
const BIND_NOT_PERCEPTIBLE: u64 = 0x0000_0100;
const BIND_NOT_APP_COMPONENT_USAGE: u64 = 0x0000_8000;
const BIND_ALMOST_PERCEPTIBLE: u64 = 0x0001_0000;
const BIND_BYPASS_POWER_NETWORK_RESTRICTIONS: u64 = 0x0002_0000;
const BIND_BYPASS_USER_NETWORK_RESTRICTIONS: u64 = 0x0001_0000_0000;

/// JobServiceContext's three original binding choices, selected at executeRunnableJob.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JobBindMode {
    /// Neither expedited nor user-initiated.
    Regular,
    /// Expedited, or user-initiated while background restricted.
    AlmostPerceptible,
    /// User-initiated and not background restricted.
    UserInitiatedForeground,
}

impl JobBindMode {
    /// Original Context.BindServiceFlags bits, including the high 64-bit UIJ flag.
    pub fn flags(self) -> u64 {
        match self {
            Self::Regular => BIND_AUTO_CREATE | BIND_NOT_FOREGROUND
                | BIND_NOT_PERCEPTIBLE | BIND_NOT_APP_COMPONENT_USAGE,
            Self::AlmostPerceptible => BIND_AUTO_CREATE | BIND_NOT_FOREGROUND
                | BIND_ALMOST_PERCEPTIBLE | BIND_BYPASS_POWER_NETWORK_RESTRICTIONS
                | BIND_NOT_APP_COMPONENT_USAGE,
            Self::UserInitiatedForeground => BIND_AUTO_CREATE | BIND_ALMOST_PERCEPTIBLE
                | BIND_BYPASS_POWER_NETWORK_RESTRICTIONS
                | BIND_BYPASS_USER_NETWORK_RESTRICTIONS | BIND_NOT_APP_COMPONENT_USAGE,
        }
    }
}

/// Explicit JobService component and user selected by the original JobStatus.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JobServiceBindRequest {
    /// JobInfo.service package name, not the proxied source package.
    pub package: String,
    /// JobInfo.service class name.
    pub class_name: String,
    /// JobStatus.getUserId, derived from the scheduling UID.
    pub user_id: i32,
    /// Exactly one original JobServiceContext binding mode.
    pub mode: JobBindMode,
}

impl JobServiceBindRequest {
    /// Intent.FLAG_FROM_BACKGROUND, set on the explicit service Intent before binding.
    pub const INTENT_FLAGS: u32 = 0x0000_0004;
}

/// One original ServiceConnection identity, delivered through Context's app main Handler.
pub trait JobServiceConnection: Send + Sync {
    /// A component-matched connection carrying the real IJobService Binder.
    fn connected(&self, package: &str, class_name: &str, service: SpIBinder)
        -> Result<(), CallbackFailure>;
    /// Unexpected service process loss; JobServiceContext reschedules and cleans up.
    fn disconnected(&self, package: &str, class_name: &str)
        -> Result<(), CallbackFailure>;
    /// Binding died, distinct from service disconnection and null binding.
    fn binding_died(&self, package: &str, class_name: &str)
        -> Result<(), CallbackFailure>;
    /// Explicit null binding; JobServiceContext closes without rescheduling.
    fn null_binding(&self, package: &str, class_name: &str)
        -> Result<(), CallbackFailure>;
}

/// The exact successful Context ServiceConnection registration to be explicitly unbound.
pub trait JobServiceBinding: Send + Sync {
    /// Invokes original Context.unbindService once at JobServiceContext cleanup.
    /// Retains the original IllegalArgumentException or Binder failure on cleanup.
    fn unbind(&self) -> Result<(), CallbackFailure>;
}

/// Non-SecurityException failures are not converted into a refused bind.
#[derive(Debug)]
pub enum JobBindError {
    /// The original SecurityException caught by JobServiceContext; bind returns false.
    Security(String),
    /// Other Context/AMS/IPC failure, which must retain its failure category.
    Other(CallbackFailure),
}

/// Narrow Context/ActiveServices source for original JobServiceContext activation.
pub trait JobServiceBindingSource: Send + Sync {
    /// Performs explicit-component bindServiceAsUser with the request's flags and Intent flag.
    /// None is the original false return, not an executing job. A successful registration keeps
    /// the same connection identity until explicit unbind, even if no callback arrives.
    fn bind_service_as_user(&self, request: &JobServiceBindRequest,
        connection: Arc<dyn JobServiceConnection>)
        -> Result<Option<Arc<dyn JobServiceBinding>>, JobBindError>;
}
