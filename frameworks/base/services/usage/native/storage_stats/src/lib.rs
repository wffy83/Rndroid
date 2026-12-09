// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `StorageStatsService` constructor, original Binder identity, and IoThread H.
//! The service does not absorb StorageManager, installd, CacheQuotaStrategy or DeviceConfig.

#[cfg(target_os = "android")]
use native_framework::native_content_settings_client;
#[cfg(target_os = "android")]
use native_framework::native_intent;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;
#[cfg(target_os = "android")]
use native_framework::native_storage_listener_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path = "binder.rs"]
mod binder_service;

use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeRegisteredReceiver,
    NativeSystemActivityThread, ReceiverCallbackError, ReceiverRegistrationSpec};
use crate::native_cache_quota_strategy::{CacheQuotaStrategy, QuotaMap};
use native_content_settings_client::NativeStorageStatsSettingsClient;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAppOpsManager,
    NativeContextPackageManager, NativeContextStorageManager, NativeContextUserManager};
use native_device_config_read::{DeviceConfigInterface};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::AndroidUserStorageEnvironment;
use native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions, TypedEventDispatcher,
    TypedHandler};
use crate::native_installer::NativeInstaller;
use native_intent::IntentFilter;
#[cfg(native_services_image)]
use native_framework::native_statfs::StatFs;
#[cfg(not(native_services_image))]
use native_statfs::StatFs;
use native_storage_listener_client::{StorageEventListener, StorageVolumeEvent};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use native_storage_stats_local::{StorageStatsAugmenter, StorageStatsManagerLocal};
#[cfg(native_services_image)]
use crate::native_local_manager_registry;

use native_framework::native_package_stats::PackageStats;

/// Original unchecked failures from StatFs remain typed until Lifecycle or H
/// reaches its existing exception boundary. Older service diagnostics stay
/// explicitly unclassified; they are not reconstructed Java exceptions.
#[derive(Debug)]
pub enum StorageStatsFailure {
    /// Existing service/transport diagnostic outside this StatFs migration.
    Diagnostic(String),
    /// The same original StatFs/BlockGuard Throwable lease.
    Original(CallbackFailure),
}
impl From<String> for StorageStatsFailure {
    fn from(value: String) -> Self { Self::Diagnostic(value) }
}
impl From<CallbackFailure> for StorageStatsFailure {
    fn from(value: CallbackFailure) -> Self { Self::Original(value) }
}
impl StorageStatsFailure {
    /// Transfers the actual Throwable through H without wrapping or recapture.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Original(original) => original,
            Self::Diagnostic(message) => CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, message)),
        }
    }
}

const SERVICE_NAME: &str = "storagestats";
const MSG_CHECK_STORAGE_DELTA: i32 = 100;
const MSG_LOAD_CACHED_QUOTAS_FROM_FILE: i32 = 101;
const MSG_RECALCULATE_QUOTAS: i32 = 102;
const MSG_PACKAGE_REMOVED: i32 = 103;
const DELAY_CHECK_STORAGE_DELTA: u64 = 30_000;
const DELAY_RECALCULATE_QUOTAS: u64 = 36_000_000;
const ACTION_PACKAGE_REMOVED: &str = "android.intent.action.PACKAGE_REMOVED";
const ACTION_PACKAGE_FULLY_REMOVED: &str = "android.intent.action.PACKAGE_FULLY_REMOVED";
const DEVICE_CONFIG_NAMESPACE: &str = "storage_native_boot";
const THRESHOLD_KEY: &str = "storage_threshold_percent_high";
const THRESHOLD_DEFAULT: i32 = 20;
const DATA_VOLUME_TYPES: [i32; 3] = [0, 1, 2]; // PUBLIC, PRIVATE, EMULATED.
const VOLUME_MOUNTED: i32 = 2;

/// Existing Context/ActivityThread/DeviceConfig/Settings objects selected by SystemServer at
/// the original StorageStats Lifecycle onStart slot. None is constructed ahead of that slot.
pub struct StorageStatsDependencies {
    /// The process's original System Context, reused for all cached manager lookups.
    pub context: NativeApplicationContext,
    /// The same live system ActivityThread used for Context receiver dispatch.
    pub activity_thread: Arc<NativeSystemActivityThread>,
    /// The existing process-shared DeviceConfig Framework view.
    pub device_config: Arc<SystemServerDeviceConfig>,
    /// The existing process-shared Settings resolver client.
    pub settings: NativeStorageStatsSettingsClient,
    /// Explicit existing core-recovery diagnostic selection. Normal products
    /// retain the original quota startup; this is not a Settings value override.
    pub defer_cache_quota_calculations: bool,
}

struct HState {
    stats: StatFs,
    previous_bytes: i64,
    total_bytes: i64,
}

struct Work {
    owner: Arc<StorageStatsService>,
    what: i32,
}
struct Dispatch;
impl TypedEventDispatcher<Work> for Dispatch {
    fn dispatch(&self, work: Work) {
        if let Err(error) = self.try_dispatch(work) { panic!("{error}"); }
    }
    fn try_dispatch(&self, work: Work) -> Result<(), CallbackFailure> {
        work.owner.handle_message(work.what).map_err(StorageStatsFailure::into_callback_failure)
    }
}

struct VolumeListener(Arc<StorageStatsService>);
impl StorageEventListener for VolumeListener {
    fn on_volume_state_changed(&self, event: Option<StorageVolumeEvent>) -> Result<(), String> {
        let event = event.ok_or_else(||
            "StorageStatsService StorageEventListener dereferenced null VolumeInfo".to_owned())?;
        if DATA_VOLUME_TYPES.contains(&event.volume_type) && event.new_state == VOLUME_MOUNTED {
            self.0.invalidate_mounts();
        }
        Ok(())
    }
    fn on_volume_forgotten(&self, _fs_uuid: Option<String>) -> Result<(), String> { Ok(()) }
}

struct PackageReceiver(Arc<StorageStatsService>);
impl NativeBroadcastReceiver for PackageReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let action = delivery.intent.action.as_deref();
        if action == Some(ACTION_PACKAGE_REMOVED) || action == Some(ACTION_PACKAGE_FULLY_REMOVED) {
            self.0.handler.handler().remove_messages(MSG_PACKAGE_REMOVED);
            self.0.send(MSG_PACKAGE_REMOVED).map_err(ReceiverCallbackError::from)?;
        }
        Ok(())
    }
}

/// One StorageStatsService allocation. Binder, H messages, listeners and LocalManager all refer
/// to this same owner; a second quota or Installer authority is never created by a consumer.
pub struct StorageStatsService {
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    device_config: Arc<SystemServerDeviceConfig>,
    settings: NativeStorageStatsSettingsClient,
    _appops: NativeContextAppOpsManager,
    _user: NativeContextUserManager,
    _package: NativeContextPackageManager,
    storage: NativeContextStorageManager,
    installer: Arc<NativeInstaller>,
    handler: TypedHandler<Work>,
    h_state: Mutex<HState>,
    data_directory: PathBuf,
    threshold_percent_high: Mutex<i32>,
    quotas: Arc<Mutex<QuotaMap>>,
    receiver: Mutex<Option<NativeRegisteredReceiver>>,
    device_config_listener: Mutex<Option<native_device_config_read::NativeDeviceConfigListenerRegistration>>,
    augmenters: Mutex<Arc<Vec<Arc<AugmenterEntry>>>>,
}

impl StorageStatsService {
    /// Original `new StorageStatsService(context)`: construct all fields and synchronous
    /// registrations before Lifecycle assigns this instance to its `mService` field.
    pub fn construct(deps: StorageStatsDependencies) -> Result<Arc<Self>, StorageStatsFailure> {
        let defer_cache_quota_calculations = deps.defer_cache_quota_calculations;
        let appops = deps.context.appops_manager()
            .map_err(|error| format!("StorageStats AppOpsManager: {error:?}"))?
            .ok_or_else(|| "StorageStats AppOpsManager is null".to_owned())?;
        let user = deps.context.user_manager()
            .map_err(|error| format!("StorageStats UserManager: {error}"))?
            .ok_or_else(|| "StorageStats UserManager is null".to_owned())?;
        let package = deps.context.package_manager()
            .map_err(|error| format!("StorageStats PackageManager: {error}"))?
            .ok_or_else(|| "StorageStats PackageManager is null".to_owned())?;
        let storage = deps.context.storage_manager(deps.activity_thread.main_executor())?
            .ok_or_else(|| "StorageStats StorageManager is null".to_owned())?;
        let environment = AndroidUserStorageEnvironment::from_process_environment()?;
        let data_directory = environment.data_directory().to_path_buf();
        // This is a distinct `new Installer(context)`; SystemServer's earlier Installer is not
        // substituted. Its onStart may leave a retry queued rather than fail construction.
        #[cfg(target_os = "android")]
        use native_framework::native_background_thread;
        let background_thread = native_background_thread::BackgroundThread::process_shared()
            .map_err(|error| format!("StorageStats BackgroundThread: {error}"))?;
        let installer = Arc::new(NativeInstaller::new(&background_thread.handler())?);
        installer.start();
        if let Err(error) = installer.invalidate_mounts() {
            // AOSP invalidateMounts catches InstallerException and Slog.wtf, then continues.
            native_log_wtf::wtf(native_log_wtf::SYSTEM, "StorageStatsService",
                "Failed to invalidate mounts", Some(&error));
        }
        // H construction reads StatFs once before MSG101 is queued. This cannot be replaced by
        // a cached path or by the later CacheQuotaStrategy's own StatFs instance.
        let path: Vec<u16> = data_directory.to_string_lossy().to_utf16_vec();
        let stats = StatFs::new(Some(&path))?;
        let h_state = HState { previous_bytes: stats.available_bytes(),
            total_bytes: stats.total_bytes(), stats };
        let io_thread = crate::native_io_thread::IoThread::process_shared()
            .map_err(|error| format!("StorageStats IoThread: {error}"))?;
        let handler = io_thread.handler().typed(Arc::new(Dispatch));
        let owner = Arc::new(Self {
            context: deps.context, activity_thread: deps.activity_thread,
            device_config: deps.device_config, settings: deps.settings,
            _appops: appops, _user: user, _package: package, storage, installer,
            handler, h_state: Mutex::new(h_state), data_directory,
            threshold_percent_high: Mutex::new(THRESHOLD_DEFAULT),
            quotas: Arc::new(Mutex::new(HashMap::new())),
            receiver: Mutex::new(None), device_config_listener: Mutex::new(None),
            augmenters: Mutex::new(Arc::new(Vec::new())),
        });
        if defer_cache_quota_calculations {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "StorageStatsService", "CORE RECOVERY DIAGNOSTIC: cache quota calculation startup, package-removal trigger and threshold observation deferred; ExtServices quota binding/callback remain unfinished, not normal readiness");
        } else {
            owner.send(MSG_LOAD_CACHED_QUOTAS_FROM_FILE)?;
        }
        owner.storage.register_listener_retained(Arc::new(VolumeListener(Arc::clone(&owner))))?;
        owner.publish_local_manager()?;
        if !defer_cache_quota_calculations {
            owner.register_package_receiver()?;
            owner.update_config()?;
            owner.register_device_config_listener()?;
        }
        Ok(owner)
    }

    /// Original Lifecycle `publishBinderService` after its `mService` field holds this exact
    /// allocation. A publication error must not drop the already-constructed service.
    pub fn publish_binder_service(self: &Arc<Self>) -> Result<(), String> {
        let binder = binder_service::new(Arc::clone(self));
        binder::add_service(SERVICE_NAME, binder)
            .map_err(|error| format!("publish storagestats: {error}"))
    }

    fn send(self: &Arc<Self>, what: i32) -> Result<(), String> {
        match self.handler.send(Work { owner: Arc::clone(self), what },
            MessageOptions { what, ..Default::default() }) {
            // Handler.sendEmptyMessage returns false after Looper quit; all original callers
            // ignore that boolean, including the constructor and package receiver.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(format!("StorageStats H message {what}: {error}")),
        }
    }
    fn send_delayed(self: &Arc<Self>, what: i32, delay: u64) -> Result<(), String> {
        match self.handler.send_delayed(Work { owner: Arc::clone(self), what }, delay,
            MessageOptions { what, ..Default::default() }) {
            // H sends both delayed messages independently even if the first returns false.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(format!("StorageStats H delayed message {what}: {error}")),
        }
    }
    fn invalidate_mounts(&self) {
        if let Err(error) = self.installer.invalidate_mounts() {
            native_log_wtf::wtf(native_log_wtf::SYSTEM, "StorageStatsService",
                "Failed to invalidate mounts", Some(&error));
        }
    }
    fn register_package_receiver(self: &Arc<Self>) -> Result<(), String> {
        let object = NativeBroadcastReceiverObject::new(Box::new(PackageReceiver(Arc::clone(self))));
        let receiver = self.activity_thread.broadcast_receiver_in_context(&self.context, &object, None)
            .map_err(|error| error.to_string())?;
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_PACKAGE_REMOVED);
        filter.add_action(ACTION_PACKAGE_FULLY_REMOVED);
        filter.add_data_scheme("package");
        let _sticky = receiver.register_filter(ReceiverRegistrationSpec {
            filter, package_name: self.context.package_name(), feature_id: None,
            receiver_id: Some(format!("com.android.server.usage.StorageStatsService$2@{}",
                object.identity_hash_code())), required_permission: None,
            user_id: self.context.registration_user_id(), flags: 0,
        }).map_err(|error| error.to_string())?;
        *self.receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(receiver);
        Ok(())
    }
    fn update_config(&self) -> Result<(), String> {
        // Original synchronized(mLock) spans DeviceConfig.getInt, not merely the assignment.
        let mut threshold = self.threshold_percent_high.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *threshold = self.device_config.get_int(DEVICE_CONFIG_NAMESPACE,
            THRESHOLD_KEY, THRESHOLD_DEFAULT)
            .map_err(|error| format!("StorageStats DeviceConfig.getInt: {error}"))?;
        Ok(())
    }
    fn register_device_config_listener(self: &Arc<Self>) -> Result<(), String> {
        let owner = Arc::clone(self);
        let listener = Arc::new(move |_properties| owner.update_config().map_err(|error|
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, error))));
        let registration = self.device_config.register_handler_namespace_listener(
            DEVICE_CONFIG_NAMESPACE, self.activity_thread.main_executor(), listener)
            .map_err(|error| format!("StorageStats DeviceConfig listener: {error}"))?;
        *self.device_config_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            = Some(registration);
        Ok(())
    }

    fn strategy(&self) -> Result<Arc<CacheQuotaStrategy>, String> {
        let usage_stats = crate::native_usage_stats_internal_client::UsageStatsInternal::get()
            .ok_or_else(|| "StorageStats UsageStatsManagerInternal is null".to_owned())?;
        Ok(CacheQuotaStrategy::new(self.context.clone(), Arc::clone(&self.activity_thread),
            Arc::clone(&self.installer), usage_stats, Arc::clone(&self.quotas),
            self.data_directory.clone()))
    }

    fn handle_message(self: &Arc<Self>, what: i32) -> Result<(), StorageStatsFailure> {
        if !self.settings.cache_quota_calculations_enabled()? { return Ok(()); }
        match what {
            MSG_LOAD_CACHED_QUOTAS_FROM_FILE => {
                let strategy = self.strategy()?;
                let mut previous = match strategy.setup_quotas_from_file() {
                    Ok(value) => value,
                    Err(error) => { log::error!("An error occurred while reading the cache quota file: {error}"); -1 }
                };
                if previous < 0 {
                    let path: Vec<u16> = self.data_directory.to_string_lossy().to_utf16_vec();
                    // H's private StatFs has no escaping object alias. Sample
                    // doStat before borrowing H's Rust fields: original
                    // BlockGuard callbacks run before the snapshot assignment.
                    let updated = StatFs::new(Some(&path))?;
                    let mut state = self.h_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.stats = updated;
                    previous = state.stats.available_bytes();
                    drop(state);
                    strategy.recalculate_quotas()?;
                }
                self.h_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .previous_bytes = previous;
                self.send_delayed(MSG_CHECK_STORAGE_DELTA, DELAY_CHECK_STORAGE_DELTA)?;
                self.send_delayed(MSG_RECALCULATE_QUOTAS, DELAY_RECALCULATE_QUOTAS).map_err(Into::into)
            }
            MSG_RECALCULATE_QUOTAS => {
                self.strategy()?.recalculate_quotas()?;
                self.send_delayed(MSG_RECALCULATE_QUOTAS, DELAY_RECALCULATE_QUOTAS).map_err(Into::into)
            }
            MSG_PACKAGE_REMOVED => self.strategy()?.recalculate_quotas().map_err(Into::into),
            MSG_CHECK_STORAGE_DELTA => self.check_storage_delta(),
            _ => Ok(()),
        }
    }

    fn check_storage_delta(self: &Arc<Self>) -> Result<(), StorageStatsFailure> {
        let path: Vec<u16> = self.data_directory.to_string_lossy().to_utf16_vec();
        let updated = StatFs::new(Some(&path))?;
        let mut state = self.h_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.stats = updated;
        let available = state.stats.available_bytes();
        let delta = state.previous_bytes.wrapping_sub(available).wrapping_abs();
        let threshold_percent = *self.threshold_percent_high.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let delta_percent = if available > state.total_bytes.wrapping_mul(threshold_percent as i64) / 100 {
            5_i64
        } else { 2_i64 };
        let threshold = state.total_bytes.wrapping_mul(delta_percent) / 100;
        let changed = delta > threshold;
        if changed { state.previous_bytes = available; }
        drop(state);
        if changed {
            self.strategy()?.recalculate_quotas()?;
            return Err("StorageStats notifySignificantDelta ContentResolver.notifyChange is not connected".to_owned().into());
        }
        self.send_delayed(MSG_CHECK_STORAGE_DELTA, DELAY_CHECK_STORAGE_DELTA).map_err(Into::into)
    }
}

// Same original Pair(tag,augmenter) list and LocalService enclosing identity.
struct AugmenterEntry { tag: Option<Vec<u16>>, object: Arc<dyn StorageStatsAugmenter> }
struct LocalService(Arc<StorageStatsService>);
impl StorageStatsManagerLocal for LocalService {
    fn register_storage_stats_augmenter(&self, augmenter: Arc<dyn StorageStatsAugmenter>,
        tag: Option<Vec<u16>>) -> Result<(), CallbackFailure> {
        let entry = Arc::new(AugmenterEntry { tag, object: augmenter });
        let retired = {
            let mut current = self.0.augmenters.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut next = (**current).clone(); next.push(entry);
            std::mem::replace(&mut *current, Arc::new(next))
        };
        drop(retired); Ok(())
    }
}
struct TraceEnd;
impl Drop for TraceEnd {
    fn drop(&mut self) { native_framework::native_trace_client::trace_end(1 << 19); }
}
impl StorageStatsService {
    fn publish_local_manager(self: &Arc<Self>) -> Result<(), String> {
        let manager: Arc<dyn StorageStatsManagerLocal> = Arc::new(LocalService(self.clone()));
        native_local_manager_registry::add_typed_manager(
            "com.android.server.usage.StorageStatsManagerLocal", manager).map_err(|error| error.to_string())
    }
    fn for_each_augmenter(&self, query_tag: &str,
        mut consume: impl FnMut(&dyn StorageStatsAugmenter) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        // Original size captured once, get(i) LIVE on each iteration. This
        // registration-only COW collection never removes or deduplicates entries.
        let count = self.augmenters.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in 0..count {
            let pair = self.augmenters.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
            let mut name: Vec<u16> = query_tag.to_utf16_vec(); name.push(':' as u16);
            name.extend_from_slice(pair.tag.as_deref().unwrap_or(&[110, 117, 108, 108]));
            native_framework::native_trace_client::trace_begin_utf16(1 << 19, Some(&name));
            let _finally = TraceEnd;
            consume(pair.object.as_ref())?;
        }
        Ok(())
    }
    /// Original per-package typed callback dispatch. Installer/Binder query
    /// paths are a separate unimplemented subtree, not supplied by registration.
    pub fn augment_stats_for_package(&self, stats: &mut PackageStats, package: &[u16],
        user: i32, can_access_all: bool) -> Result<(), CallbackFailure> {
        self.for_each_augmenter("queryStatsForPackage",
            |augmenter| augmenter.augment_package(stats, package, user, can_access_all))
    }
    /// Original per-UID typed callback dispatch on the caller's same stats.
    pub fn augment_stats_for_uid(&self, stats: &mut PackageStats, uid: i32,
        can_access_all: bool) -> Result<(), CallbackFailure> {
        self.for_each_augmenter("queryStatsForUid", |augmenter| augmenter.augment_uid(stats, uid, can_access_all))
    }
    /// Original per-user typed callback dispatch on the caller's same stats.
    pub fn augment_stats_for_user(&self, stats: &mut PackageStats, user: i32) -> Result<(), CallbackFailure> {
        self.for_each_augmenter("queryStatsForUser", |augmenter| augmenter.augment_user(stats, user))
    }
}
