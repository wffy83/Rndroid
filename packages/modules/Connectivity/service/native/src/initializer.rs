// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ConnectivityServiceInitializer owner and SystemService lifecycle.
//! Independent Ethernet/IpSec/ConnectivityNative/NSD/Nearby owners remain explicitly deferred
//! only in the admitted core-recovery composition. This is not normal-product completion.
use crate::constructor_policy::ConstructorPolicyStage;
use crate::constructor_post_policy::ConstructorPostPolicyStage;
use crate::constructor_prefix::ConstructorPrefix;
use crate::constructor_tail::{ConnectivityServiceProduction, constructor_tail_failure};
use native_context_sdk::Context;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_handler_runtime::CallbackFailure;
use native_settings_int_sdk::NativeSettingsIntClient;
use std::sync::Arc;

const TAG: &str = "ConnectivityServiceInitializer";

/// One original initializer retains the same constructed ConnectivityService authority.
pub struct ConnectivityServiceInitializer {
    _context: Context,
    service: Arc<ConnectivityServiceProduction>,
}
impl ConnectivityServiceInitializer {
    /// Constructs at the original SystemServer initializer slot using the same Context and
    /// existing Settings capabilities. Accepted constructor side effects are not rolled back.
    pub fn new(context: Context, settings: NativeSettingsIntClient,
        config: SystemServerDeviceConfig, core_diagnostic: bool) -> Result<Self, CallbackFailure> {
        if !core_diagnostic {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Normal ConnectivityInitializer independent service composition is unfinished; diagnostic deferral is not enabled")));
        }
        native_log_output::warning(native_log_output::SYSTEM, "SystemServer",
            "CORE DIAGNOSTIC: explicitly deferring independent Ethernet/IpSec/ConnectivityNative/NSD/Nearby owners; not full ConnectivityInitializer or normal boot acceptance");
        let prefix = ConstructorPrefix::begin(context.clone(), &settings)
            .map_err(|error| error.into_callback_failure())?;
        let policy = ConstructorPolicyStage::continue_from(prefix)
            .map_err(|error| error.into_callback_failure())?;
        let post_policy = ConstructorPostPolicyStage::continue_from(policy)
            .map_err(|error| error.into_callback_failure())?;
        let service = ConnectivityServiceProduction::complete(post_policy, settings, &config)
            .map_err(constructor_tail_failure)?;
        Ok(Self { _context: context, service })
    }

    /// Original onStart publishes this same Binder with allowIsolated=false.
    pub fn on_start_typed(&self) -> Result<(), CallbackFailure> {
        native_log_output::info_record(native_log_output::MAIN, TAG, "Registering connectivity");
        native_framework_service_manager_client::add_service("connectivity", self.service.as_binder())
            .map_err(CallbackFailure::new)
    }

    /// Original phases affect only the independently deferred Nearby/Ethernet siblings.
    /// ConnectivityService.systemReady remains at SystemServer's separate manager/Binder call.
    pub fn on_boot_phase_typed(&self, _phase: i32) -> Result<(), CallbackFailure> { Ok(()) }
}
