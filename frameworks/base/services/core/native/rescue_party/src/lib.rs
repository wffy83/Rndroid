// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 RescuePartyObserver's actual system-server singleton and startup consumer.
//! Settings values, properties, PackageWatchdog and callback execution stay with their original
//! shared owners. Unselected mitigation bodies are not readiness prerequisites or substitutes.
#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_rescue_party;
#[cfg(not(native_services_image))]
extern crate native_package_watchdog;
#[cfg(not(native_services_image))]
extern crate native_settings_to_properties_native_flags;

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_core_oj::native_integer_hash_map::{HashMap, Key};
use native_framework::native_device_config as device_config;
use device_config::MonitorCallback;
use native_framework::{native_context_impl::NativeApplicationContext,
    native_handler_runtime::CallbackFailure, native_log_output as log,
    native_system_properties as props};
use native_monitor_client::Monitor;
use crate::native_package_watchdog::{FailureReason, NativePackageWatchdog, ObserverImpact,
    PackageHealthObserver, VersionedPackage};
#[cfg(target_os = "android")]
use native_framework::native_thread_pool_executor::new_single_thread_executor;
#[cfg(not(target_os = "android"))]
use native_thread_pool_executor_client::SingleThreadExecutor;
use std::{cmp::Ordering, sync::{Arc, Mutex, MutexGuard}};

const NAME: &str = "rescue-party-observer";
const OBSERVING_DURATION_MS: i64 = 2 * 24 * 60 * 60 * 1000;
const PROP_ENABLE_RESCUE: &str = "persist.sys.enable_rescue";
const PROP_DEVICE_CONFIG_DISABLE: &str = "persist.device_config.configuration.disable_rescue_party";
const PROP_DISABLE_RESCUE: &str = "persist.sys.disable_rescue";
const PROP_VIRTUAL_DEVICE: &str = "ro.hardware.virtual_device";
const PROP_DISABLE_FACTORY_RESET: &str = "persist.device_config.configuration.disable_rescue_party_factory_reset";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum RescueLevel {
    None = 0,
    ResetSettingsUntrustedDefaults = 1,
    ResetSettingsUntrustedChanges = 2,
    ResetSettingsTrustedDefaults = 3,
    WarmReboot = 4,
    FactoryReset = 5,
}

// Keep original String equality/hash and outer HashMap traversal, including UTF-16.
// This is a key value, not a copied collection engine or a second DeviceConfig authority.
#[derive(Clone, Eq, PartialEq)]
struct Text(Vec<u16>);
impl Key for Text {
    fn class_hash(&self) -> i32 {
        self.0.iter().fold(0i32, |hash, value| hash.wrapping_mul(31).wrapping_add(i32::from(*value)))
    }
    fn compare(&self, other: &Self) -> Ordering { self.0.cmp(&other.0) }
    fn comparable_order(&self,other:&Self)->Option<Ordering>{Some(self.compare(other))}
}
type Set = Arc<native_framework::native_array_set::ArraySet<Vec<u16>>>;
fn new_set()->Set{Arc::new(native_framework::native_array_set::ArraySet::new(
    |value|Ok(value.iter().fold(0i32,|hash,unit|hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))),|value,other|Ok(other==Some(value))))}
struct State {
    package_to_namespaces: HashMap<Text, Set>,
    namespace_to_packages: HashMap<Text, Set>,
}
impl Default for State {
    fn default()->Self {
        // Both values are the actual Set Arc, never a virtual/foreign Clone.
        unsafe { Self { package_to_namespaces: HashMap::new(), namespace_to_packages: HashMap::new() } }
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
static INSTANCE: once_cell::sync::Lazy<(Monitor, Mutex<Option<Arc<RescuePartyObserver>>>)> =
    once_cell::sync::Lazy::new(|| (Monitor::new(), Mutex::new(None)));

/// Original RescuePartyObserver; only this one object owns the two original maps.
pub struct RescuePartyObserver {
    context: NativeApplicationContext,
    watchdog: Arc<NativePackageWatchdog>,
    state: State,
    monitor: Monitor,
}
impl RescuePartyObserver {
    fn get_instance(context: &NativeApplicationContext, watchdog: &Arc<NativePackageWatchdog>) -> Arc<Self> {
        let _class = INSTANCE.0.enter();
        let mut instance = lock(&INSTANCE.1);
        instance.get_or_insert_with(|| Arc::new(Self {
            context: context.clone(), watchdog: watchdog.clone(), state: State::default(), monitor: Monitor::new(),
        })).clone()
    }

    /// SystemServer's original registerHealthObserver, immediately before same Watchdog.noteBoot.
    pub fn register_health_observer(context: &NativeApplicationContext,
        watchdog: &Arc<NativePackageWatchdog>) -> Result<Arc<Self>, CallbackFailure> {
        let observer = Self::get_instance(context, watchdog);
        watchdog.register_health_observer(observer.clone()).map_err(unpaired)?;
        Ok(observer)
    }

    /// Actual ContentProviderHelper.installSystemProviders tail. The provider owns its callback
    /// reference; replacing it retires the old RemoteCallback/executor through the original owner.
    pub fn on_settings_provider_published(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        crate::native_settings_to_properties_native_flags::handle_native_flag_resets(&self.context)?;
        let resolver = self.context.content_resolver()
            .map_err(native_framework::native_context_impl::context_boundary)?;
        let resolver = unsafe {
            native_framework::native_content_runtime::ContentResolverClient::from_owned(
                resolver.into_c_reference())
        };
        // Same original attached bootstrap Thread; construction does not start a worker.
        #[cfg(target_os = "android")]
        let executor = Arc::new(new_single_thread_executor());
        #[cfg(not(target_os = "android"))]
        let executor = Arc::new(unsafe { SingleThreadExecutor::new() });
        device_config::set_monitor_callback(&resolver, executor,
            Arc::new(RescueMonitorCallback {
                context: self.context.clone(), watchdog: self.watchdog.clone(),
            }))
    }

    fn record_access(&self, package: Vec<u16>, namespace: Vec<u16>) -> Result<(), CallbackFailure> {
        let _monitor=self.monitor.enter();
        let first=&self.state.package_to_namespaces;
        let key=Text(package.clone());
        let namespaces=match first.get_key(&key){Some(set)=>set,None=>{
            let set=new_set();first.put(key,set.clone())?;set
        }};
        namespaces.add(Some(Arc::new(namespace.clone())))?;
        let second=&self.state.namespace_to_packages;let key=Text(namespace);
        let packages=second.get_key(&key).unwrap_or_else(new_set);
        packages.add(Some(Arc::new(package)))?;
        second.put(key,packages)?;Ok(())
    }
    fn start_observing(self: &Arc<Self>, namespace: Vec<u16>) -> Result<(), CallbackFailure> {
        let packages={let _monitor=self.monitor.enter();self.state.namespace_to_packages.get_key(&Text(namespace.clone()))};
        let Some(packages)=packages else{return Ok(())};
        let mut names=Vec::new();
        // Original getter returns the same Set before startObserving iterates it.
        let size=packages.size();for index in 0..size{
            names.push((*packages.value_at(index)?.expect("only nonnull recorded package Strings")).clone());
        }
        let packages=names;
        // Log at the original startObservingPackages slot, before Watchdog scheduling.
        let mut message = "Starting to observe: [".to_utf16_vec();
        for (index, package) in packages.iter().enumerate() {
            if index != 0 { message.extend(", ".encode_utf16()); }
            message.extend_from_slice(package);
        }
        message.extend("], updated namespace: ".encode_utf16());
        message.extend_from_slice(&namespace);
        print(4, &message)?;
        // Watchdog's existing package-name DTO is UTF-8. Real Package names come from its
        // Package authority; an unpaired UTF-16 DTO must not silently become a different name.
        let packages = packages.into_iter().map(|package| String::from_utf16(&package)
            .map_err(|_| unpaired("Watchdog package-name DTO has no UTF-16 producer")))
            .collect::<Result<Vec<_>, _>>()?;
        self.watchdog.start_observing_health(self.clone(), packages, OBSERVING_DURATION_MS)
            .map_err(unpaired)
    }
    fn rescue_level(count: i32, may_reboot: bool) -> Result<RescueLevel, CallbackFailure> {
        Ok(match count {
            1 => RescueLevel::ResetSettingsUntrustedDefaults,
            2 => RescueLevel::ResetSettingsUntrustedChanges,
            3 => RescueLevel::ResetSettingsTrustedDefaults,
            4 => if !may_reboot || props::get_boolean(PROP_DISABLE_FACTORY_RESET, false).map_err(CallbackFailure::new)? {
                RescueLevel::ResetSettingsTrustedDefaults
            } else { RescueLevel::WarmReboot },
            5.. => if !may_reboot || props::get_boolean(PROP_DISABLE_FACTORY_RESET, false).map_err(CallbackFailure::new)? {
                RescueLevel::ResetSettingsTrustedDefaults
            } else { RescueLevel::FactoryReset },
            _ => {
                print(5, &format!("Expected positive mitigation count, was {count}").to_utf16_vec())?;
                RescueLevel::None
            }
        })
    }
    fn impact_for_level(level: RescueLevel) -> ObserverImpact {
        match level {
            RescueLevel::ResetSettingsUntrustedDefaults | RescueLevel::ResetSettingsUntrustedChanges => ObserverImpact::Low,
            RescueLevel::ResetSettingsTrustedDefaults | RescueLevel::WarmReboot => ObserverImpact::Medium50,
            RescueLevel::FactoryReset => ObserverImpact::High,
            RescueLevel::None => ObserverImpact::None,
        }
    }
}
struct RescueMonitorCallback {
    context: NativeApplicationContext,
    watchdog: Arc<NativePackageWatchdog>,
}
impl MonitorCallback for RescueMonitorCallback {
    fn on_namespace_update(&self, namespace: Vec<u16>) -> Result<(), CallbackFailure> {
        RescuePartyObserver::get_instance(&self.context, &self.watchdog).start_observing(namespace)
    }
    fn on_device_config_access(&self, package: Vec<u16>, namespace: Vec<u16>) -> Result<(), CallbackFailure> {
        RescuePartyObserver::get_instance(&self.context, &self.watchdog).record_access(package, namespace)
    }
}
fn is_disabled() -> Result<bool, CallbackFailure> {
    if props::get_boolean(PROP_ENABLE_RESCUE, false).map_err(CallbackFailure::new)? { return Ok(false); }
    let reason = if props::get_boolean(PROP_DEVICE_CONFIG_DISABLE, false).map_err(CallbackFailure::new)? {
        Some("Disabled because of DeviceConfig flag")
    } else {
        let kind = native_framework::native_build_time::build_type().map_err(CallbackFailure::new)?;
        if kind == "eng" { Some("Disabled because of eng build") }
        else if kind == "userdebug" && is_usb_active()? { Some("Disabled because of active USB connection") }
        else if props::get_boolean(PROP_DISABLE_RESCUE, false).map_err(CallbackFailure::new)? { Some("Disabled because of manual property") }
        else { None }
    };
    if let Some(reason) = reason { print(2, &reason.to_utf16_vec())?; }
    Ok(reason.is_some())
}
fn is_usb_active() -> Result<bool, CallbackFailure> {
    if props::get_boolean(PROP_VIRTUAL_DEVICE, false).map_err(CallbackFailure::new)? {
        print(2, &"Assuming virtual device is connected over USB".to_utf16_vec())?;
        return Ok(true);
    }
    let path = "/sys/class/android_usb/android0/state".to_utf16_vec();
    let state = native_file_path_client::FilePath::new(Some(&path))
        .map_err(|error| match native_file_path_client::OperationError::from(error).into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(error) => CallbackFailure::new(error),
        })
        .and_then(|file| native_framework::native_file_utils::read_text_file_head(&file, 128, Some(&[])));
    match state {
        Ok(state) => Ok(String::from_utf16_lossy(&state).trim_matches(|character| character <= ' ')
            == "CONFIGURED"),
        Err(error) => {
            let message = "Failed to determine if device was on USB";
            if let Some(readout) = native_framework::native_throwable_sdk::borrowed_readout(&error) {
                unsafe { log::write_exception_utf16(log::SYSTEM, 5, &"RescueParty".to_utf16_vec(),
                    &message.to_utf16_vec(), readout) }
                    .map_err(log::LogPrintFailure::into_callback_failure)?;
            } else {
                log::warning(log::SYSTEM, "RescueParty", &format!("{message}: {error}"));
            }
            Ok(false)
        }
    }
}
impl PackageHealthObserver for RescuePartyObserver {
    fn name(&self) -> &str { NAME }
    fn is_persistent(&self) -> bool { true }
    fn may_observe_package(&self, _: &str) -> Result<bool, String> {
        Err("RescueParty Package module/persistent-app lookup is not paired".to_owned())
    }
    fn on_health_check_failed(&self, _: Option<&VersionedPackage>, _: FailureReason, _: i32)
        -> Result<ObserverImpact, String> {
        Err("RescueParty later package-failure mitigation is not paired".to_owned())
    }
    fn execute(&self, _: Option<&VersionedPackage>, _: FailureReason, _: i32) -> Result<bool, String> {
        Err("RescueParty later package-failure mitigation is not paired".to_owned())
    }
    fn on_boot_loop(&self, count: i32) -> Result<ObserverImpact, CallbackFailure> {
        if is_disabled()? { return Ok(ObserverImpact::None); }
        Ok(Self::impact_for_level(Self::rescue_level(count, true)?))
    }
    fn execute_boot_loop_mitigation(&self, _: i32) -> Result<bool, CallbackFailure> {
        if is_disabled()? { return Ok(false); }
        Err(unpaired("RescueParty selected rescue mitigation is not paired"))
    }
}
fn print(priority: i32, message: &[u16]) -> Result<(), CallbackFailure> {
    native_framework::native_log_println::println_buffer(log::SYSTEM, priority,
        &"RescueParty".to_utf16_vec(), message);
    Ok(())
}
fn unpaired(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn level_to_impact_matches_api34() {
        assert_eq!(RescuePartyObserver::impact_for_level(RescueLevel::ResetSettingsUntrustedDefaults), ObserverImpact::Low);
        assert_eq!(RescuePartyObserver::impact_for_level(RescueLevel::ResetSettingsTrustedDefaults), ObserverImpact::Medium50);
        assert_eq!(RescuePartyObserver::impact_for_level(RescueLevel::FactoryReset), ObserverImpact::High);
    }
    #[test]
    fn api34_has_no_safe_mode_rescue_level() {
        assert_eq!(RescueLevel::WarmReboot as i32, 4);
        assert_eq!(RescueLevel::FactoryReset as i32, 5);
    }
}
