// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IMMS's original service-discovery prefix, through both independent PM queries.
//! Startup, registration and enabled/default-IME reconciliation remain the same IMMS owner's
//! separate callers; returning the continuation below is not a completed systemRunning.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod settings;
pub mod locale_matching;
mod selection;
pub mod switching;
mod binding_controller;
mod method_invoker;
mod additional_subtypes;
mod device_configs;
mod menu_controller;
mod tracker;
mod platform_compat;
mod settings_observer;
mod autofill_controller;
mod visibility;
mod visibility_applier;
mod handwriting_controller;
mod client_state;
mod binder_service;
mod lifecycle;
mod overlay_boolean;
mod service;
pub use lifecycle::Lifecycle;
pub use service::InputMethodManagerService;
#[cfg(target_os = "android")]
use native_framework::{
    native_context_impl,
    native_handler_runtime,
    native_input_method_info,
    native_input_method_subtype,
    native_intent,
    native_log_output,
    native_log_wtf,
    native_package_client,
    native_package_monitor,
    native_process_uid,
    native_system_resources_client,
};
use native_context_impl::NativeApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_input_method_info::InputMethodInfo;
use native_framework::native_input_method_info_context::InputMethodInfoContextMethods;
use native_input_method_subtype::InputMethodSubtype;
use native_package_client::ServiceResolveInfo;
use native_throwable_text_abi::CatchMembership;
use std::collections::HashMap;
use std::sync::Arc;

const TAG: &str = "InputMethodManagerService";
const SERVICE_INTERFACE: &str = "android.view.InputMethod";
const BIND_INPUT_METHOD: &str = "android.permission.BIND_INPUT_METHOD";
const DIRECT_BOOT_AUTO: i32 = 0;
const DIRECT_BOOT_ANY: i32 = 1;

/// Original additional-subtype map values. Lookups retain the actual subtype objects.
#[derive(Default)]
pub struct AdditionalSubtypeMap {
    // Same original ArrayMap and published list objects; no per-query map snapshot.
    entries: std::sync::Mutex<Vec<(String, Arc<Vec<Option<Arc<InputMethodSubtype>>>>)>>,
}
impl AdditionalSubtypeMap {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<(String, Arc<Vec<Option<Arc<InputMethodSubtype>>>>)>> {
        self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Original empty ArrayMap constructor.
    pub fn new() -> Self { Self::default() }
    fn clear(&self) {
        let old = std::mem::take(&mut *self.lock()); drop(old);
    }
    fn get(&self, id: &str) -> Option<Arc<Vec<Option<Arc<InputMethodSubtype>>>>> {
        self.lock().iter().find(|(key, _)| key == id).map(|(_, list)| Arc::clone(list))
    }
    fn insert(&self, id: String, list: Vec<Option<Arc<InputMethodSubtype>>>) {
        let old = {
            let mut entries = self.lock();
            if let Some((_, value)) = entries.iter_mut().find(|(key, _)| key == &id) {
                Some(std::mem::replace(value, Arc::new(list)))
            } else {
                let hash = string_hash(&id);
                let at = entries.iter().position(|(key, _)| string_hash(key) > hash)
                    .unwrap_or(entries.len());
                entries.insert(at, (id, Arc::new(list))); None
            }
        };
        drop(old);
    }
    fn remove(&self, id: &str) {
        let old = { let mut entries = self.lock();
            entries.iter().position(|(key, _)| key == id).map(|at| entries.remove(at)) };
        drop(old);
    }
    fn append_restored(&self, id: &str, subtype: Arc<InputMethodSubtype>) {
        let mut entries = self.lock();
        let (_, list) = entries.iter_mut().find(|(key, _)| key == id)
            .expect("same restored IMI list before publication");
        Arc::make_mut(list).push(Some(subtype));
    }
    fn len(&self) -> usize { self.lock().len() }
    fn is_empty(&self) -> bool { self.len() == 0 }
    fn key_at(&self, index: usize) -> Result<String, CallbackFailure> {
        self.lock().get(index).map(|(key, _)| key.clone()).ok_or_else(||
            native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &format!("Array index out of range: {index}").to_utf16_vec())))
    }
}

fn string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
}

/// IMMS mMethodMap, maintaining ArrayMap's ascending Java String hash/collision order.
#[derive(Default)]
pub struct MethodMap { entries: Vec<(String, Arc<InputMethodInfo>)> }
impl MethodMap {
    fn clear(&mut self) { self.entries.clear(); }
    fn take_entries(&mut self) -> Vec<(String, Arc<InputMethodInfo>)> {
        std::mem::take(&mut self.entries)
    }
    fn ensure_capacity(&mut self, count: usize) {
        if self.entries.capacity() < count { self.entries.reserve(count - self.entries.len()); }
    }
    fn put(&mut self, key: String, value: Arc<InputMethodInfo>) {
        if let Some(entry) = self.entries.iter_mut().find(|(existing, _)| existing == &key) {
            entry.1 = value;
            return;
        }
        let hash = string_hash(&key);
        let at = self.entries.iter().position(|(existing, _)| string_hash(existing) > hash)
            .unwrap_or(self.entries.len());
        self.entries.insert(at, (key, value));
    }
    /// Same original Info instance, not a value reconstructed from the ID.
    pub fn get(&self, id: &str) -> Option<&Arc<InputMethodInfo>> {
        self.entries.iter().find(|(key, _)| key == id).map(|(_, value)| value)
    }
    /// Binder's original nullable UTF-16 String may contain isolated surrogates. Compare
    /// against the real IDs without converting it before the original permission boundary.
    fn get_utf16(&self, id: &[u16]) -> Option<&Arc<InputMethodInfo>> {
        self.entries.iter().find(|(key, _)| key.encode_utf16().eq(id.iter().copied()))
            .map(|(_, value)| value)
    }
    /// Original ArrayMap index order for the subsequent same-owner selection stage.
    pub fn entries(&self) -> &[(String, Arc<InputMethodInfo>)] { &self.entries }
}

/// Original MyPackageMonitor's known-IME-package field, owned only by that monitor.
pub struct MyPackageMonitor {
    known_ime_packages: Vec<String>,
    registration: Arc<native_package_monitor::PackageMonitorRegistration>,
}
impl Default for MyPackageMonitor {
    fn default() -> Self {
        Self { known_ime_packages: Vec::new(), registration: Arc::new(
            native_package_monitor::PackageMonitorRegistration::new(native_process_uid::my_uid() as u32)) }
    }
}
impl MyPackageMonitor {
    fn clear_known_ime_package_names_locked(&mut self) { self.known_ime_packages.clear(); }
    fn add_known_ime_package_name_locked(&mut self, package: String) {
        if self.known_ime_packages.contains(&package) { return; }
        let hash = string_hash(&package);
        let at = self.known_ime_packages.iter().position(|existing| string_hash(existing) > hash)
            .unwrap_or(self.known_ime_packages.len());
        self.known_ime_packages.insert(at, package);
    }
    /// The monitor's original membership set; callbacks must hold the same ImfLock.
    pub fn known_ime_packages(&self) -> &[String] { &self.known_ime_packages }
}

/// Short mutable borrows of the original IMMS instance's fields while its ImfLock is held.
/// This is not a second service/cache owner and does not retain or copy any list/map state.
pub struct ServiceDiscoveryFields<'a> {
    /// Original mSystemReady read at the beginning of buildInputMethodListLocked.
    pub system_ready: bool,
    /// Original counter updated before monitor/list clearing.
    pub method_map_update_count: &'a mut i32,
    /// Original additional-subtype map used by each constructor.
    pub additional_subtype_map: &'a AdditionalSubtypeMap,
    /// Original mMethodMap.
    pub method_map: &'a mut MethodMap,
    /// Original mMethodList, in query-result order.
    pub method_list: &'a mut Vec<Arc<InputMethodInfo>>,
    /// Original MyPackageMonitor; the package set is not moved into PM or a discovery cache.
    pub package_monitor: &'a mut MyPackageMonitor,
}

/// Exact return boundary of this migrated prefix, not a successful whole IMMS boot phase.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiscoveryContinuation {
    /// The original readiness guard logged and returned without querying or mutating lists.
    SystemNotReady,
    /// Continue at Java5260's enabled/default-IME reconciliation in the same owner/lock.
    ReconcileEnabledMethods,
}

fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

fn boundary_string(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

fn resource_failure(mut error: native_system_resources_client::ResourceReadError) -> CallbackFailure {
    if let Some(original) = error.original.take() {
        native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original))
    } else { CallbackFailure::new(error) }
}

fn is_exception(error: &CallbackFailure) -> bool {
    if [CatchMembership::NameNotFound, CatchMembership::IndexOutOfBounds, CatchMembership::NumberFormat]
        .into_iter().any(|membership| native_throwable_sdk::has_catch_membership(error, membership)) { return true; }
    if matches!(native_throwable_sdk::catch_membership(error), Some(CatchMembership::XmlPullParser
        | CatchMembership::Security
        | CatchMembership::IllegalArgument | CatchMembership::NullPointer
        | CatchMembership::MissingResource | CatchMembership::SuperNotCalled
        | CatchMembership::InflateException)) { return true; }
    native_throwable_sdk::borrowed_readout(error).map_or(false,
        |view| view.operations.runtime_exception && !view.operations.java_error)
}

fn report_failed_input_method(id: &str, error: &CallbackFailure) -> Result<(), CallbackFailure> {
    // Original catch(Exception) Slog.wtf receives the same exception, not a diagnostic string.
    let cause = native_throwable_sdk::retained_cause(error)
        .ok_or_else(|| boundary("IMMS caught exception's original Log cause is unavailable"))?;
    unsafe { native_log_wtf::wtf_exception(native_log_output::SYSTEM, TAG,
        &format!("Unable to load input method {id}"), cause) }
        .map_err(native_log_wtf::LogPrintFailure::into_callback_failure)?;
    Ok(())
}

/// Java5132–5171, including Context selection before clearing and fresh flags/result capacity.
/// The caller borrows its real map/list under the original ImfLock; no new lock/queue is added.
pub fn query_input_method_services_internal(context: &NativeApplicationContext, user_id: i32,
    additional_subtypes: &AdditionalSubtypeMap, method_map: &mut MethodMap,
    method_list: &mut Vec<Arc<InputMethodInfo>>, direct_boot_awareness: i32,
    enabled_input_methods: &[String]) -> Result<(), CallbackFailure> {
    query_input_method_services_into(context, user_id, &mut BorrowedDiscovery {
        additional_subtypes, method_map, method_list,
    }, direct_boot_awareness, enabled_input_methods)
}

// Original IMMS fields, not a discovery cache or a general callback framework. The canonical
// service commits each field in a short guard, without taking a map/list Mutex into PM/XML.
pub(in crate::input_method) trait DiscoveryCollections {
    fn clear(&mut self);
    fn reserve(&mut self, count: usize);
    fn parse(&self, context: &NativeApplicationContext, service: Arc<ServiceResolveInfo>, id: &str)
        -> Result<Arc<InputMethodInfo>, CallbackFailure>;
    fn add(&mut self, info: Arc<InputMethodInfo>);
}
struct BorrowedDiscovery<'a> {
    additional_subtypes: &'a AdditionalSubtypeMap,
    method_map: &'a mut MethodMap,
    method_list: &'a mut Vec<Arc<InputMethodInfo>>,
}
impl DiscoveryCollections for BorrowedDiscovery<'_> {
    fn clear(&mut self) { self.method_list.clear(); self.method_map.clear(); }
    fn reserve(&mut self, count: usize) {
        if self.method_list.capacity() < count {
            self.method_list.reserve(count - self.method_list.len());
        }
        self.method_map.ensure_capacity(count);
    }
    fn parse(&self, context: &NativeApplicationContext, service: Arc<ServiceResolveInfo>, id: &str)
        -> Result<Arc<InputMethodInfo>, CallbackFailure> {
        InputMethodInfo::new(context, service, self.additional_subtypes.get(id).as_deref().map(Vec::as_slice))
    }
    fn add(&mut self, info: Arc<InputMethodInfo>) {
        self.method_list.push(info.clone());
        self.method_map.put(info.id().to_owned(), info);
    }
}

pub(in crate::input_method) fn query_input_method_services_into<C: DiscoveryCollections>(
    context: &NativeApplicationContext, user_id: i32, collections: &mut C,
    direct_boot_awareness: i32, enabled_input_methods: &[String]) -> Result<(), CallbackFailure> {
    let derived;
    let user_context = if context.registration_user_id() == user_id { context } else {
        let user = u32::try_from(user_id)
            .map_err(|_| boundary("IMMS createContextAsUser requires a concrete current user"))?;
        // IMMS's actual mContext is the SystemServer Context. This is that original
        // android/system createContextAsUser branch, not a normal APP Context substitute.
        derived = context.create_system_context_as_user(user);
        &derived
    };
    collections.clear();
    let direct_flags = match direct_boot_awareness {
        DIRECT_BOOT_ANY => 0x0008_0000 | 0x0004_0000,
        DIRECT_BOOT_AUTO => 0x1000_0000,
        other => {
            native_log_output::error_record(native_log_output::SYSTEM, TAG,
                &format!("Unknown directBootAwareness={other}. Falling back to DirectBootAwareness.AUTO"));
            0x1000_0000
        }
    };
    let flags = 0x80 | 0x8000 | direct_flags;
    let pm = user_context.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    let intent = native_intent::Intent::with_action(SERVICE_INTERFACE);
    let services = pm.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
        .query_intent_services(&intent, i64::from(flags))?;
    collections.reserve(services.len());
    filter_input_method_services_into(collections, enabled_input_methods, user_context, services)
}

/// Java5173–5219: permission→XML→VR→system/enabled/count threshold, with the original catch.
pub fn filter_input_method_services(additional_subtypes: &AdditionalSubtypeMap,
    method_map: &mut MethodMap, method_list: &mut Vec<Arc<InputMethodInfo>>,
    enabled_input_methods: &[String], context: &NativeApplicationContext,
    services: Vec<ServiceResolveInfo>) -> Result<(), CallbackFailure> {
    filter_input_method_services_into(&mut BorrowedDiscovery {
        additional_subtypes, method_map, method_list,
    }, enabled_input_methods, context, services)
}

fn filter_input_method_services_into<C: DiscoveryCollections>(collections: &mut C,
    enabled_input_methods: &[String], context: &NativeApplicationContext,
    services: Vec<ServiceResolveInfo>) -> Result<(), CallbackFailure> {
    let mut package_count = HashMap::<String, usize>::new();
    for service in services {
        let service = Arc::new(service);
        let ime_id = InputMethodInfo::compute_id(&service);
        if service.service.permission.as_deref() != Some(BIND_INPUT_METHOD) {
            native_log_output::warning_record(native_log_output::SYSTEM, TAG,
                &format!("Skipping input method {ime_id}: it does not require the permission {BIND_INPUT_METHOD}"));
            continue;
        }
        let parsed = collections.parse(context, service.clone(), &ime_id);
        let info = match parsed {
            Ok(info) => info,
            Err(error) if is_exception(&error) => { report_failed_input_method(&ime_id, &error)?; continue; }
            Err(error) => return Err(error), // Error/unknown Native failures are not Exception.
        };
        if info.is_vr_only() { continue; }
        let package_name = &service.service.packageName;
        if service.applicationFlags & 1 != 0 || enabled_input_methods.iter().any(|id| id == info.id())
            || package_count.get(package_name).copied().unwrap_or(0) < native_input_method_info::MAX_IMES_PER_PACKAGE {
            *package_count.entry(package_name.clone()).or_insert(0) += 1;
            collections.add(info);
        }
        // Original DEBUG=false, not a dropped always-on diagnostic or a new policy.
    }
    Ok(())
}

/// Java5221–5259's complete discovery prefix. Each closure reads the original mSettings at
/// the call site shown; no current-user/enabled-settings snapshot/cache is manufactured here.
/// Caller continues the original enabled/default selection only on ReconcileEnabledMethods.
pub fn build_input_method_service_lists_locked<User, Enabled>(context: &NativeApplicationContext,
    fields: ServiceDiscoveryFields<'_>, current_user_id: User, enabled_input_method_names: Enabled)
    -> Result<DiscoveryContinuation, CallbackFailure>
where User: Fn() -> i32, Enabled: FnOnce() -> Result<Vec<String>, CallbackFailure> {
    if !fields.system_ready {
        native_log_output::error_record(native_log_output::SYSTEM, TAG,
            "buildInputMethodListLocked is not allowed until system is ready");
        return Ok(DiscoveryContinuation::SystemNotReady);
    }
    *fields.method_map_update_count = fields.method_map_update_count.wrapping_add(1);
    fields.package_monitor.clear_known_ime_package_names_locked();
    let user = current_user_id();
    let enabled = enabled_input_method_names()?;
    query_input_method_services_internal(context, user, fields.additional_subtype_map,
        fields.method_map, fields.method_list, DIRECT_BOOT_AUTO, &enabled)?;
    // This is a second call on mContext (not userAwareContext), with a distinct PM
    // getter/Intent/caller snapshot and MATCH_DISABLED_COMPONENTS, not first-result reuse.
    let pm = context.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    let intent = native_intent::Intent::with_action(SERVICE_INTERFACE);
    let user = current_user_id();
    let all_services = pm.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
        .query_intent_services_as_user(&intent, 0x200, user)?;
    for service in all_services {
        if service.service.permission.as_deref() == Some(BIND_INPUT_METHOD) {
            fields.package_monitor.add_known_ime_package_name_locked(service.service.packageName);
        }
    }
    Ok(DiscoveryContinuation::ReconcileEnabledMethods)
}
