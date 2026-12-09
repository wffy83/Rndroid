// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UriGrantsManagerService bootstrap, lifecycle and shared LocalService.
//! Reached restore/query/metrics use the one authority. Unreached Binder mutations remain explicit
//! unfinished operations, not permission success, empty lists or a second registry.
#![allow(missing_docs)]
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub(crate) mod internal_abi;
use internal_abi::{InternalTable, SERVICE};
use binder::{BinderFeatures, ExceptionCode, Interface, Status};
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_content_runtime::ContentUri;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler};
use crate::native_io_thread::IoThread;
use native_framework::native_local_services::LocalService;
use native_framework::native_stats_event_types::{Builder, StatsEvent};
use native_framework::native_stats_manager::{PullAtomMetadata, StatsPullAtomCallback};
use crate::native_system_service::{SystemService, PHASE_SYSTEM_SERVICES_READY};
use crate::native_uri_grants::*;
use native_uri_grants_aidl::aidl::android::app::nativeurigrants::{
    INativeUriGrantsManager::{BnNativeUriGrantsManager, INativeUriGrantsManager},
    NativeUriPermission::NativeUriPermission};
use std::{ffi::c_void, path::PathBuf, sync::{Arc, Mutex}, time::{SystemTime, UNIX_EPOCH}};

struct Identity;
impl UriGrantCallingIdentitySource for Identity {
    fn calling_identity(&self) -> Result<UriGrantCallingIdentity, String> {
        let caller = BinderTransactionContext::capture();
        Ok(UriGrantCallingIdentity { pid: caller.calling_pid(), uid: caller.calling_uid() })
    }
}
struct Clock;
impl UriGrantClock for Clock {
    fn wall_time_millis(&self) -> i64 {
        match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(value) => value.as_millis() as i64,
            Err(value) => -(value.duration().as_millis() as i64),
        }
    }
}
struct IoTask(Box<dyn FnOnce() + Send>);
struct IoDispatcher;
impl TypedEventDispatcher<IoTask> for IoDispatcher {
    fn dispatch(&self, event: IoTask) { (event.0)(); }
}
struct IoScheduler { _thread: Arc<IoThread>, handler: TypedHandler<IoTask> }
impl IoScheduler {
    fn new() -> Result<Self, String> {
        let thread = IoThread::process_shared().map_err(|error| error.to_string())?;
        let handler = thread.handler().create_handler(false, false).typed(Arc::new(IoDispatcher));
        Ok(Self { _thread: thread, handler })
    }
}
impl UriGrantPersistenceScheduler for IoScheduler {
    fn schedule(&self, delay: u64, task: Box<dyn FnOnce() + Send>)
        -> Result<Box<dyn UriGrantScheduledWrite>, String> {
        match self.handler.send_delayed(IoTask(task), delay, MessageOptions { what: 1,
            ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(Box::new(())),
            Err(error) => Err(error.to_string()),
        }
    }
}

pub struct UriGrantsManagerService {
    context: NativeApplicationContext,
    owner: NativeUriGrantsAuthority,
    // Original nullable LocalServices references assigned at phase 500. No fake owner is
    // substituted when a Native LocalService has not yet been published.
    am_internal: Mutex<Option<ActivityManagerInternal>>,
    pm_internal: Mutex<Option<LocalService>>,
    metrics: Mutex<Option<Arc<UriMetricsHelper>>>,
}
impl UriGrantsManagerService {
    pub(crate) fn attach_launch_sources(&self, packages: Arc<dyn UriGrantPackageSource>,
        permissions: Arc<dyn UriGrantPermissionSource>, users: Arc<dyn UriGrantUserSource>) -> Result<(), String> {
        self.owner.attach_launch_sources(packages, permissions, users)
    }

    pub fn new(context: NativeApplicationContext, system_dir: PathBuf) -> Result<Self, String> {
        let handler = Arc::new(IoScheduler::new()?);
        let owner = NativeUriGrantsAuthority::new_before_system_services_ready(
            Arc::new(Identity), Arc::new(Clock), handler,
            UriGrantsStore::for_bootstrap(system_dir.join("urigrants.xml")));
        Ok(Self { context, owner, am_internal: Mutex::new(None), pm_internal: Mutex::new(None),
            metrics: Mutex::new(None) })
    }

    /// AMS queries the one UGM authority; no grant state is copied into AMS.
    pub fn check_authority_grants(&self, uid: u32, authorities: &[String],
        user_id: i32, check_cross_user: bool) -> bool {
        self.owner.check_authority_grants(uid, authorities, user_id, check_cross_user)
    }
}
impl SystemService for UriGrantsManagerService {
    fn name(&self) -> &'static str { "com.android.server.uri.UriGrantsManagerService$Lifecycle" }
    fn on_start(&self) -> Result<(), String> {
        let binder = BnNativeUriGrantsManager::new_binder(
            UriBinder { owner: self.owner.clone() }, BinderFeatures::default());
        native_framework::native_framework_service_manager::add_service("uri_grants", binder.as_binder())
            .map_err(|error| error.to_string())?;
        *self.metrics.lock().unwrap() = Some(Arc::new(UriMetricsHelper(self.owner.clone())));
        let context = Box::into_raw(Box::new(self.owner.clone())).cast();
        unsafe { native_framework::native_local_services::add_service(SERVICE, context,
            (&INTERNAL_TABLE as *const InternalTable).cast(), release_internal) }
            .map_err(|error| error.to_string())
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        if phase != PHASE_SYSTEM_SERVICES_READY { return Ok(()); }
        *self.am_internal.lock().unwrap() = ActivityManagerInternal::get();
        *self.pm_internal.lock().unwrap() = LocalService::get("android.content.pm.PackageManagerInternal");
        let metadata = PullAtomMetadata { cooldown_ms: 86_400_000, ..PullAtomMetadata::default() };
        let metrics = self.metrics.lock().unwrap().clone()
            .ok_or_else(|| "UriMetricsHelper is null before onStart".to_owned())?;
        self.context.stats_manager().map_err(|error| error.to_string())?
            .set_pull_atom_callback_direct(10148, Some(&metadata),
                metrics)
            .map_err(|error| error.to_string())?;
        native_framework::native_log_wtf::warning(native_framework::native_log_wtf::SYSTEM, "UriGrantsManagerService",
            &format!("Native UGM phase500 puller registered; AM LocalService present={}; PM LocalService present={}; nonempty grants/Binder operations remain unfinished",
                self.am_internal.lock().unwrap().is_some(), self.pm_internal.lock().unwrap().is_some()));
        Ok(())
    }
}
struct UriMetricsHelper(NativeUriGrantsAuthority);
impl StatsPullAtomCallback for UriMetricsHelper {
    fn on_pull_atom(&self, _atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32> {
        // Original helper builds the fixed atom, ignoring the callback's atomTag parameter.
        for (uid, count) in self.0.persistent_permission_counts() {
            let mut event = Builder::new_builder();
        event.set_atom_id(10148);
            event.write_int(uid as i32).add_bool_annotation(1, true).write_int(count);
            events.push(event.build());
        }
        Ok(0)
    }
}

unsafe extern "C" fn release_internal(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<NativeUriGrantsAuthority>()));
}
unsafe extern "C" fn ready(context: *const c_void) -> *mut c_void {
    let owner = &*context.cast::<NativeUriGrantsAuthority>();
    match owner.restore_persisted_grants() {
        Ok(_) => std::ptr::null_mut(),
        Err(error) => CallbackFailure::new(error).into_owned_handle(),
    }
}
unsafe extern "C" fn check(context: *const c_void, data: *const u8, length: usize,
    user: i32, uid: u32, mode: u32, granted: *mut bool) -> *mut c_void {
    let owner = &*context.cast::<NativeUriGrantsAuthority>();
    let result = (|| {
        let uri = std::str::from_utf8(std::slice::from_raw_parts(data, length))
            .map_err(|error| UriGrantError::IllegalArgument(error.to_string()))?;
        let uri = ContentUri::parse(uri).map_err(UriGrantError::from)?;
        owner.check_content_service_uri_permission(
            &uri, user, uid, mode)
    })();
    match result {
        Ok(value) => { *granted = value; std::ptr::null_mut() },
        Err(error) => CallbackFailure::new(error).into_owned_handle(),
    }
}
unsafe extern "C" fn remove_for_package(context: *const c_void, package: *const u8,
    length: usize, user: i32, persistable: bool, target_only: bool) -> *mut c_void {
    let owner = &*context.cast::<NativeUriGrantsAuthority>();
    let result = (|| {
        let package = if package.is_null() { None } else {
            Some(std::str::from_utf8(std::slice::from_raw_parts(package, length))
                .map_err(|error| UriGrantError::IllegalArgument(error.to_string()))?)
        };
        owner.remove_for_package(package, user, persistable, target_only)
    })();
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => CallbackFailure::new(error).into_owned_handle(),
    }
}
static INTERNAL_TABLE: InternalTable = InternalTable {
    system_ready: ready,
    check_uri: check,
    remove_for_package,
    #[cfg(target_os = "android")]
    new_owner,
    #[cfg(target_os = "android")]
    revoke_from_owner,
};

#[cfg(target_os = "android")]
unsafe fn new_owner(_context: *const c_void, service: &Arc<LocalService>, name: &[u16])
    -> Result<binder::SpIBinder, CallbackFailure> {
    // Original UGM.enforceNotIsolatedCaller is the stateless UserHandle UID classification,
    // not a UserManagerInternal lookup or a phase-500 dependency.
    let uid = BinderTransactionContext::capture().calling_uid() as i32;
    if native_framework::native_process_uid::is_isolated_uid(uid) {
        return Err(native_framework::native_throwable_sdk::security_message(Some(
            &"Isolated process not allowed to call newUriPermissionOwner".to_utf16_vec())));
    }
    UriPermissionOwner::new_external_token(service.clone(), name.to_vec())
}

#[cfg(target_os = "android")]
unsafe fn revoke_from_owner(_context: *const c_void, token: Option<&binder::SpIBinder>,
    uri: Option<&ContentUri>, mode: u32, user: i32, target: Option<&str>, target_user: i32)
    -> Result<(), CallbackFailure> {
    let owner = token.and_then(native_framework::native_framework_binder::uri_permission_owner_from_token);
    let owner = match owner {
        Some(owner) => owner,
        None if token.is_none() => return Err(native_framework::native_throwable_sdk::illegal_argument_message(
            Some(&"Unknown owner: null".to_utf16_vec()))),
        // A foreign non-null Binder needs its original virtual Object.toString value. Do not
        // fabricate one from a descriptor/address or stringify the Rust SpIBinder wrapper.
        None => return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "NativeBoundary: foreign ExternalToken error requires original Binder.toString"))),
    };
    let _ = user; // Original null URI does not consult its source user.
    if uri.is_some() || target.is_some() || target_user != -1 {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "NativeBoundary: filtered ExternalToken permission receiver is not projected")));
    }
    owner.remove_all_uri_permissions(mode)
}

struct UriBinder { owner: NativeUriGrantsAuthority }
impl Interface for UriBinder {}
fn unfinished() -> Status { Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
    Some("UGM Binder grant/permission operation is unfinished; bootstrap publication is not API completion")) }
impl INativeUriGrantsManager for UriBinder {
    fn takePersistableUriPermission(&self, _uri: Option<&str>, _mode: i32, _package: Option<&str>,
        _user: i32) -> binder::Result<()> { Err(unfinished()) }
    fn releasePersistableUriPermission(&self, _uri: Option<&str>, _mode: i32, _package: Option<&str>,
        _user: i32) -> binder::Result<()> { Err(unfinished()) }
    fn grantUriPermissionFromOwner(&self, _owner: Option<&binder::SpIBinder>, _uid: i32,
        _package: Option<&str>, _uri: Option<&str>, _mode: i32, _source_user: i32, _target_user: i32)
        -> binder::Result<()> { Err(unfinished()) }
    fn getGrantedUriPermissions(&self, _package: Option<&str>, _user: i32)
        -> binder::Result<Vec<NativeUriPermission>> { Err(unfinished()) }
    fn clearGrantedUriPermissions(&self, _package: Option<&str>, _user: i32)
        -> binder::Result<()> { Err(unfinished()) }
    fn getUriPermissions(&self, package: Option<&str>, incoming: bool, persisted: bool)
        -> binder::Result<Vec<NativeUriPermission>> {
        let package = package.ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER, Some("packageName")))?;
        self.owner.permissions_for_package(package, incoming, persisted).map(|permissions|
            permissions.into_iter().map(|permission| NativeUriPermission {
                uri: permission.uri.uri.encoded().to_owned(),
                sourcePackage: permission.source_package,
                targetPackage: permission.target_package,
                modeFlags: permission.persisted_mode_flags as i32,
                persistedTime: permission.persisted_create_time_millis,
            }).collect()).map_err(|error| native_framework::native_binder_death::failure::callback_failure_to_status(
                crate::native_uri_grants_internal_client::grant_failure(error)))
    }
}
