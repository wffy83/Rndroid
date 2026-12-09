// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original UsageStatsManagerInternal reference, through the shared LocalServices registry.
#![allow(missing_docs)]

#[cfg(native_services_image)]
use native_framework::native_context_abi;
#[cfg(not(native_services_image))]
extern crate self as native_usage_stats_internal_client;

#[cfg(target_os = "android")]
use native_framework::native_configuration;
#[cfg(target_os = "android")]
use native_framework::native_intent;

use native_framework::native_local_services::LocalService;
use native_context_abi::StatusRef;
use native_configuration::{wire::ConfigurationWire, Configuration};
pub use native_usage_stats_value_client::UsageStatsValue;
use std::ffi::c_void;
use std::sync::Arc;
use native_intent::ComponentName;

pub const SERVICE_NAME: &str = "android.app.usage.UsageStatsManagerInternal";
pub type Failure = unsafe extern "C" fn(*mut c_void, *const u8, usize);

/// Synchronous return from the original UsageEventListener callback. The borrowed status is
/// copied by UsageStats before the producing owner releases it.
pub type UsageEventReply = unsafe extern "C" fn(*mut c_void, StatusRef);

/// Borrowed UTF-8 result from the original event owner; valid only during the call.
pub type UsageEventString = unsafe extern "C" fn(*mut c_void, *const u8, usize);

/// One complete UsageEvents.Event, not a reconstructed (package,eventType) notification.
/// Its owner retains the unprojected fields and performs all access and reference accounting.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UsageEventReference {
    pub data: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    pub package: unsafe extern "C" fn(*const c_void, UsageEventString, *mut c_void),
    pub event_type: unsafe extern "C" fn(*const c_void) -> i32,
    pub timestamp: unsafe extern "C" fn(*const c_void) -> i64,
    pub instance_id: unsafe extern "C" fn(*const c_void) -> i32,
}

/// Retained event reference suitable for the original listener's asynchronous Handler message.
pub struct UsageEvent(UsageEventReference);
// Owner operations expose immutable fields after reportEvent's timestamp/flag update.
unsafe impl Send for UsageEvent {}
unsafe impl Sync for UsageEvent {}
impl UsageEvent {
    /// Adopts an event reference from its original allocating owner.
    /// # Safety
    /// The reference must transfer one live owned reference. All operations must belong to
    /// that resident owner and accept this data pointer until the final release.
    pub unsafe fn from_owned(reference: UsageEventReference) -> Self { Self(reference) }
    /// Retains an event borrowed from its original allocating owner.
    /// # Safety
    /// The supplied reference and its paired owner operations must remain live through this
    /// synchronous retain call, and the retain must create an independently releasable reference.
    pub unsafe fn retain_borrowed(reference: &UsageEventReference) -> Self {
        (reference.retain)(reference.data);
        Self(*reference)
    }
    pub fn as_reference(&self) -> &UsageEventReference { &self.0 }
    pub fn package(&self) -> String {
        unsafe extern "C" fn receive(output: *mut c_void, bytes: *const u8, length: usize) {
            let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(bytes, length) };
            *output.cast::<String>() = std::str::from_utf8_unchecked(bytes).to_owned();
        }
        let mut package = String::new();
        unsafe { (self.0.package)(self.0.data, receive, (&mut package as *mut String).cast()); }
        package
    }
    pub fn event_type(&self) -> i32 { unsafe { (self.0.event_type)(self.0.data) } }
    pub fn timestamp(&self) -> i64 { unsafe { (self.0.timestamp)(self.0.data) } }
    pub fn instance_id(&self) -> i32 { unsafe { (self.0.instance_id)(self.0.data) } }
}
impl Clone for UsageEvent {
    fn clone(&self) -> Self { unsafe { Self::retain_borrowed(&self.0) } }
}
impl Drop for UsageEvent {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}

/// Synchronous result from an estimated-launch-time listener's original void callback.
/// UsageStats copies the borrowed failure before the producer releases it.
pub type LaunchTimeReply = unsafe extern "C" fn(*mut c_void, StatusRef);

/// Transfers one strong reference to the same Framework UsageStats value DSO. The client
/// adopts it; no private UsageStats model or raw Parcel buffer is stored in this LocalService.
pub type UsageStatsItem = unsafe extern "C" fn(*mut c_void, *const c_void);
/// Completes the original nullable list query and retains its error category.
pub type UsageStatsQueryReply = unsafe extern "C" fn(*mut c_void, bool, StatusRef);

/// One original listener object. `identity` is its stable object data pointer, not a trait
/// vtable; retain/release operate on the same producer-owned reference across images.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UsageEventListener {
    pub identity: usize,
    /// Original listener hashCode, fixed by its producer for the object's lifetime.
    pub identity_hash: i32,
    pub context: *mut c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void, i32, *const UsageEventReference,
        UsageEventReply, *mut c_void),
    pub retain: unsafe extern "C" fn(*mut c_void),
    pub release: unsafe extern "C" fn(*mut c_void),
}

/// One original `EstimatedLaunchTimeChangedListener` object. Identity is its stable object
/// data pointer, while retain/release transfer the same producer-owned strong reference.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct EstimatedLaunchTimeChangedListener {
    /// Stable object identity used by CopyOnWriteArraySet equality and unregister.
    pub identity: usize,
    /// Callback producer's object context; UsageStats does not inspect or cast it.
    pub context: *mut c_void,
    /// Invokes the callback with user, package UTF-8 bytes and wall-clock estimate.
    pub invoke: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize, i64,
        LaunchTimeReply, *mut c_void),
    /// Retains one producer-owned strong reference on first successful insertion.
    pub retain: unsafe extern "C" fn(*mut c_void),
    /// Releases the retained reference after the final snapshot/registration drops.
    pub release: unsafe extern "C" fn(*mut c_void),
}

/// Original same-process LocalService table. New platform-only operations use Rust slots;
/// the existing C slots remain paired with their callers, without another UsageStats owner.
#[repr(C)]
pub struct UsageStatsInternalTable {
    pub report_event: unsafe extern "C" fn(*mut c_void, *const u8, usize, i32, i32,
        *mut c_void, Failure) -> bool,
    pub get_app_standby_bucket: unsafe extern "C" fn(*mut c_void, *const u8, usize, i32, i64,
        *mut c_void, Failure) -> i32,
    pub register_listener: unsafe extern "C" fn(*mut c_void, *const UsageEventListener),
    pub unregister_listener: unsafe extern "C" fn(*mut c_void, usize),
    pub query_usage_stats_for_user: unsafe extern "C" fn(*mut c_void, i32, i32, i64, i64,
        bool, UsageStatsItem, UsageStatsQueryReply, *mut c_void),
    /// Registers one listener on the live UsageStatsService CopyOnWriteArraySet owner.
    pub register_launch_time_changed_listener: unsafe extern "C" fn(*mut c_void,
        *const EstimatedLaunchTimeChangedListener),
    /// Removes only the matching original listener identity.
    pub unregister_launch_time_changed_listener: unsafe extern "C" fn(*mut c_void, usize),
    /// Same-platform original getter, retaining the same owner's exact error and source.
    pub get_estimated_package_launch_time: unsafe fn(*mut c_void, &str, i32)
        -> Result<i64, native_handler_runtime::CallbackFailure>,
    /// The borrowed configuration is copied by UsageStats before this call returns.
    pub report_configuration_change: unsafe extern "C" fn(*mut c_void,
        *const ConfigurationWire, i32, *mut c_void, Failure) -> bool,
    /// Returns null on success or transfers an owned shared Runtime CallbackFailure.
    pub set_last_job_run_time: unsafe extern "C" fn(*mut c_void,
        *const u8, usize, i32, i64) -> *mut c_void,
    /// UsageStatsManagerInternal.getIdleUidsForUser directly forwards to AppStandbyController.
    /// The returned slice is borrowed only during reply; an error is an owned Runtime failure.
    pub get_idle_uids_for_user: unsafe extern "C" fn(*mut c_void, i32,
        unsafe extern "C" fn(*mut c_void, *const i32, usize), *mut c_void) -> *mut c_void,
    /// Original component report overload, synchronous same-platform Rust only. The owner
    /// copies the complete Event before enqueue; no new C definition or APP carrier exists.
    pub report_activity_event: unsafe fn(*mut c_void, &ComponentName, i32, i32, i32,
        Option<&ComponentName>) -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Same-platform direct original package overload; preserve the allocating
    /// Runtime failure through AMS OOM instead of the older C string readout.
    pub report_package_event: unsafe fn(*mut c_void, &str, i32, i32)
        -> Result<(), native_handler_runtime::CallbackFailure>,
    /// Original LocalService delegate, synchronous same-platform Rust only. The AppStandby
    /// owner copies the record onto its existing Handler before this call returns.
    pub report_content_provider_usage: unsafe fn(*mut c_void, &str, &str, i32)
        -> Result<(), native_handler_runtime::CallbackFailure>,
}

#[derive(Clone)]
pub struct UsageStatsInternal(Arc<LocalService>);
impl UsageStatsInternal {
    /// Original UsageStatsManagerInternal.reportContentProviderUsage. Uses this retained
    /// LocalService reference; no registry lookup, Binder identity change or Usage lock.
    pub fn report_content_provider_usage(&self, authority: &str, package: &str, user: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        unsafe { (self.0.table::<UsageStatsInternalTable>().report_content_provider_usage)(
            self.0.context(), authority, package, user) }
    }

    /// Original UsageStatsManagerInternal.reportEvent(String,user,event).
    pub fn report_package_event(&self, package: &str, user: i32, kind: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        unsafe { (self.0.table::<UsageStatsInternalTable>().report_package_event)(
            self.0.context(), package, user, kind) }
    }

    /// UsageStatsManagerInternal.reportEvent(ComponentName,...), retaining the class,
    /// instance id and nullable task root instead of reducing it to a package-only report.
    pub fn report_activity_event(&self, component: &ComponentName, user: i32, kind: i32,
        instance: i32, task_root: Option<&ComponentName>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        unsafe { (self.0.table::<UsageStatsInternalTable>().report_activity_event)(
            self.0.context(), component, user, kind, instance, task_root) }
    }
    /// Borrows the exact LocalServices reference captured by the consumer. Only the original
    /// UsageStats owner may validate its table and interpret its context through a Rust view.
    /// This performs no registry lookup and does not add an operation to the internal C table.
    pub fn original_local_service(&self) -> &LocalService { &self.0 }

    /// Exact AppStandby result, including the original disabled-mode empty array and owner
    /// failure. UID ordering is set by AppStandby's SparseBooleanArray iteration.
    pub fn get_idle_uids_for_user(&self, user: i32)
        -> Result<Vec<i32>, native_handler_runtime::CallbackFailure> {
        unsafe extern "C" fn receive(output: *mut c_void, values: *const i32, length: usize) {
            let values = if length == 0 { Vec::new() }
                else { std::slice::from_raw_parts(values, length).to_vec() };
            *output.cast::<Option<Vec<i32>>>() = Some(values);
        }
        let mut values = None;
        let error = unsafe { (self.0.table::<UsageStatsInternalTable>().get_idle_uids_for_user)(
            self.0.context(), user, receive,
            (&mut values as *mut Option<Vec<i32>>).cast()) };
        if !error.is_null() {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) })
        } else {
            Ok(values.expect("UsageStatsInternal idle UID result callback"))
        }
    }
    /// Original LocalService delegates synchronously to the same AppStandby history owner.
    pub fn set_last_job_run_time(&self, package: &str, user: i32, elapsed: i64)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { (self.0.table::<UsageStatsInternalTable>().set_last_job_run_time)(
            self.0.context(), package.as_ptr(), package.len(), user, elapsed) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    pub fn get() -> Option<Self> { LocalService::get(SERVICE_NAME).map(|s| Self(Arc::new(s))) }
    /// Original LocalService.reportConfigurationChange: copy the current ATMS snapshot
    /// into the sole UsageStats owner before its Handler or locked-user queue receives it.
    pub fn report_configuration_change(&self, configuration: &Configuration, user_id: i32)
        -> Result<(), String> {
        unsafe extern "C" fn failure(context: *mut c_void, data: *const u8, length: usize) {
            let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(data, length) };
            *context.cast::<Option<String>>() = Some(String::from_utf8_lossy(bytes).into_owned());
        }
        let wire = ConfigurationWire::borrow(configuration);
        let mut error = None;
        let table = unsafe { self.0.table::<UsageStatsInternalTable>() };
        let ok = unsafe { (table.report_configuration_change)(self.0.context(), &wire, user_id,
            (&mut error as *mut Option<String>).cast(), failure) };
        if ok { Ok(()) } else {
            Err(error.unwrap_or_else(||
                "UsageStats reportConfigurationChange failed without a cause".to_owned()))
        }
    }
    /// Adds the same listener identity to UsageStatsService's ArraySet before AppHib onStart.
    pub fn register_listener(&self, listener: &UsageEventListener) {
        let table = unsafe { self.0.table::<UsageStatsInternalTable>() };
        unsafe { (table.register_listener)(self.0.context(), listener); }
    }
    /// Removes one listener identity; no callback runs as a consequence of unregistering.
    pub fn unregister_listener(&self, identity: usize) {
        let table = unsafe { self.0.table::<UsageStatsInternalTable>() };
        unsafe { (table.unregister_listener)(self.0.context(), identity); }
    }
    /// Registers the same PrefetchController listener identity synchronously during its ctor.
    /// Registration never invokes the listener or queries an estimated launch time.
    pub fn register_launch_time_changed_listener(
        &self, listener: &EstimatedLaunchTimeChangedListener) {
        let table = unsafe { self.0.table::<UsageStatsInternalTable>() };
        unsafe { (table.register_launch_time_changed_listener)(self.0.context(), listener); }
    }
    /// Unregisters one listener without cancelling callbacks already in a CopyOnWrite snapshot.
    pub fn unregister_launch_time_changed_listener(&self, identity: usize) {
        let table = unsafe { self.0.table::<UsageStatsInternalTable>() };
        unsafe { (table.unregister_launch_time_changed_listener)(self.0.context(), identity); }
    }
    /// Local UsageStatsManagerInternal query used later by Prefetch H.MSG0. An unreached owner
    /// dependency is an error, never a fabricated `Long.MAX_VALUE` or an empty CE history.
    pub fn get_estimated_package_launch_time(&self, package: &str, user: i32)
        -> Result<i64, native_handler_runtime::CallbackFailure> {
        let table = unsafe { self.0.table::<UsageStatsInternalTable>() };
        unsafe { (table.get_estimated_package_launch_time)(self.0.context(), package, user) }
    }
    pub fn report_event(&self, package: &str, user: i32, kind: i32) -> Result<(), String> {
        unsafe extern "C" fn failure(context: *mut c_void, data: *const u8, length: usize) {
            let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(data, length) };
            *context.cast::<Option<String>>() = Some(String::from_utf8_lossy(bytes).into_owned());
        }
        let mut error = None;
        let table = unsafe { self.0.table::<UsageStatsInternalTable>() };
        let ok = unsafe { (table.report_event)(self.0.context(), package.as_ptr(), package.len(),
            user, kind, (&mut error as *mut Option<String>).cast(), failure) };
        if ok { Ok(()) } else {
            Err(error.unwrap_or_else(|| "UsageStats reportEvent failed without a cause".to_owned()))
        }
    }

    /// Original `UsageStatsManagerInternal.queryUsageStatsForUser` on the live UsageStats owner.
    /// A locked/stopped user's null result differs from a present empty list. The caller must
    /// not replace an unlocked owner error with either one.
    pub fn query_usage_stats_for_user(&self, user_id: i32, interval: i32,
        begin_ms: i64, end_ms: i64, obfuscate_instant_apps: bool)
        -> binder::Result<Option<Vec<UsageStatsValue>>> {
        struct Output {
            rows: Vec<UsageStatsValue>,
            reply: Option<binder::Result<bool>>,
        }
        unsafe extern "C" fn item(context: *mut c_void, value: *const c_void) {
            let output = &mut *context.cast::<Output>();
            output.rows.push(UsageStatsValue::adopt(value)
                .expect("UsageStats owner emitted a non-null strong value"));
        }
        unsafe extern "C" fn finish(context: *mut c_void, has_list: bool, status: StatusRef) {
            (*context.cast::<Output>()).reply = Some(status.copy_result().map(|()| has_list));
        }
        let mut output = Output { rows: Vec::new(), reply: None };
        let table = unsafe { self.0.table::<UsageStatsInternalTable>() };
        unsafe { (table.query_usage_stats_for_user)(self.0.context(), user_id, interval,
            begin_ms, end_ms, obfuscate_instant_apps, item, finish,
            (&mut output as *mut Output).cast()) };
        let has_list = output.reply.expect("paired UsageStats query reply")?;
        Ok(has_list.then_some(output.rows))
    }

    /// Original UsageStatsManagerInternal delegate to AppStandbyController. The caller supplies
    /// the elapsed time and source package selected by AMS/Alarm; this client keeps no bucket.
    pub fn get_app_standby_bucket(&self, package: &str, user: i32, elapsed: i64)
        -> Result<i32, String> {
        unsafe extern "C" fn failure(context: *mut c_void, data: *const u8, length: usize) {
            let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(data, length) };
            *context.cast::<Option<String>>() = Some(String::from_utf8_lossy(bytes).into_owned());
        }
        let mut error = None;
        let table = unsafe { self.0.table::<UsageStatsInternalTable>() };
        let bucket = unsafe { (table.get_app_standby_bucket)(self.0.context(), package.as_ptr(),
            package.len(), user, elapsed, (&mut error as *mut Option<String>).cast(), failure) };
        match error { Some(error) => Err(error), None => Ok(bucket) }
    }
}
