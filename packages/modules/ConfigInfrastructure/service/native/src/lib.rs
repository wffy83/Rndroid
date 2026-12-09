// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DeviceConfigInit.Lifecycle.
//! The service owns the constructor-selected Context, not DeviceConfig or Settings authority.
use native_application_abi::Context;
use native_handler_runtime::CallbackFailure;

/// Original always-instantiated SystemService. The API-34 false branch has no shell object.
pub struct Lifecycle {
    _context: Context,
}
impl Lifecycle {
    /// Original super(context), then a fresh query of the canonical Framework API.
    pub fn new(context: Context) -> Result<Self, CallbackFailure> {
        let owner = Self { _context: context };
        owner.check_readiness()?;
        Ok(owner)
    }
    fn check_readiness(&self) -> Result<(), CallbackFailure> {
        if native_device_config_sdk_abi::should_start_updatable_service() {
            // The authoritative API-34 implementation returns false. A later APEX's true
            // ShellService branch is not covered by this batch; never fake its publication.
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "DeviceConfigInit readiness=true ShellService path is not implemented",
            )));
        }
        Ok(())
    }
    /// Original onStart makes its own query; constructor results are not reused.
    pub fn on_start_typed(&self) -> Result<(), CallbackFailure> {
        self.check_readiness()
    }
    /// Original inherited SystemService.onBootPhase has no override or side effect.
    pub fn on_boot_phase_typed(&self, _phase: i32) -> Result<(), CallbackFailure> {
        Ok(())
    }
}
