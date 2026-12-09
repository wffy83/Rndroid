// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Vibrator.java
//   Copyright (C) 2006 The Android Open Source Project

//! Framework SystemVibrator/SystemVibratorManager clients, retained by Context's existing
//! CachedServiceFetcher. No vibrator authority, HAL, private service or per-client thread.
//! Construction, manager queries and inherited configuration. The reached local info query is
//! paired; remote info wire, vibration and listeners remain explicitly incomplete.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_monitor_client::Monitor;
use std::{collections::BTreeMap, sync::{Arc, Mutex, atomic::{AtomicI32, Ordering}}};
use crate::native_vibration_config::VibrationConfig;
use native_system_resources_client::ResourceReadError;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub use crate::native_vibration_attributes::VibrationAttributes;
pub use crate::native_vibration_effect::VibrationEffect;

/// Retains a reached original error's typed owner/readout. Unknown Native
/// diagnostics remain Native; no class is inferred from boxed Display text.
pub fn into_callback_failure(error: Box<dyn std::error::Error + Send + Sync>)
    -> native_handler_runtime::CallbackFailure {
    let error = match error.downcast::<native_handler_runtime::CallbackFailure>() {
        Ok(error) => return *error, Err(error) => error,
    };
    let error = match error.downcast::<binder::Status>() {
        Ok(error) => return native_binder_failure_sdk::status_to_callback_failure(*error),
        Err(error) => error,
    };
    let error = match error.downcast::<ResourceReadError>() {
        Ok(error) => return (*error).into_callback_failure(), Err(error) => error,
    };
    native_handler_runtime::CallbackFailure::from_boxed(error)
}
extern "C" { fn native_vibrator_manager_new_token() -> *mut binder::unstable_api::AIBinder; }
mod manager_service;
mod playback_wire;
mod system_info;
mod sdk;

/// Native representation of the original returned int[]: callers share the cached array,
/// including element changes. This is not a second ID cache or a frozen/copy-on-write list.
pub struct VibratorIds(Box<[AtomicI32]>);
impl VibratorIds {
    fn new(ids: Vec<i32>) -> Self {
        Self(ids.into_iter().map(AtomicI32::new).collect::<Vec<_>>().into_boxed_slice())
    }
    pub fn values(&self) -> &[AtomicI32] { &self.0 }
}

#[repr(transparent)]
pub struct SystemVibratorManager {
    storage: std::mem::ManuallyDrop<SystemVibratorManagerData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
pub struct SystemVibratorManagerData {
    _package: String,
    _token: binder::SpIBinder,
    service: Option<manager_service::Service>,
    monitor: Monitor,
    ids: Mutex<Option<Arc<VibratorIds>>>,
    // Original SingleVibrator objects' immutable info fields, indexed by requested ID. A
    // NullVibrator result is not cached. No vibration/listener implementation is implied.
    vibrators: Mutex<BTreeMap<i32, crate::native_vibrator_info::InfoLease>>,
}

impl std::ops::Deref for SystemVibratorManager {
    type Target = SystemVibratorManagerData;
    #[inline(always)]
    fn deref(&self) -> &SystemVibratorManagerData { &self.storage }
}
impl std::ops::DerefMut for SystemVibratorManager {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut SystemVibratorManagerData { &mut self.storage }
}
impl Drop for SystemVibratorManager {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}
impl SystemVibratorManager {
    fn vibrate(&self, uid: i32, display: i32, package: Option<&str>,
        effect: &crate::native_vibration_effect::combined::CombinedVibration, reason: Option<&str>,
        attributes: &crate::native_vibration_attributes::VibrationAttributes,
    ) -> std::result::Result<(), native_handler_runtime::CallbackFailure> {
        let Some(service) = &self.service else {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "VibratorManager",
                "Failed to vibrate; no vibrator manager service.");
            return Ok(());
        };
        match service.vibrate(uid, display, package, effect, reason, attributes, &self._token) {
            Ok(()) => Ok(()),
            Err(error) if native_binder_death::is_remote_callback_failure(&error) => {
                let readout = native_throwable_sdk::borrowed_readout(&error).ok_or_else(|| error.clone())?;
                unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
                    &"VibratorManager".to_utf16_vec(), &"Failed to vibrate.".to_utf16_vec(), readout) }
                    .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
            }
            Err(error) => Err(error),
        }
    }
    /// Original cancel(int), including no-service warning and Remote-only catch.
    /// A present service receives the original filter and this manager's same token.
    pub fn cancel(&self, usage_filter: i32) -> std::result::Result<(), native_handler_runtime::CallbackFailure> {
        let Some(service) = &self.service else {
            crate::native_log_output::warning_nullable(crate::native_log_output::MAIN,
                Some(&"VibratorManager".to_utf16_vec()),
                Some(&"Failed to cancel vibration; no vibrator manager service.".to_utf16_vec()))?;
            return Ok(());
        };
        match service.cancel(usage_filter, &self._token) {
            Ok(()) => Ok(()),
            Err(error) if native_binder_death::is_remote_callback_failure(&error) => {
                let readout = native_throwable_sdk::borrowed_readout(&error).ok_or_else(|| error.clone())?;
                unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
                    &"VibratorManager".to_utf16_vec(),
                    &"Failed to cancel vibration.".to_utf16_vec(), readout) }
                    .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
            }
            Err(error) => Err(error),
        }
    }
    /// Context obtains opPackageName at the original superclass-constructor position.
    pub fn new(package: String) -> Result<Arc<Self>> {
        let token = unsafe { binder::unstable_api::new_spibinder(native_vibrator_manager_new_token()) }
            .expect("original BBinder allocation");
        let monitor = Monitor::new();
        let service = manager_service::Service::as_interface(
            native_framework_service_manager::get_service("vibrator_manager")?);
        Ok(Arc::new(Self { storage: std::mem::ManuallyDrop::new(SystemVibratorManagerData { _package: package, _token: token, service, monitor,
            ids: Mutex::new(None), vibrators: Mutex::new(BTreeMap::new()) }), }))
    }
    /// Original getVibratorIds: retain the returned array, not a per-call ID refresh/copy.
    /// A null wire array remains null and uncached; no-service fallback is also not cached.
    pub fn vibrator_ids(&self) -> Result<Option<Arc<VibratorIds>>> {
        let _monitor = self.monitor.enter();
        if let Some(ids) = self.ids.lock().expect("vibrator ids cache").clone() {
            return Ok(Some(ids));
        }
        let Some(service) = &self.service else {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "VibratorManager",
                "Failed to retrieve vibrator ids; no vibrator manager service.");
            return Ok(Some(Arc::new(VibratorIds::new(Vec::new()))));
        };
        let ids = service.ids().map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })?.map(|ids| Arc::new(VibratorIds::new(ids)));
        *self.ids.lock().expect("vibrator ids cache") = ids.clone();
        Ok(ids)
    }
    fn vibrator_info(&self, id: i32) -> Result<Option<crate::native_vibrator_info::InfoLease>> {
        let _monitor = self.monitor.enter();
        if let Some(info) = self.vibrators.lock().expect("vibrator cache").get(&id) {
            return Ok(Some(info.clone()));
        }
        let Some(service) = &self.service else {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "VibratorManager",
                "Failed to retrieve vibrator; no vibrator manager service.");
            return Ok(None);
        };
        let info = service.info(id).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })?;
        if let Some(info) = &info {
            self.vibrators.lock().expect("vibrator cache").insert(id, info.clone());
        }
        Ok(info)
    }
}

pub struct SystemVibrator {
    monitor: Monitor,
    _package: String,
    resources: Option<native_system_resources_client::Resources>,
    config: Mutex<Option<Arc<VibrationConfig>>>,
    manager: Arc<SystemVibratorManager>,
    info: Mutex<Option<crate::native_vibrator_info::InfoLease>>,
}
impl SystemVibrator {
    /// Original SystemVibrator wraps the effect once before the cached manager dispatch.
    pub fn vibrate(&self, uid: i32, display: i32, package: Option<&str>,
        effect: crate::native_vibration_effect::VibrationEffect, reason: Option<&str>,
        attributes: &crate::native_vibration_attributes::VibrationAttributes,
    ) -> std::result::Result<(), native_handler_runtime::CallbackFailure> {
        let effect = crate::native_vibration_effect::combined::CombinedVibration::parallel(Arc::new(effect))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        self.manager.vibrate(uid, display, package, &effect, reason, attributes)
    }

    /// Same capability snapshot used by Vibrator.areAllPrimitivesSupported.
    pub fn all_primitives_supported(&self, primitives: &[i32]) -> Result<bool> {
        let info = self.info()?;
        Ok(primitives.iter().all(|&id| info.is_primitive_supported(id)))
    }
    /// Original SystemVibrator.cancel(int) on its same Context-cached manager.
    pub fn cancel(&self, usage_filter: i32) -> std::result::Result<(), native_handler_runtime::CallbackFailure> {
        self.manager.cancel(usage_filter)
    }
    /// Public hasVibrator checks the same manager's live/cached ID array. It
    /// does not call getInfo, cache a boolean, or replace the manager's null array.
    pub fn has_vibrator(&self) -> Result<bool> {
        let ids = self.manager.vibrator_ids()?.ok_or_else(||
            Box::new(native_throwable_sdk::null_pointer_failure())
                as Box<dyn std::error::Error + Send + Sync>)?;
        Ok(!ids.values().is_empty())
    }
    /// Creates an escaping API view of this same original allocation. The
    /// Context root is supplied by its Context-cached outward receiver.
    pub fn sdk_reference(self: &Arc<Self>, context: native_application_abi::SharedReference)
        -> native_vibrator_reference::VibratorReference {
        sdk::reference(self,context)
    }
    /// Context performs the superclass package/resources reads, then its nested cached
    /// VibratorManager fetch. Outward Context views retain the same Context without a cycle.
    pub fn new(package: String, resources: Option<native_system_resources_client::Resources>,
        manager: Arc<SystemVibratorManager>) -> Arc<Self> {
        Arc::new(Self { monitor: Monitor::new(), _package: package, resources,
            config: Mutex::new(None), manager, info: Mutex::new(None) })
    }
    fn info(&self) -> Result<crate::native_vibrator_info::InfoLease> {
        let _monitor = self.monitor.enter();
        if let Some(info) = self.info.lock().expect("system vibrator info").as_ref() {
            return Ok(info.clone());
        }
        let ids = self.manager.vibrator_ids()?.ok_or_else(||
            native_binder_death::proxy::project_native_aidl_status(
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some("vibratorIds"))))?;
        let info = if ids.values().is_empty() {
            system_info::no_vibrator()
        } else {
            let mut infos = Vec::with_capacity(ids.values().len());
            for id in ids.values() {
                let id = id.load(Ordering::Relaxed);
                let Some(info) = self.manager.vibrator_info(id)? else {
                    crate::native_log_output::warning_record(crate::native_log_output::MAIN, "Vibrator",
                        &format!("Vibrator manager service not ready; Info not yet available for vibrator: {id}"));
                    return Ok(system_info::empty()); // Original unready result is not cached.
                };
                infos.push(info);
            }
            if infos.len() == 1 { infos[0].with_id(-1) } else { system_info::merged(&infos) }
        };
        *self.info.lock().expect("system vibrator info") = Some(info.clone());
        Ok(info)
    }
    /// Inherited Vibrator.hasFrequencyControl observes the same cached SystemVibrator info,
    /// including original pre-ready retry and MultiVibratorInfo frequency-profile intersection.
    pub fn has_frequency_control(&self) -> Result<bool> {
        Ok(self.info()?.has_capability((1 << 9) | (1 << 10)))
    }
    fn config(&self) -> std::result::Result<Arc<VibrationConfig>, ResourceReadError> {
        // Vibrator's volatile field, not SystemVibrator's mLock: misses may race and each
        // constructor may read resources. Never retain a cache lock over resource callbacks.
        if self.config.lock().unwrap_or_else(|error| error.into_inner()).is_none() {
            let value = Arc::new(VibrationConfig::new(self.resources.as_ref())?);
            *self.config.lock().unwrap_or_else(|error| error.into_inner()) = Some(value);
        }
        Ok(self.config.lock().unwrap_or_else(|error| error.into_inner()).as_ref()
            .expect("Vibrator config is not cleared").clone())
    }
    /// Inherited Vibrator.getDefaultVibrationIntensity; no HAL query or service-local defaults.
    pub fn default_vibration_intensity(&self, usage: i32) -> std::result::Result<i32, ResourceReadError> {
        Ok(self.config()?.default_vibration_intensity(usage))
    }
    /// Inherited Vibrator.getHapticChannelMaximumAmplitude.
    pub fn haptic_channel_maximum_amplitude(&self) -> std::result::Result<f32, ResourceReadError> {
        Ok(self.config()?.haptic_channel_maximum_amplitude())
    }
}
