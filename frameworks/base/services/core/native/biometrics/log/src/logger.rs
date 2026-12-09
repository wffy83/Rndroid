// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original logger construction for internal startup/cleanup monitors. Unknown
//! modality is the real ofUnknown value, not a disabled replacement logger.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::{native_context_impl::NativeApplicationContext,
    native_handler_runtime::{CallbackFailure, Handler, Looper},
    native_log_output as log, native_sensor_manager_reference::{SensorManagerReference,
        SensorReference}, native_system_sensor_manager::ContextSensorManager,
    native_throwable_sdk};
use once_cell::sync::Lazy;
use std::sync::Arc;

const TAG: &str = "BiometricLogger";

// BiometricFrameworkStatsLogger's original empty private constructor and single
// class instance. No atom is suppressed here: selected ofUnknown consumers hit
// shouldSkipLogging before the sink, just as the original does.
struct BiometricFrameworkStatsLogger;
static STATS_SINK: Lazy<Arc<BiometricFrameworkStatsLogger>> =
    Lazy::new(|| Arc::new(BiometricFrameworkStatsLogger));

// These are the original ALSProbe constructor fields. Internal enumerate/remove
// clients do not call getProbe/enable or register its SensorEventListener. Positive
// sampling/awaitNext consumers are not exposed as successful operations here.
#[allow(dead_code)]
struct AlsProbe {
    manager: Option<SensorManagerReference>,
    light: Option<SensorReference>,
    timer: Handler,
    max_subscription_time: i64,
    enabled: bool,
    destroyed: bool,
    destroy_requested: bool,
    disable_requested: bool,
    last_ambient_lux: f32,
}
impl AlsProbe {
    fn new(manager: SensorManagerReference) -> Result<Self, CallbackFailure> {
        // ALSProbe(sensorManager) evaluates new Handler(mainLooper) before the
        // delegated constructor's getDefaultSensor(TYPE_LIGHT), never a new thread.
        let timer = Looper::main_handler().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let light = manager.default_sensor(5);
        let absent = light.is_none();
        let mut probe = Self { manager: Some(manager), light, timer,
            max_subscription_time: 60_000, enabled: false, destroyed: false,
            destroy_requested: false, disable_requested: false, last_ambient_lux: -1.0 };
        if absent {
            log::warning_nullable(log::SYSTEM, Some(&units("ALSProbe")),
                Some(&units("No sensor - probe disabled")))?;
            probe.destroyed = true;
        }
        Ok(probe)
    }
}

/// Same original BiometricLogger, including its shared sink and real SensorManager
/// lookup/default-light query. Every internal client/swapAction gets its own probe.
#[allow(dead_code)]
pub struct BiometricLogger {
    stats_modality: i32,
    stats_action: i32,
    stats_client: i32,
    sink: Arc<BiometricFrameworkStatsLogger>,
    probe: AlsProbe,
    first_acquire_time: i64,
    should_log_metrics: bool,
}
impl BiometricLogger {
    /// Original ofUnknown supplies all three literal UNKNOWN enum values.
    pub fn of_unknown(context: &NativeApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        Self::new_internal(context, 0, 0, 0)
    }
    /// Original public BiometricLogger constructor; each call creates its own probe.
    pub fn new(context: &NativeApplicationContext, modality: i32, action: i32, client: i32)
        -> Result<Arc<Self>, CallbackFailure> { Self::new_internal(context, modality, action, client) }
    fn new_internal(context: &NativeApplicationContext, modality: i32, action: i32, client: i32)
        -> Result<Arc<Self>, CallbackFailure> {
        // Original public ctor evaluates sink, then Context.getSystemService, before
        // assigning the private constructor fields and constructing its ALSProbe.
        let sink = Arc::clone(&STATS_SINK);
        let manager = ContextSensorManager::get(context).map_err(
            native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        let probe = AlsProbe::new((*manager).clone())?;
        Ok(Arc::new(Self { stats_modality: modality, stats_action: action,
            stats_client: client, sink, probe, first_acquire_time: 0, should_log_metrics: true }))
    }
    /// Original swapAction constructs another logger; it does not share the probe.
    pub fn swap_action(&self, context: &NativeApplicationContext, action: i32)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::new_internal(context, self.stats_modality, action, self.stats_client)
    }
    fn should_skip_logging(&self) -> Result<bool, CallbackFailure> {
        let skip = self.stats_modality == 0 || self.stats_action == 0;
        if self.stats_modality == 0 {
            warn("Unknown field detected: MODALITY_UNKNOWN, will not report metric")?;
        }
        if self.stats_action == 0 {
            warn("Unknown field detected: ACTION_UNKNOWN, will not report metric")?;
        }
        if self.stats_client == 0 { warn("Unknown field detected: CLIENT_UNKNOWN")?; }
        Ok(skip)
    }
    /// InternalCleanupClient's original health-report call still evaluates all three
    /// original warnings. Its ofUnknown modality then excludes the statistics write.
    pub fn unknown_enrollment_in_hal(&self) -> Result<(), CallbackFailure> {
        if self.should_skip_logging()? { return Ok(()); }
        self.sink.report_unknown_template(self.stats_modality, 3);
        Ok(())
    }
    /// Same actual unknown-modality gate of InternalEnumerateClient's dangling entry.
    pub fn unknown_enrollment_in_framework(&self) -> Result<(), CallbackFailure> {
        if self.should_skip_logging()? { return Ok(()); }
        self.sink.report_unknown_template(self.stats_modality, 2);
        Ok(())
    }
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn warn(value: &str) -> Result<(), CallbackFailure> {
    log::warning_nullable(log::SYSTEM, Some(&units(TAG)), Some(&units(value))).map(|_| ())
}
impl BiometricFrameworkStatsLogger {
    fn report_unknown_template(&self, modality: i32, issue: i32) {
        native_framework::native_framework_stats_log_job_client::biometric_system_health_issue_detected(
            modality, issue, -1);
    }
}
