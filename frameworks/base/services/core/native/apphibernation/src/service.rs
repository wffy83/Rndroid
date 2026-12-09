// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppHibernationService constructor's original Injector/field assignment prefix. Publication
//! follows receiver registration; this module is not exposed to SystemServer until the same
//! LocalService, UsageStats and Binder entry paths are connected.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

use crate::native_app_hibernation_service::disk_store::HibernationStateDiskStore;
use crate::native_app_hibernation_service::live_state::{register_package_receiver, AppHibernationLiveState,
    PackageReceiverTarget};
use crate::native_app_hibernation_service::phase500::{self, Phase500Error};
use crate::native_app_hibernation_service::state::{GlobalLevelState, UserLevelState};
use crate::native_app_hibernation_service::usage_listener::{MissingUsageStatsInternal, UsageListenerTarget};
use binder::SpIBinder;
use native_framework::native_activity_thread_runtime::{ContextReceiverError, NativeBroadcastReceiverObject,
    NativeRegisteredReceiver, NativeSystemActivityThread};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextStorageStatsManager,
    NativeContextUserManager};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::HandlerExecutor;
use native_package_manager_internal_client::PackageManagerInternal;
use crate::native_package_service::PackageSnapshotAuthority;
use super::executor::{ExecuteError, ScheduledPool};
use native_future_task_abi::{Completion, Value};
#[cfg(not(native_services_image))]
use native_thread_pool_executor_client::{InvalidCoreSize, Runnable};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_intent::Intent;
#[cfg(not(native_services_image))]
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

/// Dynamic UMS.hasProfile(USER_SYSTEM) fact consumed only by Package's CE restore query.
/// The host captures its existing User authority; this service never caches the boolean.
pub type SystemUserProfileSource = Arc<dyn Fn() -> Result<bool, String> + Send + Sync>;

/// The original mIActivityManager.broadcastIntentWithFeature edge. The AMS owner consumes
/// these owner-constructed Intents through its one BroadcastQueueAuthority, preserving null
/// caller/feature/result, RESULT_OK, APP_OP_NONE, required permission and failure category.
pub trait AppHibernationActivityManager: Send + Sync {
    /// One of the two unhibernate boot-completed broadcasts under cleared Binder identity.
    fn broadcast_intent_with_feature(&self, intent: Intent,
        required_permissions: &[String], user_id: i32) -> binder::Result<()>;
}

/// All fields kept alive by the original service and its anonymous receiver after publication.
/// The Context-cached User/StorageStats results remain nullable: ServiceRegistry may return
/// null, and Java's constructor does not add a non-null requirement.
pub(in crate::native_app_hibernation_service) struct AppHibernationAuthority {
    pub(in crate::native_app_hibernation_service) live_state: Arc<AppHibernationLiveState>,
    context: NativeApplicationContext,
    _package_service: Option<SpIBinder>,
    _package_manager_internal: Option<PackageManagerInternal>,
    _activity_manager_service: Option<SpIBinder>,
    user_manager: Option<Arc<NativeContextUserManager>>,
    _storage_stats_manager: Option<NativeContextStorageStatsManager>,
    global_disk_store: Arc<HibernationStateDiskStore<GlobalLevelState>>,
    user_disk_stores: Mutex<Vec<(i32, Arc<HibernationStateDiskStore<UserLevelState>>)>>,
    scheduled_executor: ScheduledPool,
    _oat_artifact_deletion_enabled: bool,
    package_authority: PackageSnapshotAuthority,
    system_user_has_profile: SystemUserProfileSource,
    activity_broadcasts: Arc<dyn AppHibernationActivityManager>,
}

impl Drop for AppHibernationAuthority {
    fn drop(&mut self) {
        // A pending ScheduledFuture owns its DiskStore, while the store keeps that Future as
        // Java mFuture. Breaking only this Rust backedge on final owner release avoids a
        // deterministic leak; queued work and the still-live executor are not cancelled.
        self.global_disk_store.release_owner_reference();
        for (_, store) in self.user_disk_stores.get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner).drain(..) {
            store.release_owner_reference();
        }
    }
}

/// Original service object retains the Context-specific dispatcher returned by registration.
/// The dispatcher/LocalService keep `AppHibernationAuthority` alive independently if a later
/// constructor effect fails; the authority itself does not retain this wrapper (no Arc cycle).
pub struct AppHibernationService {
    authority: Arc<AppHibernationAuthority>,
    _registered_package_receiver: NativeRegisteredReceiver,
    _usage_listener: Arc<UsageListenerTarget>,
}

#[derive(Debug)]
pub(in crate::native_app_hibernation_service) enum ConstructorError {
    #[cfg(not(native_services_image))]
    Executor(InvalidCoreSize),
    PackageService(native_framework::native_framework_service_manager::BinderFailure),
    ActivityService(binder::Status),
    UserManager(binder::Status),
    StorageStats(String),
    GlobalDirectory(native_framework::native_environment_root::DirectoryError),
    Resource(native_framework::native_system_resources_client::ResourceReadError),
    Receiver(ContextReceiverError),
    LocalService(native_framework::native_local_services::DuplicateService),
    UsageStatsMissing(MissingUsageStatsInternal),
}

#[derive(Debug)]
struct BinderRestoreError(binder::Status);
impl std::fmt::Display for BinderRestoreError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "AppHibernation restore failed: {:?}", self.0)
    }
}
impl std::error::Error for BinderRestoreError {}

fn package_failure(operation: &str, error: String) -> binder::Status {
    binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
        Some(&format!("{operation}: {error}")))
}

struct GlobalRestore(Arc<AppHibernationAuthority>);
struct UserRestore {
    owner: Arc<AppHibernationAuthority>,
    user_id: i32,
    disk_store: Arc<HibernationStateDiskStore<UserLevelState>>,
}

struct UnhibernateWork {
    broadcasts: Arc<dyn AppHibernationActivityManager>,
    activity_service_present: bool,
    package: String,
    user_id: i32,
}
struct UserStateStatsWork {
    state: UserLevelState,
    user_id: i32,
}

const LOCKED_BOOT_COMPLETED: &str = "android.intent.action.LOCKED_BOOT_COMPLETED";
const BOOT_COMPLETED: &str = "android.intent.action.BOOT_COMPLETED";
const RECEIVE_BOOT_COMPLETED: &str = "android.permission.RECEIVE_BOOT_COMPLETED";
const TRACE_TAG_SYSTEM_SERVER: u64 = 1 << 19;

struct UnhibernateTrace;
impl Drop for UnhibernateTrace {
    fn drop(&mut self) { native_framework::native_trace_client::trace_end(TRACE_TAG_SYSTEM_SERVER); }
}

#[cfg(not(native_services_image))]
unsafe extern "C" fn run_unhibernate(context: *mut c_void, _thread: *const c_void)
    -> Completion {
    unhibernate_body(&*context.cast::<UnhibernateWork>())
}
fn unhibernate_body(work: &UnhibernateWork) -> Completion {
    native_framework::native_trace_client::trace_begin(TRACE_TAG_SYSTEM_SERVER, Some("unhibernatePackage"));
    let _trace = UnhibernateTrace;
    let _identity = BinderCallingIdentity::clear();
    if !work.activity_service_present {
        return crate::native_app_hibernation_service::disk_exception::restore(Box::new(BinderRestoreError(
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("AppHibernationService.mIActivityManager is null")))));
    }
    let permissions = [RECEIVE_BOOT_COMPLETED.to_owned()];
    let result = [LOCKED_BOOT_COMPLETED, BOOT_COMPLETED].into_iter().try_for_each(|action| {
        work.broadcasts.broadcast_intent_with_feature(Intent {
            action: Some(action.to_owned()), package_name: Some(work.package.clone()),
            ..Intent::default()
        }, &permissions, work.user_id)
    });
    match result {
        Ok(()) => Completion::normal(Value::null()),
        Err(error) => crate::native_app_hibernation_service::disk_exception::restore(Box::new(BinderRestoreError(error))),
    }
}
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_unhibernate(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<UnhibernateWork>()));
}

extern "C" {
    fn native_app_hibernation_write_user_state_change(package: *const u8, length: usize,
        user_id: i32, hibernated: bool);
}
#[cfg(not(native_services_image))]
unsafe extern "C" fn run_user_state_stats(context: *mut c_void, _thread: *const c_void)
    -> Completion {
    user_state_stats_body(&*context.cast::<UserStateStatsWork>())
}
fn user_state_stats_body(work: &UserStateStatsWork) -> Completion {
    let package = work.state.package_name.as_deref().unwrap_or("");
    unsafe { native_app_hibernation_write_user_state_change(package.as_ptr(), package.len(),
        work.user_id, work.state.hibernated); }
    Completion::normal(Value::null())
}
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_user_state_stats(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<UserStateStatsWork>()));
}

#[cfg(not(native_services_image))]
unsafe extern "C" fn run_global_restore(context: *mut c_void, _thread: *const c_void)
    -> Completion {
    global_restore_body(&*context.cast::<GlobalRestore>())
}
fn global_restore_body(work: &GlobalRestore) -> Completion {
    let owner = &work.0;
    let result = owner.global_disk_store.read().and_then(|disk| {
        owner.live_state.restore_global(disk, || {
            owner.package_service_ready()?;
            owner.package_authority.app_hibernation_installed_packages(0, true, false)
                .map_err(|error| package_failure("getInstalledPackages(MATCH_ANY_USER)", error))
        })
            .map_err(|error| Box::new(BinderRestoreError(error)) as
                Box<dyn std::error::Error + Send + Sync>)
    });
    match result {
        Ok(()) => Completion::normal(Value::null()),
        Err(error) => crate::native_app_hibernation_service::disk_exception::restore(error),
    }
}

#[cfg(not(native_services_image))]
unsafe extern "C" fn run_user_restore(context: *mut c_void, _thread: *const c_void)
    -> Completion {
    user_restore_body(&*context.cast::<UserRestore>())
}
fn user_restore_body(work: &UserRestore) -> Completion {
    let owner = &work.owner;
    let user_id = work.user_id;
    let result = work.disk_store.read().and_then(|disk| {
        owner.live_state.restore_user(user_id, disk,
            || owner.user_manager.as_ref().ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("AppHibernationService.mUserManager is null")))?
                .is_user_unlocking_or_unlocked(user_id),
            || {
                owner.package_service_ready()?;
                let has_profile = (owner.system_user_has_profile)()
                    .map_err(|error| package_failure("UserManager.hasProfile(0)", error))?;
                let user = u32::try_from(user_id).map_err(|_| binder::Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_ARGUMENT,
                    Some("negative AppHibernation restoring user")))?;
                owner.package_authority.app_hibernation_installed_packages(
                    user, false, has_profile)
                    .map_err(|error| package_failure("getInstalledPackages(user)", error))
            },
            native_system_time::current_time_millis,
            |package| owner.set_hibernating_globally(package, false))
            .map_err(|error| Box::new(BinderRestoreError(error)) as
                Box<dyn std::error::Error + Send + Sync>)
    });
    match result {
        Ok(()) => Completion::normal(Value::null()),
        Err(error) => crate::native_app_hibernation_service::disk_exception::restore(error),
    }
}

#[cfg(not(native_services_image))]
unsafe extern "C" fn release_global_restore(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<GlobalRestore>()));
}
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_user_restore(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<UserRestore>()));
}

impl AppHibernationService {
    /// The host calls this at SystemServer's original AppHibernation start slot and retains the
    /// returned single instance in SystemServiceManager. Constructor effects are not replayed.
    pub fn new(context: NativeApplicationContext, thread: &NativeSystemActivityThread,
        package_authority: PackageSnapshotAuthority,
        system_user_has_profile: SystemUserProfileSource,
        activity_broadcasts: Arc<dyn AppHibernationActivityManager>)
        -> Result<Arc<Self>, String> {
        Self::construct_through_receiver(context, thread, package_authority,
            system_user_has_profile, activity_broadcasts)
            .map(Arc::new).map_err(|error| format!("{error:?}"))
    }

    /// SystemService.onStart publishes the original Binder name only after constructor-time
    /// receiver, LocalService, and UsageStats listener effects have completed.
    pub fn start(&self) -> Result<(), String> {
        self.on_start().map_err(|error| format!("{error:?}"))
    }

    /// The phase-500 entry retains the same DeviceConfig client and ActivityThread main
    /// executor supplied by SystemServer. It must not run during constructor publication.
    pub fn system_services_ready(&self, config: SystemServerDeviceConfig,
        main_executor: HandlerExecutor) -> Result<(), String> {
        self.on_system_services_ready(config, main_executor)
            .map_err(|error| format!("{error:?}"))
    }

    /// Phase-1000 dispatch, preserving enqueue rejection as a synchronous SSM failure.
    pub fn boot_completed(&self) -> Result<(), String> {
        self.on_boot_completed().map_err(|error| error.to_string())
    }

    /// `InjectorImpl(context)` first creates the one ScheduledExecutorService. Java field
    /// initializers then allocate mLock and mBroadcastReceiver before the constructor body
    /// reads Package/AMS/Context managers in the order below. A missing service is retained as
    /// null where the original getter permits it; queries are not moved into this constructor.
    pub(in crate::native_app_hibernation_service) fn construct_through_receiver(
        context: NativeApplicationContext,
        thread: &NativeSystemActivityThread,
        package_authority: PackageSnapshotAuthority,
        system_user_has_profile: SystemUserProfileSource,
        activity_broadcasts: Arc<dyn AppHibernationActivityManager>,
    ) -> Result<Self, ConstructorError> {
        #[cfg(native_services_image)]
        let executor = ScheduledPool::new_default(1).expect("original Hibernation executor core size");
        #[cfg(not(native_services_image))]
        let executor = unsafe { ScheduledPool::new(1) }.map_err(ConstructorError::Executor)?;
        let live_state = AppHibernationLiveState::new();
        let (receiver, target): (NativeBroadcastReceiverObject, Arc<PackageReceiverTarget>) =
            PackageReceiverTarget::allocate();
        let usage_listener = UsageListenerTarget::allocate();

        let package_service = native_framework::native_framework_service_manager::get_service("package")
            .map_err(ConstructorError::PackageService)?;
        let package_manager_internal = PackageManagerInternal::get();
        let activity_manager_service = native_framework::native_activity_manager_framework_client::get_service()
            .map_err(ConstructorError::ActivityService)?;
        let user_manager = context.user_manager().map_err(ConstructorError::UserManager)?
            .map(Arc::new);
        let storage_stats_manager = context.storage_stats_manager()
            .map_err(ConstructorError::StorageStats)?;
        let directory = native_framework::native_environment_root::data_system_platform_path()
            .map_err(ConstructorError::GlobalDirectory)?.join("hibernation");
        let global_disk_store = HibernationStateDiskStore::new(directory, executor.clone());
        let oat_artifact_deletion_enabled = crate::native_app_hibernation_service::oat_artifact_deletion_enabled(&context)
            .map_err(ConstructorError::Resource)?;

        let authority = Arc::new(AppHibernationAuthority {
            live_state,
            context: context.clone(),
            _package_service: package_service,
            _package_manager_internal: package_manager_internal,
            _activity_manager_service: activity_manager_service,
            user_manager,
            _storage_stats_manager: storage_stats_manager,
            global_disk_store,
            user_disk_stores: Mutex::new(Vec::new()),
            scheduled_executor: executor,
            _oat_artifact_deletion_enabled: oat_artifact_deletion_enabled,
            package_authority,
            system_user_has_profile,
            activity_broadcasts,
        });
        target.bind(&authority);
        usage_listener.bind(&authority);
        let registered_package_receiver = register_package_receiver(&context, thread, &receiver)
            .map_err(ConstructorError::Receiver)?;
        crate::native_app_hibernation_service::local_service::publish(&authority).map_err(ConstructorError::LocalService)?;
        usage_listener.register().map_err(ConstructorError::UsageStatsMissing)?;
        Ok(Self { authority,
            _registered_package_receiver: registered_package_receiver,
            _usage_listener: usage_listener })
    }

    /// The original `SystemService.onStart` is a separate step after constructor publication.
    /// Its Binder shell rejects unreached external transactions explicitly; this prefix is not
    /// exposed to SystemServer until the LocalService and Usage listener are attached.
    pub(in crate::native_app_hibernation_service) fn on_start(&self)
        -> Result<(), native_framework::native_framework_service_manager::BinderFailure> {
        crate::native_app_hibernation_service::binder_service::publish(&self.authority)
    }

    /// SystemService.onBootPhase(PHASE_BOOT_COMPLETED). Enqueue the real persisted-global read
    /// before returning; a failed read stays an exceptional FutureTask, not an empty snapshot.
    pub fn on_boot_completed(&self) -> Result<(), ExecuteError> {
        let work = GlobalRestore(Arc::clone(&self.authority));
        #[cfg(native_services_image)]
        { self.authority.scheduled_executor.schedule_runnable(move || global_restore_body(&work), 0).map(drop) }
        #[cfg(not(native_services_image))]
        {
            let runnable = Runnable { context: Box::into_raw(Box::new(work)).cast(),
                invoke: run_global_restore, release: release_global_restore };
            unsafe { self.authority.scheduled_executor.execute(runnable) }
        }
    }

    /// SystemService.onUserUnlocking, before queueing the read. The CE disk store is installed
    /// outside mLock exactly as Java's SparseArray.put, and remains installed on enqueue error.
    pub fn on_user_unlocking(&self, user_id: i32) -> Result<(), String> {
        let root = native_framework::native_environment_root::data_platform_path()
            .map_err(|error| error.to_string())?;
        let directory = root.join("system_ce").join(user_id.to_string()).join("hibernation");
        let store = HibernationStateDiskStore::new(directory,
            self.authority.scheduled_executor.clone());
        {
            let mut stores = self.authority.user_disk_stores.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match stores.binary_search_by_key(&user_id, |(user, _)| *user) {
                Ok(index) => {
                    stores[index].1.release_owner_reference();
                    stores[index].1 = Arc::clone(&store);
                }
                Err(index) => stores.insert(index, (user_id, Arc::clone(&store))),
            }
        }
        let work = UserRestore { owner: Arc::clone(&self.authority), user_id, disk_store: store };
        #[cfg(native_services_image)]
        let accepted = self.authority.scheduled_executor.schedule_runnable(move || user_restore_body(&work), 0)
            .map(drop);
        #[cfg(not(native_services_image))]
        let accepted = {
            let runnable = Runnable { context: Box::into_raw(Box::new(work)).cast(),
                invoke: run_user_restore, release: release_user_restore };
            unsafe { self.authority.scheduled_executor.execute(runnable) }
        };
        accepted.map_err(|error| error.to_string())
    }

    /// Original onUserStopping removes the disk-store reference then the CE state under mLock;
    /// it deliberately does not flush a pending delayed write (the AOSP TODO remains).
    pub fn on_user_stopping(&self, user_id: i32) {
        self.authority.live_state.stop_user(user_id, || {
            let mut stores = self.authority.user_disk_stores.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Ok(index) = stores.binary_search_by_key(&user_id, |(user, _)| *user) {
                stores.remove(index).1.release_owner_reference();
            }
        });
    }

    /// The SystemServiceManager calls this only at PHASE_SYSTEM_SERVICES_READY. It does not
    /// replace the ctor-time UserManager with a new lookup; the cached nullable view is reused.
    pub(in crate::native_app_hibernation_service) fn on_system_services_ready(&self, config: SystemServerDeviceConfig,
        main_executor: HandlerExecutor) -> Result<(), Phase500Error> {
        let owner = &self.authority;
        let state: Arc<dyn crate::native_app_hibernation_service::stats_pull::PullStateSource> = owner.clone();
        phase500::register(&owner.context,
            owner.user_manager.clone(), config,
            main_executor, owner.scheduled_executor.clone(), state)?;
        Ok(())
    }
}

impl crate::native_app_hibernation_service::stats_pull::PullStateSource for AppHibernationAuthority {
    fn hibernating_packages_for_user(&self, user_id: i32) -> binder::Result<Vec<String>> {
        self.hibernating_packages_for_user(user_id)
    }

    fn global_hibernated_totals(&self) -> binder::Result<(i32, i64)> {
        Ok(self.live_state.global_hibernated_totals())
    }
}

const MANAGE_APP_HIBERNATION: &str = "android.permission.MANAGE_APP_HIBERNATION";

fn executor_admission_failure(effect: &str, error: ExecuteError) -> binder::Status {
    binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
        Some(&format!("AppHibernation {effect} executor admission failed: {error}")))
}

impl AppHibernationAuthority {
    fn package_service_ready(&self) -> binder::Result<()> {
        if self._package_service.is_none() {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("AppHibernationService.mIPackageManager is null")));
        }
        Ok(())
    }

    #[cfg(native_services_image)]
    fn enqueue(&self, runnable: impl Fn() -> Completion + Send + Sync + 'static,
        effect: &str) -> binder::Result<()> {
        self.scheduled_executor.schedule_runnable(runnable, 0)
            .map(drop).map_err(|error| executor_admission_failure(effect, error))
    }

    #[cfg(not(native_services_image))]
    fn enqueue(&self, runnable: Runnable, effect: &str) -> binder::Result<()> {
        unsafe { self.scheduled_executor.execute(runnable) }
            .map_err(|error| executor_admission_failure(effect, error))
    }

    fn can_query_package(&self, uid: i32, package: &str) -> binder::Result<bool> {
        if self._package_manager_internal.is_none() {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("AppHibernationService.mPackageManagerInternal is null")));
        }
        self.package_authority.app_hibernation_can_query_package(uid, package).map_err(|error|
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(&format!("PackageManagerInternal.canQueryPackage: {error}"))))
    }

    fn incoming_user(&self, user_id: i32, method: &str) -> binder::Result<i32> {
        if self._activity_manager_service.is_none() {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("AppHibernationService.mIActivityManager is null")));
        }
        let caller = BinderTransactionContext::capture();
        let am = ActivityManagerInternal::get().ok_or_else(||
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some("AppHibernationService ActivityManagerInternal is unavailable")))?;
        am.handle_incoming_user_for_app_hibernation(caller.calling_pid(),
            caller.calling_uid() as i32, user_id, method)
    }

    pub(in crate::native_app_hibernation_service) fn is_hibernating_for_user(&self, package: &str, user_id: i32)
        -> binder::Result<bool> {
        if !phase500::is_service_enabled() { return Ok(false); }
        const METHOD: &str = "isHibernatingForUser";
        self.context.enforce_calling_or_self_permission(MANAGE_APP_HIBERNATION,
            Some("Caller did not have permission while calling isHibernatingForUser"))?;
        let user_id = self.incoming_user(user_id, METHOD)?;
        let caller = BinderTransactionContext::capture();
        self.live_state.is_hibernating_for_user(package, user_id, || {
            self.user_manager.as_ref().ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("AppHibernationService.mUserManager is null")))?
                .is_user_unlocking_or_unlocked(user_id)
        }, || self.can_query_package(caller.calling_uid() as i32, package))
    }

    pub(in crate::native_app_hibernation_service) fn hibernating_packages_for_user(&self, user_id: i32)
        -> binder::Result<Vec<String>> {
        if !phase500::is_service_enabled() { return Ok(Vec::new()); }
        self.context.enforce_calling_or_self_permission(MANAGE_APP_HIBERNATION,
            Some("Caller does not have MANAGE_APP_HIBERNATION permission."))?;
        let user_id = self.incoming_user(user_id, "getHibernatingPackagesForUser")?;
        let caller = BinderTransactionContext::capture();
        self.live_state.hibernating_packages_for_user(user_id,
            || self.user_manager.as_ref().ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("AppHibernationService.mUserManager is null")))?
                .is_user_unlocking_or_unlocked(user_id),
            |package| self.can_query_package(caller.calling_uid() as i32, package))
    }

    pub(in crate::native_app_hibernation_service) fn is_hibernating_globally(&self, package: &str)
        -> binder::Result<bool> {
        if !phase500::is_service_enabled() { return Ok(false); }
        self.context.enforce_calling_or_self_permission(MANAGE_APP_HIBERNATION,
            Some("Caller does not have MANAGE_APP_HIBERNATION permission."))?;
        let caller = BinderTransactionContext::capture();
        self.live_state.is_hibernating_globally(package,
            || self.can_query_package(caller.calling_uid() as i32, package))
    }

    /// Reached false branch of AppHibernationManagerInternal.setHibernatingForUser. The
    /// scheduled Runnable uses the original IActivityManager/BroadcastQueue authority and
    /// clear/restore identity, never Context.sendBroadcast's different caller projection.
    pub(in crate::native_app_hibernation_service) fn set_hibernating_for_user(&self, package: &str, user_id: i32,
        hibernating: bool) -> binder::Result<()> {
        if !phase500::is_service_enabled() { return Ok(()); }
        if hibernating {
            return Err(binder::Status::new_exception_str(
                binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some("AppHibernation user hibernate(true) StorageStats path is not attached")));
        }
        self.context.enforce_calling_or_self_permission(MANAGE_APP_HIBERNATION,
            Some("Caller does not have MANAGE_APP_HIBERNATION permission."))?;
        let user_id = self.incoming_user(user_id, "setHibernatingForUser")?;
        let caller = BinderTransactionContext::capture();
        self.live_state.set_hibernating_for_user_false(package, user_id,
            || self.user_manager.as_ref().ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER,
                Some("AppHibernationService.mUserManager is null")))?
                .is_user_unlocking_or_unlocked(user_id),
            || self.can_query_package(caller.calling_uid() as i32, package),
            || {
                let work = UnhibernateWork {
                    broadcasts: Arc::clone(&self.activity_broadcasts),
                    activity_service_present: self._activity_manager_service.is_some(),
                    package: package.to_owned(), user_id,
                };
                #[cfg(native_services_image)]
                let runnable = move || unhibernate_body(&work);
                #[cfg(not(native_services_image))]
                let runnable = Runnable { context: Box::into_raw(Box::new(work)).cast(),
                    invoke: run_unhibernate, release: release_unhibernate };
                self.enqueue(runnable, "unhibernate broadcasts")
            },
            native_system_time::current_time_millis,
            |state| {
                let work = UserStateStatsWork { state, user_id };
                #[cfg(native_services_image)]
                let runnable = move || user_state_stats_body(&work);
                #[cfg(not(native_services_image))]
                let runnable = Runnable { context: Box::into_raw(Box::new(work)).cast(),
                    invoke: run_user_state_stats, release: release_user_state_stats };
                self.enqueue(runnable, "user state StatsLog")
            },
            |states| {
                let store = self.user_disk_stores.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .iter().find(|(user, _)| *user == user_id)
                    .map(|(_, store)| Arc::clone(store))
                    .ok_or_else(|| binder::Status::new_exception_str(
                        binder::ExceptionCode::NULL_POINTER,
                        Some("AppHibernation user disk store is null")))?;
                store.schedule_write(states).map_err(|error|
                    binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                        Some(&format!("AppHibernation delayed user write rejected: {error}"))))
            })
    }

    /// The Package Handler and onUserUnlocking reconciliation both call this same owner
    /// method. Only the reached false branch is published; hibernate(true) still requires the
    /// original OAT deletion path and cannot be silently treated as a no-op.
    pub(in crate::native_app_hibernation_service) fn set_hibernating_globally(&self, package: &str,
        hibernating: bool) -> binder::Result<()> {
        if !phase500::is_service_enabled() { return Ok(()); }
        if hibernating {
            return Err(binder::Status::new_exception_str(
                binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some("AppHibernation global hibernate(true) OAT path is not attached")));
        }
        self.context.enforce_calling_or_self_permission(MANAGE_APP_HIBERNATION,
            Some("Caller does not have MANAGE_APP_HIBERNATION permission."))?;
        let caller = BinderTransactionContext::capture();
        self.live_state.set_hibernating_globally_false(package,
            || self.can_query_package(caller.calling_uid() as i32, package),
            native_system_time::current_time_millis,
            |states| self.global_disk_store.schedule_write(states).map_err(|error|
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                    Some(&format!("AppHibernation delayed global write rejected: {error}")))))
    }
}
