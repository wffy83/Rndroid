// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ThermalManagerService.ThermalHalAidlWrapper. The HAL remains the original vendor
//! Binder process; this is only the original service-side wrapper and callback.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use android_hardware_thermal::aidl::android::hardware::thermal::{
    IThermal::IThermal,
    IThermalChangedCallback::{IThermalChangedCallback, BnThermalChangedCallback},
    Temperature::Temperature as HalTemperature,
    TemperatureType::TemperatureType,
    TemperatureThreshold::TemperatureThreshold,
    CoolingType::CoolingType,
};
use std::sync::Weak;

const SERVICE: &str = "android.hardware.thermal.IThermal/default";
const TAG: &str = "ThermalHalWrapper";
pub(super) struct AidlHal {
    monitor: Monitor,
    instance: Mutex<Option<Strong<dyn IThermal>>>,
    recipient: native_framework::native_binder_death::BinderDeathRecipient,
    callback: Strong<dyn IThermalChangedCallback>,
}
struct Callback(Weak<ThermalManagerService>);
impl Interface for Callback {}
impl IThermalChangedCallback for Callback {
    fn notifyThrottling(&self, temperature: &HalTemperature) -> binder::Result<()> {
        // Unlike getCurrentTemperatures, the callback does not sanitize a bad HAL status.
        let temperature = convert(temperature, temperature.throttlingStatus.0)?;
        let _identity = BinderCallingIdentity::clear();
        self.0.upgrade().expect("published Thermal owner").temperature_changed(temperature, true)
    }
}
fn convert(value: &HalTemperature, status: i32) -> binder::Result<Arc<Temperature>> {
    Temperature::new(value.value, value.r#type.0,
        Some(value.name.to_utf16_vec()), status).map(Arc::new)
}
fn remote(error: &Status) -> bool {
    native_framework::native_binder_death::is_remote_aidl_exception_status(error)
}
fn invalid(error: &Status) -> bool {
    matches!(error.exception_code(), binder::ExceptionCode::ILLEGAL_ARGUMENT
        | binder::ExceptionCode::ILLEGAL_STATE)
}
fn log_failure(message: &str, original: Status) -> binder::Result<()> {
    super::log_callback_failure(TAG, message,
        native_framework::native_binder_death::failure::status_to_callback_failure(original))
}
impl AidlHal {
    pub(super) fn new(owner: Weak<ThermalManagerService>) -> Arc<Self> {
        let callback = BnThermalChangedCallback::new_binder(Callback(owner), BinderFeatures::default());
        Arc::new_cyclic(|weak: &Weak<Self>| {
            let death_owner = weak.clone();
            let recipient = native_framework::native_binder_death::BinderDeathRecipient::new_fallible(move |_| {
                let Some(wrapper) = death_owner.upgrade() else { return Ok(()); };
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    TAG, "Thermal AIDL HAL died, reconnecting...");
                wrapper.connect().map(|_| ()).map_err(
                    native_framework::native_binder_failure_sdk::status_to_callback_failure)
            });
            Self { monitor: Monitor::new(), instance: Mutex::new(None), recipient, callback }
        })
    }
    pub(super) fn connect(self: &Arc<Self>) -> binder::Result<bool> {
        let _monitor = self.monitor.enter();
        let instance = native_framework::native_framework_service_manager::wait_for_declared_service(SERVICE)
            .map_err(|original| native_framework::native_binder_failure_sdk::callback_failure_to_status(
                native_framework::native_handler_runtime::CallbackFailure::new(original)))?;
        let Some(binder) = instance else { return Ok(lock(&self.instance).is_some()); };
        let instance = <dyn IThermal>::try_from(binder.clone()).map_err(Status::from)?;
        // Publish mInstance before linkToDeath/register, just as the original wrapper does.
        let previous = lock(&self.instance).replace(instance);
        drop(previous); // Never hold storage while releasing an old Binder interface.
        // One original `this` recipient is linked on every reconnect. Its original framework
        // owner retains each Binder registration/root; replacing mInstance does not unlink it.
        if let Err(original) = self.recipient.link_rooted(&binder, self) {
            let original = original.original_link_exception_status();
            if !remote(&original) { return Err(original); }
            log_failure("Unable to connect IThermal AIDL instance", original)?;
            self.connect()?;
        }
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
            TAG, "Thermal HAL AIDL service connected.");
        // Re-read after a possible recursive reconnect, rather than registering on a stale
        // local interface. No storage Mutex is held across a remote HAL call.
        let instance = self.instance().expect("original mInstance remains published");
        if let Err(original) = instance.registerThermalChangedCallback(&self.callback) {
            if invalid(&original) {
                log_failure("Couldn't registerThermalChangedCallback due to invalid status", original)?;
            } else if remote(&original) {
                log_failure("Unable to connect IThermal AIDL instance", original)?;
                self.connect()?;
            } else { return Err(original); }
        }
        Ok(lock(&self.instance).is_some())
    }
    fn instance(&self) -> Option<Strong<dyn IThermal>> {
        lock(&self.instance).clone()
    }
    fn query_error(self: &Arc<Self>, original: Status, invalid_message: &str, remote_message: &str)
        -> binder::Result<()> {
        if invalid(&original) { log_failure(invalid_message, original) }
        else if remote(&original) {
            log_failure(remote_message, original)?;
            self.connect().map(|_| ())
        } else { Err(original) }
    }
    pub(super) fn temperatures(self: &Arc<Self>, kind: Option<i32>) -> binder::Result<Vec<Arc<Temperature>>> {
        let _monitor = self.monitor.enter();
        let mut output = Vec::new();
        let Some(instance) = self.instance() else { return Ok(output); };
        let values = match kind {
            Some(kind) => instance.getTemperaturesWithType(TemperatureType(kind)),
            None => instance.getTemperatures(),
        };
        let process = (|| {
            for value in values? {
                let mut status = value.throttlingStatus.0;
                if !(0..=6).contains(&status) {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                        TAG, &format!("Invalid temperature status {status} received from AIDL HAL"));
                    status = 0;
                }
                if kind.map_or(false, |kind| value.r#type.0 != kind) { continue; }
                output.push(convert(&value, status)?);
            }
            Ok(())
        })();
        if let Err(original) = process {
            // The original catch surrounds the entire loop and returns the already appended
            // prefix, rather than dropping a good prefix or retrying the query itself.
            self.query_error(original, "Couldn't getCurrentCoolingDevices due to invalid status",
                "Couldn't getCurrentTemperatures, reconnecting")?;
        }
        Ok(output)
    }
    pub(super) fn cooling_devices(self: &Arc<Self>, kind: Option<i32>) -> binder::Result<Vec<CoolingDevice>> {
        let _monitor = self.monitor.enter();
        let mut output = Vec::new();
        let Some(instance) = self.instance() else { return Ok(output); };
        let values = match kind {
            Some(kind) => instance.getCoolingDevicesWithType(CoolingType(kind)),
            None => instance.getCoolingDevices(),
        };
        match values {
            Ok(values) => for value in values {
                if !CoolingDevice::is_valid_type(value.r#type.0) {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                        TAG, &format!("Invalid cooling device type {} from AIDL HAL", value.r#type.0));
                    continue;
                }
                if kind.map_or(false, |kind| value.r#type.0 != kind) { continue; }
                let device = match CoolingDevice::new(value.value, value.r#type.0,
                    Some(value.name.to_utf16_vec())) {
                    Ok(device) => device,
                    Err(original) => {
                        self.query_error(original,
                            "Couldn't getCurrentCoolingDevices due to invalid status",
                            "Couldn't getCurrentCoolingDevices, reconnecting")?;
                        break;
                    }
                };
                output.push(device);
            },
            Err(original) => self.query_error(original,
                "Couldn't getCurrentCoolingDevices due to invalid status",
                "Couldn't getCurrentCoolingDevices, reconnecting")?,
        }
        Ok(output)
    }
    pub(super) fn thresholds(self: &Arc<Self>, kind: Option<i32>) -> binder::Result<Vec<TemperatureThreshold>> {
        let _monitor = self.monitor.enter();
        let Some(instance) = self.instance() else { return Ok(Vec::new()); };
        let values = match kind {
            Some(kind) => instance.getTemperatureThresholdsWithType(TemperatureType(kind)),
            None => instance.getTemperatureThresholds(),
        };
        match values {
            Ok(values) => Ok(values.into_iter().filter(|value|
                kind.map_or(true, |kind| value.r#type.0 == kind)).collect()),
            Err(original) => {
                self.query_error(original, "Couldn't getTemperatureThresholds due to invalid status",
                    "Couldn't getTemperatureThresholds, reconnecting...")?;
                Ok(Vec::new())
            },
        }
    }
}
