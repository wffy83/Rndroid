// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 ShortcutService publisher authority and lifecycle state machine.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_shortcut_state::environment::{
    AppSearchShortcutStore, BitmapCodec, ForegroundExecutor, ShortcutEnvironment,
    ShortcutFileIntegrity, ShortcutBootHooks,
};
use crate::native_shortcut_state::model::*;
use crate::native_shortcut_state::persistence::{ShortcutPaths, ShortcutStoreDiagnostic};
use crate::native_shortcut_state::pin::{
    PinConfirmation, PinRequestState, PinResultCallback, PreparedPinRequest,
    REQUEST_TYPE_APP_WIDGET, REQUEST_TYPE_SHORTCUT,
};
use crate::native_shortcut_state::runtime::{RuntimeEvent, ShortcutRuntime};
use crate::native_shortcut_state::ShortcutStringMap;
#[path = "packages.rs"]
mod packages;
#[cfg(target_os = "android")]
#[path = "launcher_reads.rs"]
mod launcher_reads;
use native_handler_runtime::Handler;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread::{self, ThreadId};

#[cfg(target_os = "android")]
#[path = "launcher_listeners.rs"]
mod launcher_listeners;
#[cfg(target_os = "android")]
pub use launcher_listeners::{ShortcutPackageListener, ShortcutChangeCallback};

#[cfg(native_services_image)]
struct PreloadUser {
    authority: Arc<ShortcutAuthority>,
    user_id: u32,
}

#[cfg(native_services_image)]
impl native_thread_abi::RustRun for PreloadUser {
    unsafe fn run(&self, _: *const std::ffi::c_void) -> native_thread_client::UncaughtFailure {
        use std::panic::{AssertUnwindSafe, catch_unwind};
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.authority.preload_user(self.user_id)
        }))
        .unwrap_or_else(|_| Err(native_handler_runtime::CallbackFailure::new(
            std::io::Error::other("NativeBoundary: owned Runnable callback panicked"),
        )));
        match result {
            Ok(()) => native_thread_client::UncaughtFailure::success(),
            Err(error) => error.into_future_completion().clone_failure(),
        }
    }
}

const CALLBACK_DELAY_MILLIS: u64 = 100;
const PROCESS_STATE_BOUND_FOREGROUND_SERVICE: i32 = 4;
const APP_SEARCH_SCHEMA_VERSION: i32 = 3;

#[derive(Clone, Debug)]
pub struct ShortcutConfiguration {
    pub save_delay_millis: u64,
    pub reset_interval_millis: i64,
    pub max_updates_per_interval: u32,
    pub max_shortcuts_per_activity: u32,
    pub max_shortcuts_per_app: u32,
    pub max_icon_dimension: u32,
    pub icon_format: Option<String>,
    pub icon_quality: u32,
}

impl ShortcutConfiguration {
    /// Original Java instance-field zero/null state. Construction must not read RAM,
    /// Resources density, global Settings or persistence ahead of initialize() at phase 480.
    fn constructor_fields() -> Self {
        Self {
            save_delay_millis: 0, reset_interval_millis: 0,
            max_updates_per_interval: 0, max_shortcuts_per_activity: 0,
            max_shortcuts_per_app: 0, max_icon_dimension: 0,
            icon_format: None, icon_quality: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
struct PendingChange {
    updated: BTreeMap<String, ShortcutInfo>,
    removed: BTreeMap<String, ShortcutInfo>,
}

#[derive(Default)]
struct State {
    #[cfg(target_os = "android")]
    package_listeners: Vec<Arc<dyn ShortcutPackageListener>>,
    #[cfg(target_os = "android")]
    shortcut_change_callbacks: Vec<Arc<dyn ShortcutChangeCallback>>,
    raw_last_reset_time: i64,
    // This is the API-34 DE base-state phase, distinct from per-user CE shortcut state.  It is
    // intentionally false while the Binder has already been published but LockSettings is not
    // ready; no constructor read/write may claim the base file before that phase.
    global_state_loaded: bool,
    users: BTreeMap<u32, ShortcutUserObject>,
    unlocked_users: BTreeSet<u32>,
    last_locked_user: i32,
    uid_process_states: BTreeMap<u32, i32>,
    uid_last_foreground_elapsed: BTreeMap<u32, i64>,
    pending_changes: BTreeMap<(u32, String), PendingChange>,
    // Original ArrayList insertion order, including USER_NULL for the base file. Saving walks
    // the exchanged list backwards; a separate bool/sorted set would change write order.
    dirty_user_ids: Vec<i32>,
    diagnostics: Vec<ShortcutStoreDiagnostic>,
    boot_completed: bool,
    shutdown: bool,
}

#[derive(Default)]
struct OwnerLockState {
    owner: Option<ThreadId>,
    depth: usize,
}

/// Java's `synchronized (mLock)` is reentrant. This owner-local monitor preserves that property
/// while serializing Binder calls, lifecycle callbacks, and Handler events against user unload.
#[derive(Default)]
struct OwnerLock {
    state: Mutex<OwnerLockState>,
    available: Condvar,
}

impl OwnerLock {
    fn enter(&self) -> OwnerLockGuard<'_> {
        let current = thread::current().id();
        let mut state = lock(&self.state);
        loop {
            match state.owner {
                None => {
                    state.owner = Some(current);
                    state.depth = 1;
                    return OwnerLockGuard { monitor: self };
                }
                Some(owner) if owner == current => {
                    state.depth += 1;
                    return OwnerLockGuard { monitor: self };
                }
                Some(_) => {
                    state = self
                        .available
                        .wait(state)
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                }
            }
        }
    }
}

struct OwnerLockGuard<'a> {
    monitor: &'a OwnerLock,
}

impl Drop for OwnerLockGuard<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.monitor.state);
        state.depth -= 1;
        if state.depth == 0 {
            state.owner = None;
            self.monitor.available.notify_one();
        }
    }
}

/// Narrow Shortcut-owned change edge injected by the final SystemServer composition.
///
/// The observer receives the committed delta on ShortcutService's own delivery point; it does
/// not expose Package or consumer state.
pub trait ShortcutObserver: Send + Sync {
    fn shortcuts_changed(
        &self,
        user_id: u32,
        package_name: &str,
        updated: &[ShortcutInfo],
        removed: &[ShortcutInfo],
    );
}

pub struct ShortcutAuthority {
    myself: Weak<ShortcutAuthority>,
    environment: Option<Arc<dyn ShortcutEnvironment>>,
    boot: Arc<dyn ShortcutBootHooks>,
    app_search_enabled: AtomicBool,
    search: Option<Arc<dyn AppSearchShortcutStore>>,
    bitmap_codec: Option<Arc<dyn BitmapCodec>>,
    // Preserve the injected lease's construction/drop boundary; Android file protection
    // uses the actual boot owner, while this retained field serves Host state samples.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    file_integrity: Option<Arc<dyn ShortcutFileIntegrity>>,
    foreground_executor: Option<Arc<dyn ForegroundExecutor>>,
    paths: ShortcutPaths,
    config: Mutex<ShortcutConfiguration>,
    owner_lock: OwnerLock,
    state: Mutex<State>,
    // Original mNonPersistentUsersLock/mNonPersistentUsers, independent of mLock
    // and the CE ShortcutUser map. These entries must not force a user load.
    #[cfg(target_os = "android")]
    non_persistent_monitor: OwnerLock,
    #[cfg(target_os = "android")]
    non_persistent_users: Mutex<BTreeMap<u32, launcher_reads::NonPersistentUser>>,
    runtime: Mutex<Option<ShortcutRuntime>>,
    observers: Mutex<Vec<Weak<dyn ShortcutObserver>>>,
}

/// Exact owner/runtime dependencies used to construct one Shortcut authority.
pub struct ShortcutAuthorityDependencies {
    pub environment: Option<Arc<dyn ShortcutEnvironment>>,
    pub boot: Arc<dyn ShortcutBootHooks>,
    pub search: Option<Arc<dyn AppSearchShortcutStore>>,
    pub bitmap_codec: Option<Arc<dyn BitmapCodec>>,
    pub file_integrity: Option<Arc<dyn ShortcutFileIntegrity>>,
    pub foreground_executor: Option<Arc<dyn ForegroundExecutor>>,
}

impl ShortcutAuthority {
    pub fn new(
        data_directory: impl Into<PathBuf>,
        dependencies: ShortcutAuthorityDependencies,
    ) -> Result<Arc<Self>, ShortcutError> {
        let ShortcutAuthorityDependencies {
            environment,
            boot,
            search,
            bitmap_codec,
            file_integrity,
            foreground_executor,
        } = dependencies;
        let paths = ShortcutPaths::under_data_directory(data_directory);
        let authority = Arc::new_cyclic(|myself| Self {
            myself: myself.clone(),
            environment,
            boot,
            app_search_enabled: AtomicBool::new(false),
            search,
            bitmap_codec,
            file_integrity,
            foreground_executor,
            paths,
            // The real Java constructor has default fields only.  Global settings and
            // `/data/system/shortcut_service.xml` are loaded in `initialize()` at
            // PHASE_LOCK_SETTINGS_READY, after `onStart()` has published the Binder.
            config: Mutex::new(ShortcutConfiguration::constructor_fields()),
            owner_lock: OwnerLock::default(),
            state: Mutex::new(State { last_locked_user: -1, ..State::default() }),
            #[cfg(target_os = "android")]
            non_persistent_monitor: OwnerLock::default(),
            #[cfg(target_os = "android")]
            non_persistent_users: Mutex::new(BTreeMap::new()),
            runtime: Mutex::new(None),
            observers: Mutex::new(Vec::new()),
        });
        Ok(authority)
    }

    /// Original mHandler assignment AFTER LocalServices.addService in the constructor.
    /// No advanced environment, bitmap, AppSearch engine or FileIntegrity is sampled here.
    pub fn attach_background_handler(self: &Arc<Self>, handler: Handler) -> Result<(), ShortcutError> {
        if lock(&self.runtime).is_some() {
            return Err(ShortcutError::Dependency("Shortcut Handler assigned twice".into()));
        }
        self.boot.bind_handler(Arc::downgrade(self), handler.clone())?;
        let runtime = ShortcutRuntime::attach(self, handler)?;
        *lock(&self.runtime) = Some(runtime);
        Ok(())
    }

    fn environment(&self) -> Result<&dyn ShortcutEnvironment, ShortcutError> {
        self.environment.as_deref().ok_or_else(|| ShortcutError::Dependency(
            "NativeBoundary: selected Shortcut operation's original owner supply is not paired".into()))
    }

    fn app_search(&self) -> Result<Option<&Arc<dyn AppSearchShortcutStore>>, ShortcutError> {
        if !self.app_search_enabled.load(Ordering::Relaxed) { return Ok(None); }
        self.search.as_ref().map(Some).ok_or_else(|| ShortcutError::Dependency(
            "NativeBoundary: selected Shortcut AppSearch operation is not paired".into()))
    }

    /// Original mIsAppSearchEnabled constructor assignment, after its real Context/LocalService
    /// captures. False before this statement is the original Java field state, not an override.
    pub fn set_app_search_feature(&self, enabled: bool) {
        self.app_search_enabled.store(enabled, Ordering::Relaxed);
    }

    /// ShortcutUser.getAppSearch reads the same captured UMI without adding a
    /// service-monitor section or substituting the per-user unlocked cache.
    pub fn app_search_user_unlocking_or_unlocked(&self, user: u32) -> Result<bool, ShortcutError> {
        self.boot.is_user_unlocking_or_unlocked(user as i32)
    }

    pub fn configuration(&self) -> ShortcutConfiguration {
        lock(&self.config).clone()
    }
    pub fn max_activity_shortcuts(&self)->i32{lock(&self.config).max_shortcuts_per_activity as i32}


    pub fn runtime(&self) -> Result<ShortcutRuntimeHandle<'_>, ShortcutError> {
        if lock(&self.runtime).is_none() {
            return Err(ShortcutError::IllegalState(
                "Shortcut runtime is not attached".into(),
            ));
        }
        Ok(ShortcutRuntimeHandle { authority: self })
    }

    /// Registers one process-local observer. The final SystemServer host owns the observer's
    /// strong reference and injects it into the consuming owner; Shortcut retains only a weak
    /// edge and prunes it during normal delta delivery.
    pub fn register_observer(&self, observer: Weak<dyn ShortcutObserver>) {
        lock(&self.observers).push(observer);
    }

    pub fn diagnostics(&self) -> Vec<ShortcutStoreDiagnostic> {
        lock(&self.state).diagnostics.clone()
    }

    /// API-34 `initialize()`: load the DE base state and global configuration only after
    /// LockSettings is ready.  The Binder is already published at this point.  Global state is
    /// disjoint from the lazily loaded per-user CE maps, so this never overwrites an earlier
    /// in-memory publisher mutation; normal SystemServer ordering keeps users locked until this
    /// phase in the first place.
    pub fn on_lock_settings_ready(&self) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        if lock(&self.state).global_state_loaded {
            return Ok(());
        }
        self.boot.load_configuration(&self.config)?;
        #[cfg(target_os = "android")]
        {
            let adjust = self.paths.load_global_native(&mut |value| lock(&self.state).raw_last_reset_time = value)?;
            lock(&self.state).global_state_loaded = true;
            if adjust { self.update_times_and_schedule_reset() } else { Ok(()) }
        }
        #[cfg(not(target_os = "android"))]
        {
        let (raw_last_reset_time, diagnostics) = match self.paths.load_global() {
            Ok(value) => value,
            Err(error) => (
                0,
                vec![ShortcutStoreDiagnostic::GlobalLoadFailed {
                    path: self.paths.global_file(),
                    error: error.to_string(),
                }],
            ),
        };
        {
            let mut state = lock(&self.state);
            // The owner monitor above serializes this phase against Binder/lifecycle work.  Do
            // not overwrite the default with a second load if a direct test host races it.
            if state.global_state_loaded {
                return Ok(());
            }
            state.raw_last_reset_time = raw_last_reset_time;
            state.global_state_loaded = true;
            state.diagnostics.extend(diagnostics);
        }
        self.update_times_and_schedule_reset()
        }
    }

    pub fn on_boot_completed(&self) {
        let _owner = self.owner_lock.enter();
        lock(&self.state).boot_completed = true;
    }

    pub fn is_boot_completed(&self) -> bool { lock(&self.state).boot_completed }

    /// The package receiver tests unlocked state under mLock before any data/extra reads.
    pub fn is_receiver_user_unlocked(&self, user: u32) -> Result<bool, ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.is_user_unlocked_l(user)
    }

    /// Original shutdown receiver: only a queued dirty runner selects cancellation/save.
    /// There is no blanket Binder gate, user flush, AppSearch engine lookup or shared-thread stop.
    pub fn shutdown_from_broadcast(&self) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        if self.boot.remove_pending_dirty_save() {
            let users = lock(&self.state).users.values().rev().map(|user|
                user.fields().runtime.clone()).collect::<Vec<_>>();
            for fields in users {
                fields.ok_or_else(|| ShortcutError::Dependency(
                    "NativeBoundary: detached ShortcutUser has no original runtime fields".into()))?
                    .0.cancel_all_in_flight_tasks()?;
            }
            self.save_dirty_info()?;
        }
        lock(&self.state).shutdown = true;
        Ok(())
    }

    pub fn report_receiver_exception(&self, message: &str,
        original: native_handler_runtime::CallbackFailure) -> Result<(), ShortcutError> {
        self.boot.report_wtf(message, original)
    }

    /// Marks the user unlocked synchronously, then uses AOSP's rare one-shot preload Thread.
    pub fn on_user_unlocked(self: &Arc<Self>, user_id: u32) -> Result<(), ShortcutError> {
        lock(&self.state).unlocked_users.insert(user_id);
        // injectRunOnNewThread uses the original unnamed Thread and inherits its parent metadata.
        #[cfg(native_services_image)]
        let thread = {
            let body = Arc::new(PreloadUser { authority: self.clone(), user_id });
            unsafe { native_thread_client::Thread::from_construction(
                native_framework::native_thread::create_unnamed_rust(body),
            ) }.map_err(Self::preload_construction_failure)?
        };
        #[cfg(not(native_services_image))]
        let thread = {
            use native_thread_pool_executor_client::{Completion, Value, thread_runnable_body};
            let authority = Arc::clone(self);
            let body = unsafe { thread_runnable_body(Box::new(move |_| {
                match authority.preload_user(user_id) {
                    Ok(()) => Completion::normal(Value::null()),
                    Err(error) => error.into_future_completion(),
                }
            })) };
            unsafe { native_thread_client::Thread::create_unnamed(Some(body)) }
                .map_err(|error| {
                    unsafe { (body.release)(body.context) };
                    Self::preload_construction_failure(error)
                })?
        };
        let result = unsafe { thread.start() };
        if result.code != 0 {
            return Err(native_thread_client::start_failure_uncaught(&result)
                .map(|original| ShortcutError::Original(unsafe {
                    native_handler_runtime::CallbackFailure::from_uncaught(original)
                })).unwrap_or_else(|| ShortcutError::Dependency(
                    "NativeBoundary: Shortcut preload Thread.start Throwable unavailable".into())));
        }
        // The original unlocked flag precedes construction/start and is not rolled back on
        // failure. Runtime retains the Thread/Run reference through its actual termination.
        Ok(())
    }

    fn preload_construction_failure(error: native_thread_client::ConstructionError) -> ShortcutError {
        error.uncaught().map(|original| ShortcutError::Original(unsafe {
            native_handler_runtime::CallbackFailure::from_uncaught(original)
        })).unwrap_or_else(|| ShortcutError::Dependency(
            "NativeBoundary: Shortcut preload Thread constructor Throwable unavailable".into()))
    }

    fn preload_user(&self, user_id: u32) -> Result<(), native_handler_runtime::CallbackFailure> {
        #[cfg(target_os = "android")]
        native_trace_client::trace_begin(1 << 19, Some("shortcutHandleUnlockUser"));
        let result = {
            let _owner = self.owner_lock.enter();
            self.ensure_user_loaded(user_id)
        };
        result.map_err(ShortcutError::into_callback_failure)?;
        // Original traceEnd is reached only after successful loading/scanning.
        #[cfg(target_os = "android")]
        native_trace_client::trace_end(1 << 19);
        Ok(())
    }

    pub fn on_user_stopped(&self, user_id: u32) -> Result<(), ShortcutError> {
        #[cfg(target_os = "android")]
        native_trace_client::trace_begin(1 << 19, Some("shortcutHandleStopUser"));
        {
            let _owner = self.owner_lock.enter();
            // unloadUserLocked calls getUser even when the user was not loaded. Failure must
            // leave the original published prefix/unlocked state, not perform rollback cleanup.
            self.ensure_user_loaded(user_id)?;
            let fields = lock(&self.state).users[&user_id].fields().runtime.clone()
                .ok_or_else(|| ShortcutError::Dependency(
                    "NativeBoundary: detached ShortcutUser has no original runtime fields".into()))?;
            fields.0.cancel_all_in_flight_tasks()?;
            self.save_dirty_info()?;
            lock(&self.state).users.remove(&user_id);
            lock(&self.state).unlocked_users.remove(&user_id);
        }
        #[cfg(target_os = "android")]
        native_trace_client::trace_end(1 << 19);
        Ok(())
    }

    pub fn on_user_removed(&self, user_id: u32) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        if let Some(search) = self.app_search()? {
            search.cancel_user(user_id);
        }
        self.cancel_pending_user_items(user_id);
        if !self.wait_user_bitmap_saves(user_id)? {
            lock(&self.state)
                .diagnostics
                .push(ShortcutStoreDiagnostic::BitmapWaitTimedOut);
        }
        {
            let mut state = lock(&self.state);
            state.users.remove(&user_id);
            state.unlocked_users.remove(&user_id);
            state.dirty_user_ids.retain(|id| *id != user_id as i32);
            state.pending_changes.retain(|(id, _), _| *id != user_id);
        }
        self.paths.delete_user(user_id)
    }

    fn cancel_pending_user_items(&self, user_id: u32) {
        let (packages, launchers) = {
            let state = lock(&self.state);
            let Some(user) = state.users.get(&user_id) else {
                return;
            };
            let user = user.fields();
            (
                user.packages.keys().cloned().collect::<Vec<_>>(),
                user.launchers
                    .keys()
                    .map(|(launcher_user_id, package_name)| {
                        (*launcher_user_id, package_name.clone())
                    })
                    .collect::<Vec<_>>(),
            )
        };
        if let Some(runtime) = lock(&self.runtime).as_ref() {
            runtime.cancel_user_items(user_id, &packages, &launchers);
        }
    }

    pub fn shutdown(&self) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        let (user_ids, raw, global_state_loaded) = {
            let mut state = lock(&self.state);
            state.shutdown = true;
            (
                state.users.keys().copied().collect::<Vec<_>>(),
                state.raw_last_reset_time,
                state.global_state_loaded,
            )
        };
        if let Some(runtime) = lock(&self.runtime).as_ref() {
            runtime.cancel_pending();
        }
        for user_id in user_ids {
            if let Some(search) = self.app_search()? {
                search.cancel_user(user_id);
            }
            self.flush_user(user_id)?;
        }
        // `shortcut_service.xml` has not been read before PHASE_LOCK_SETTINGS_READY.  A shutdown
        // in that narrow boot interval must not replace a valid DE file with constructor defaults.
        if global_state_loaded {
            let diagnostics = self.paths.save_global(raw)?;
            lock(&self.state).diagnostics.extend(diagnostics);
        }
        Ok(())
    }

    pub fn mutate(
        self: &Arc<Self>,
        caller: CallerIdentity,
        mut mutation: PublisherMutation,
    ) -> Result<MutationResult, ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.verify_publisher(caller, &mutation.package_name, mutation.user_id)?;
        self.ensure_user_loaded(mutation.user_id)?;
        let now = self.boot.wall_time_millis();
        let elapsed = self.boot.elapsed_realtime_millis();
        let configuration = self.configuration();
        let mut prepared_icons = Vec::new();
        for shortcut in &mut mutation.shortcuts {
            self.prepare_incoming_shortcut(
                &mutation.package_name,
                mutation.user_id,
                shortcut,
                now,
            )?;
            if let Some(icon) = shortcut.icon() {
                if matches!(icon.kind, IconKind::Bitmap | IconKind::AdaptiveBitmap) {
                    let bytes = self.bitmap_codec.as_ref().ok_or_else(|| ShortcutError::Dependency(
                        "NativeBoundary: selected Shortcut bitmap operation is not paired".into()))?.shrink_and_encode(
                        &icon.encoded_data,
                        icon.width,
                        icon.height,
                        configuration.max_icon_dimension,
                        configuration.icon_format.as_deref().ok_or_else(|| ShortcutError::Original(
                            native_throwable_sdk::null_pointer_message(None)))?,
                        configuration.icon_quality,
                    )?;
                    shortcut.fields_mut().flags |= FLAG_HAS_ICON_FILE | FLAG_ICON_FILE_PENDING_SAVE;
                    if icon.kind == IconKind::AdaptiveBitmap {
                        shortcut.fields_mut().flags |= FLAG_ADAPTIVE_BITMAP;
                    }
                    shortcut.fields_mut().icon = None;
                    prepared_icons.push((shortcut.id(), bytes));
                }
            }
        }

        let (package, before, caller_foreground, last_foreground, unlimited) = {
            let mut state = lock(&self.state);
            if state.shutdown {
                return Err(ShortcutError::IllegalState(
                    "ShortcutService is shutting down".into(),
                ));
            }
            self.ensure_package_in_state(
                &mut state,
                mutation.user_id,
                &mutation.package_name,
                now,
            )?;
            let before=snapshot_shortcuts(&state.users[&mutation.user_id].fields().packages[&mutation.package_name].fields().shortcuts);
            let caller_foreground = state
                .uid_process_states
                .get(&caller.uid)
                .copied()
                .unwrap_or(i32::MAX)
                <= PROCESS_STATE_BOUND_FOREGROUND_SERVICE;
            let last_foreground = state
                .uid_last_foreground_elapsed
                .get(&caller.uid)
                .copied()
                .unwrap_or(0);
            let unlimited = self
                .environment()?
                .has_permission(caller.uid, PERMISSION_UNLIMITED_SHORTCUTS);
            let package = state
                .users
                .get_mut(&mutation.user_id)
                .and_then(|user| user.fields().packages.get(&mutation.package_name).cloned())
                .expect("package inserted above");
            (package, before, caller_foreground, last_foreground, unlimited)
        };
        {
            let mut package = package.fields();
            self.refresh_package_quota(
                &mut package,
                now,
                elapsed,
                caller_foreground,
                last_foreground,
                &configuration,
            );
            if uses_quota(&mutation.kind) && !unlimited && !caller_foreground {
                if package.api_call_count >= configuration.max_updates_per_interval {
                    return Err(ShortcutError::RateLimited);
                }
                package.api_call_count += 1;
                package.last_known_foreground_elapsed_time = last_foreground;
            }
        }
        // Keep the original service monitor while releasing native storage
        // guards before Update invokes the Intent owner's real copy constructor.
        apply_mutation(&package, &mutation, now, &configuration)?;
        let (after, remaining, reset_time) = {
            let mut package = package.fields();
            normalize_ranks(&mut package);
            verify_capacity(&package, &configuration)?;
            let after = package.shortcuts.clone();
            let remaining = configuration
                .max_updates_per_interval
                .saturating_sub(package.api_call_count);
            (
                after,
                remaining,
                package.last_reset_time + configuration.reset_interval_millis,
            )
        };

        for (shortcut_id, bytes) in prepared_icons {
            self.enqueue_bitmap_save(
                mutation.user_id,
                &mutation.package_name,
                &shortcut_id,
                bytes,
            )?;
        }
        self.record_changes(mutation.user_id, &mutation.package_name, &before, &after)?;
        self.schedule_package_save(mutation.user_id, &mutation.package_name)?;
        Ok(MutationResult {
            success: true,
            changed: shortcuts_changed(&before,&after),
            remaining_calls: remaining,
            reset_time_millis: reset_time,
            shortcuts: after.values().cloned().collect(),
        })
    }

    pub fn query_publisher(
        &self,
        caller: CallerIdentity,
        query: &ShortcutQuery,
    ) -> Result<Vec<ShortcutInfo>, ShortcutError> {
        let _owner = self.owner_lock.enter();
        let package_name = query.package_name.as_deref().ok_or_else(|| {
            ShortcutError::InvalidArgument("publisher query requires package".into())
        })?;
        self.verify_publisher(caller, package_name, query.user_id)?;
        self.ensure_user_loaded(query.user_id)?;
        let package={let state=lock(&self.state);
            let selected=state.users[&query.user_id].fields().packages.get(package_name).cloned();
            selected};
        let Some(package)=package else{return Ok(Vec::new());};
        let _package_monitor=package.monitor().enter();
        let candidates={let fields=package.fields();
            fields.shortcuts.values().filter(|shortcut|matches_publisher_query(shortcut,query)).cloned().collect::<Vec<_>>()};
        candidates.into_iter().map(|shortcut|shortcut.projected(query.clone_flags|CLONE_REMOVE_FOR_CREATOR)
            .map_err(ShortcutError::Original)).collect()
    }

    pub fn query_launcher(
        &self,
        caller: CallerIdentity,
        calling_package: &str,
        query: &ShortcutQuery,
    ) -> Result<Vec<ShortcutInfo>, ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.verify_launcher(caller, calling_package, query.launcher_user_id, false)?;
        if (!query.shortcut_ids.is_empty() || !query.locus_ids.is_empty())
            && query.package_name.is_none()
        {
            return Err(ShortcutError::InvalidArgument(
                "shortcutIds or locusIds requires a package".into(),
            ));
        }
        if query.query_flags & GET_PERSONS_DATA != 0
            && !self
                .environment()?
                .has_permission(caller.uid, PERMISSION_ACCESS_SHORTCUTS)
        {
            return Err(ShortcutError::Security(
                "GET_PERSONS_DATA requires ACCESS_SHORTCUTS".into(),
            ));
        }
        self.ensure_user_loaded(query.user_id)?;
        self.ensure_user_loaded(query.launcher_user_id)?;
        let all_pinned = query.query_flags & MATCH_PINNED_BY_ANY_LAUNCHER != 0
            && self.can_see_any_pinned(caller, calling_package, query.launcher_user_id)?;
        let user={lock(&self.state).users[&query.user_id].clone()};
        let launcher_key=(query.launcher_user_id,calling_package.to_owned());
        let (packages,pins)={let fields=user.fields();
            let packages=match query.package_name.as_deref(){
                Some(name)=>fields.packages.get(name).cloned().into_iter().collect::<Vec<_>>(),
                None=>fields.packages.values().cloned().collect(),
            };
            let pins=fields.launchers.get(&launcher_key).map(|launcher|launcher.pinned_shortcuts.clone());
            (packages,pins)
        };
        let mut result=Vec::new();
        for package in packages{
            let _package_monitor=package.monitor().enter();
            let selected={let fields=package.fields();
                if fields.package_info.shadow{None}else{
                    Some((fields.package_name.clone(),fields.shortcuts.values().cloned().collect::<Vec<_>>()))}};
            let Some((name,candidates))=selected else{continue;};
            let own_pins=pins.as_ref().and_then(|pins|pins.get(&(query.user_id,name)));
            for shortcut in candidates{
                if matches_query(&shortcut,query,own_pins,all_pinned){
                    let mut flags=query.clone_flags|CLONE_REMOVE_FOR_LAUNCHER;
                    if query.query_flags&GET_KEY_FIELDS_ONLY!=0{flags|=CLONE_REMOVE_NON_KEY_INFO;}
                    if query.query_flags&GET_PERSONS_DATA!=0{flags&=!CLONE_REMOVE_PERSON;}
                    let mut projected=shortcut.projected(flags)?;
                    if own_pins.map_or(true,|ids|!ids.contains(&shortcut.id())){projected.fields_mut().flags&=!FLAG_PINNED;}
                    result.push(projected);
                }
            }
        }
        if query.query_flags & GET_PERSISTED_DATA != 0 {
            if let (Some(search), Some(package_name)) =
                (self.app_search()?, query.package_name.as_deref())
            {
                let missing = query
                    .shortcut_ids
                    .iter()
                    .filter(|id| {
                        !result
                            .iter()
                            .any(|shortcut| shortcut.id().as_str() == id.as_str())
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                if !missing.is_empty() {
                    let mut clone_flags = query.clone_flags | CLONE_REMOVE_FOR_LAUNCHER;
                    if query.query_flags & GET_KEY_FIELDS_ONLY != 0 {
                        clone_flags |= CLONE_REMOVE_NON_KEY_INFO;
                    }
                    if query.query_flags & GET_PERSONS_DATA != 0 {
                        clone_flags &= !CLONE_REMOVE_PERSON;
                    }
                    result.extend(
                        self.query_app_search_ids(
                            Arc::clone(search),
                            package_name,
                            query.user_id,
                            missing,
                        )?
                        .into_iter()
                        .map(|shortcut|shortcut.projected(clone_flags)).collect::<Result<Vec<_>,_>>()?,
                    );
                }
            }
        }
        Ok(result)
    }

    pub fn usage_limit(
        &self,
        caller: CallerIdentity,
        package_name: &str,
        user_id: u32,
    ) -> Result<UsageLimit, ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.verify_publisher(caller, package_name, user_id)?;
        self.ensure_user_loaded(user_id)?;
        let configuration = self.configuration();
        let state = lock(&self.state);
        let (calls, reset) = state.users[&user_id].fields()
            .packages
            .get(package_name)
            .map(|package| { let package = package.fields(); (package.api_call_count, package.last_reset_time) })
            .unwrap_or((0, state.raw_last_reset_time));
        Ok(UsageLimit {
            max_shortcuts_per_activity: configuration.max_shortcuts_per_activity,
            max_shortcuts_per_app: configuration.max_shortcuts_per_app,
            max_updates_per_interval: configuration.max_updates_per_interval,
            remaining_call_count: configuration.max_updates_per_interval.saturating_sub(calls),
            reset_time_millis: reset + configuration.reset_interval_millis,
            icon_max_width: configuration.max_icon_dimension,
            icon_max_height: configuration.max_icon_dimension,
        })
    }

    pub fn report_shortcut_used(
        &self,
        caller: CallerIdentity,
        package_name: &str,
        shortcut_id: &str,
        user_id: u32,
    ) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.verify_publisher(caller, package_name, user_id)?;
        self.ensure_user_loaded(user_id)?;
        let exists = lock(&self.state).users[&user_id].fields()
            .packages
            .get(package_name)
            .map_or(false, |package| package.fields().shortcuts.contains_key(shortcut_id));
        if !exists {
            return Err(ShortcutError::NotFound(format!(
                "shortcut {shortcut_id} does not exist"
            )));
        }
        self.environment()?
            .report_shortcut_used(package_name, shortcut_id, user_id);
        let package_name = package_name.to_owned();
        let shortcut_id = shortcut_id.to_owned();
        let _ = self.schedule_app_search_operation(package_name.clone(), user_id, move |search| {
            let _ = search.report_usage(&package_name, user_id, &shortcut_id);
        });
        Ok(())
    }

    pub fn get_share_targets(
        &self,
        caller: CallerIdentity,
        calling_package: &str,
        filter: &IntentSpec,
        user_id: u32,
    ) -> Result<Vec<ShareShortcut>, ShortcutError> {
        let _owner = self.owner_lock.enter();
        if calling_package.is_empty() {
            return Err(ShortcutError::InvalidArgument(
                "calling package must not be empty".into(),
            ));
        }
        if !self.is_chooser_caller(caller)? {
            self.verify_publisher(caller, calling_package, user_id)?;
        }
        self.enforce_manage_app_predictions(caller)?;
        self.ensure_user_loaded(user_id)?;
        self.matching_share_targets(filter, user_id)
    }

    fn matching_share_targets(
        &self,
        filter: &IntentSpec,
        user_id: u32,
    ) -> Result<Vec<ShareShortcut>, ShortcutError> {
        let chooser_package = self
            .environment()?
            .chooser_package()
            .unwrap_or_else(|| "android".to_owned());
        let user={lock(&self.state).users[&user_id].clone()};
        let (packages,chooser_pins)={let fields=user.fields();
            (fields.packages.values().cloned().collect::<Vec<_>>(),
                fields.launchers.get(&(0,chooser_package)).map(|launcher|launcher.pinned_shortcuts.clone()))
        };
        let mut result=Vec::new();
        for package in packages{
            let _package_monitor=package.monitor().enter();
            let selected={let fields=package.fields();
                if fields.package_info.shadow{None}else{
                    let targets=fields.share_targets.iter().filter(|target|share_target_matches(target,filter)).cloned().collect::<Vec<_>>();
                    if targets.is_empty(){None}else{Some((fields.package_name.clone(),targets,
                        fields.shortcuts.values().cloned().collect::<Vec<_>>()))}}};
            let Some((name,targets,shortcuts))=selected else{continue;};
            let own_pins=chooser_pins.as_ref().and_then(|pins|pins.get(&(user_id,name)));
            for shortcut in shortcuts{
                let pinned=own_pins.map_or(false,|ids|ids.contains(&shortcut.id()));
                if shortcut.disabled_reason()>=DISABLED_REASON_RESTORE_ISSUE||shortcut.has_flags(FLAG_MANIFEST)
                    ||!(shortcut.has_flags(FLAG_DYNAMIC|FLAG_CACHED_ALL)||pinned){continue;}
                let Some(target)=targets.iter().find(|target|target.categories.iter().all(|category|shortcut.has_category(category)))else{continue;};
                let mut projected=shortcut.clone_filtered(CLONE_REMOVE_FOR_APP_PREDICTION)?;
                if !pinned{projected.fields_mut().flags&=!FLAG_PINNED;}
                result.push(ShareShortcut{shortcut:projected,target_component:target.target_class.clone()});
            }
        }

        Ok(result)
    }

    pub fn has_share_targets(
        &self,
        caller: CallerIdentity,
        owner_package: &str,
        package_to_check: &str,
        user_id: u32,
    ) -> Result<bool, ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.verify_publisher(caller, owner_package, user_id)?;
        self.enforce_manage_app_predictions(caller)?;
        self.ensure_user_loaded(user_id)?;
        Ok(lock(&self.state).users[&user_id].fields()
            .packages
            .get(package_to_check)
            .map_or(false, |package| !package.fields().share_targets.is_empty()))
    }

    pub fn is_sharing_shortcut(
        &self,
        caller: CallerIdentity,
        calling_package: &str,
        package_name: &str,
        shortcut_id: &str,
        filter: &IntentSpec,
        user_id: u32,
    ) -> Result<bool, ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.verify_publisher(caller, calling_package, caller.user_id())?;
        self.enforce_manage_app_predictions(caller)?;
        self.ensure_user_loaded(user_id)?;
        Ok(self
            .matching_share_targets(filter, user_id)?
            .iter()
            .any(|item| {
                item.shortcut.package_name() == package_name && item.shortcut.id() == shortcut_id
            }))
    }

    pub fn backup_payload(
        &self,
        caller: CallerIdentity,
        user_id: u32,
    ) -> Result<Vec<u8>, ShortcutError> {
        let _owner = self.owner_lock.enter();
        if !caller.is_system() {
            return Err(ShortcutError::Security("backup is system-only".into()));
        }
        self.ensure_user_loaded(user_id)?;
        if !self.wait_user_bitmap_saves(user_id)? {
            lock(&self.state)
                .diagnostics
                .push(ShortcutStoreDiagnostic::BitmapWaitTimedOut);
        }
        let state = lock(&self.state);
        let result = self.paths.backup_user(&state.users[&user_id].fields());
        result
    }

    pub fn apply_restore(
        self: &Arc<Self>,
        caller: CallerIdentity,
        payload: &[u8],
        user_id: u32,
    ) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        if !caller.is_system() {
            return Err(ShortcutError::Security("restore is system-only".into()));
        }
        self.ensure_user_loaded(user_id)?;
        let now = self.boot.wall_time_millis();
        let restored = self.paths.parse_backup(payload, user_id, now)?;
        {
            let mut state = lock(&self.state);
            let current = state.users.get_mut(&user_id).expect("user loaded above");
            let mut current = current.fields();
            merge_restored_user(&mut current, restored);
            current.restore_from_os_fingerprint = Some(self.environment()?.build_fingerprint());
        }
        self.attempt_restore_for_installed_packages(user_id)?;
        self.schedule_user_save(user_id)?;
        Ok(())
    }

    pub fn reset_throttling(
        &self,
        caller: CallerIdentity,
        user_id: u32,
    ) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        if !(caller.is_system()
            || caller.is_shell()
            || self
                .environment()?
                .has_permission(caller.uid, PERMISSION_RESET_THROTTLING))
        {
            return Err(ShortcutError::Security("reset throttling denied".into()));
        }
        self.ensure_user_loaded(user_id)?;
        let now = self.boot.wall_time_millis();
        let state = lock(&self.state);
        let packages = state.users.get(&user_id).map(|user|
            user.fields().packages.values().cloned().collect::<Vec<_>>()).unwrap_or_default();
        for package in packages {
            let mut package = package.fields();
            package.api_call_count = 0;
            package.last_reset_time = now;
        }
        drop(state);
        self.schedule_user_save(user_id)
    }

    pub fn on_package_added_or_updated(
        &self,
        user_id: u32,
        package_name: &str,
        replacing: bool,
    ) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        if !self.is_user_loaded_and_unlocked(user_id)? {
            return Ok(());
        }
        self.rescan_package(user_id, package_name, replacing)?;
        self.attempt_restore_package(user_id, package_name)?;
        self.schedule_package_save(user_id, package_name)
    }

    pub fn on_package_removed(
        &self,
        user_id: u32,
        package_name: &str,
        replacing: bool,
    ) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        if replacing {
            return Ok(());
        }
        let mut changed_packages = Vec::new();
        {
            let mut state = lock(&self.state);
            for (owner_user_id, user) in &mut state.users {
                let mut user = user.fields();
                if *owner_user_id == user_id {
                    if let Some(removed) = user.packages.remove(package_name) {
                        let removed = removed.fields();
                        changed_packages.push((
                            *owner_user_id,
                            removed.package_name.clone(),
                            snapshot_shortcuts(&removed.shortcuts),
                        ));
                    }
                }
                let launcher_keys = user
                    .launchers
                    .keys()
                    .filter(|(launcher_user, launcher_package)| {
                        *launcher_user == user_id && launcher_package == package_name
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                for key in launcher_keys {
                    if let Some(launcher) = user.launchers.remove(&key) {
                        self.paths.delete_launcher(
                            *owner_user_id,
                            &launcher.package_name,
                            launcher.package_user_id,
                        )?;
                    }
                }
                for launcher in user.launchers.values_mut() {
                    launcher
                        .pinned_shortcuts
                        .remove(&(user_id, package_name.to_owned()));
                }
            }
        }
        self.paths.delete_package(user_id, package_name)?;
        let app_search_package = package_name.to_owned();
        let _ = self.schedule_app_search_operation(
            app_search_package.clone(),
            user_id,
            move |search| {
                let _ = search.remove_all(&app_search_package, user_id);
            },
        );
        for (owner, package, before) in changed_packages {
            self.schedule_user_save(owner)?;
            self.record_changes(owner, &package, &before, &ShortcutStringMap::new())?;
        }
        Ok(())
    }

    pub fn on_package_data_cleared(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        if !self.is_user_loaded_and_unlocked(user_id)? {
            return Ok(());
        }
        let before = {
            let mut state = lock(&self.state);
            state
                .users
                .get_mut(&user_id)
                .and_then(|user| user.fields().packages.remove(package_name))
        };
        self.paths.delete_package(user_id, package_name)?;
        self.rescan_package(user_id, package_name, true)?;
        let after = lock(&self.state).users[&user_id].fields()
            .packages
            .get(package_name)
            .map(|package| package.fields().shortcuts.clone())
            .unwrap_or_default();
        self.record_changes(
            user_id,
            package_name,
            &before.map(|package|snapshot_shortcuts(&package.fields().shortcuts)).unwrap_or_default(),
            &after,
        )?;
        self.schedule_package_save(user_id, package_name)
    }

    pub fn on_locale_changed(&self) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        let loaded = lock(&self.state).users.keys().copied().collect::<Vec<_>>();
        for user_id in loaded {
            let locales = self.environment()?.locale_tags(user_id);
            let package_names = {
                let mut state = lock(&self.state);
                let Some(user) = state.users.get_mut(&user_id) else { continue };
                let mut user = user.fields();
                if user.known_locales.as_deref() == Some(locales.as_str()) {
                    continue;
                }
                user.known_locales = Some(locales);
                for package in user.packages.values_mut() {
                    package.fields().api_call_count = 0;
                }
                user.packages.keys().cloned().collect::<Vec<_>>()
            };
            for package_name in package_names {
                self.rescan_package(user_id, &package_name, true)?;
                self.schedule_package_save(user_id, &package_name)?;
            }
            self.schedule_user_save(user_id)?;
        }
        Ok(())
    }

    pub fn on_default_launcher_changed(&self, user_id: u32) -> Result<(), ShortcutError> {
        // Original revoke runs before entering mLock, not under its package-state monitor.
        self.boot.revoke_all_shortcut_uri_grants()?;
        let _owner = self.owner_lock.enter();
        if let Some(user) = lock(&self.state).users.get_mut(&user_id) {
            user.fields().cached_launcher = None;
        }
        Ok(())
    }

    pub fn on_uid_state_changed(&self, uid: u32, process_state: i32) {
        const TAG: u64 = 1 << 19;
        #[cfg(target_os = "android")]
        native_trace_client::trace_begin(TAG, Some("shortcutHandleOnUidStateChanged"));
        {
            let _owner = self.owner_lock.enter();
            lock(&self.state).uid_process_states.insert(uid, process_state);
            if process_state <= PROCESS_STATE_BOUND_FOREGROUND_SERVICE {
                let elapsed = self.boot.elapsed_realtime_millis();
                lock(&self.state).uid_last_foreground_elapsed.insert(uid, elapsed);
            }
        }
        #[cfg(target_os = "android")]
        native_trace_client::trace_end(TAG);
    }

    pub fn pin_shortcuts(
        &self,
        caller: CallerIdentity,
        calling_package: &str,
        launcher_user_id: u32,
        package_user_id: u32,
        package_name: &str,
        shortcut_ids: &[String],
    ) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.verify_launcher(caller, calling_package, launcher_user_id, false)?;
        self.ensure_user_loaded(package_user_id)?;
        let (before, after) = {
            let mut state = lock(&self.state);
            let user = state
                .users
                .get_mut(&package_user_id)
                .expect("user loaded above");
            let mut user = user.fields();
            let before = user
                .packages
                .get(package_name)
                .map(|package|snapshot_shortcuts(&package.fields().shortcuts))
                .unwrap_or_default();
            let launcher = user
                .launchers
                .entry((launcher_user_id, calling_package.to_owned()))
                .or_insert_with(|| {
                    ShortcutLauncher::new(
                        calling_package.to_owned(),
                        launcher_user_id,
                        package_user_id,
                    )
                });
            launcher.pinned_shortcuts.insert(
                (package_user_id, package_name.to_owned()),
                shortcut_ids.iter().cloned().collect(),
            );
            refresh_pinned_flags(&mut user, package_name);
            let after = user
                .packages
                .get(package_name)
                .map(|package| package.fields().shortcuts.clone())
                .unwrap_or_default();
            (before, after)
        };
        self.record_changes(package_user_id, package_name, &before, &after)?;
        self.schedule_launcher_save(package_user_id, launcher_user_id, calling_package)?;
        self.schedule_package_save(package_user_id, package_name)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn cache_shortcuts(
        &self,
        caller: CallerIdentity,
        calling_package: &str,
        package_user_id: u32,
        package_name: &str,
        shortcut_ids: &[String],
        cache_flags: u32,
        cache: bool,
    ) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.verify_launcher(caller, calling_package, caller.user_id(), true)?;
        self.ensure_user_loaded(package_user_id)?;
        let flag = cache_flag(cache_flags)?;
        let (before, after) = {
            let mut state = lock(&self.state);
            let package = state
                .users
                .get_mut(&package_user_id)
                .and_then(|user| user.fields().packages.get(package_name).cloned())
                .ok_or_else(|| ShortcutError::NotFound(package_name.to_owned()))?;
            let mut package = package.fields();
            let before=snapshot_shortcuts(&package.shortcuts);
            for shortcut_id in shortcut_ids {
                let shortcut = package.shortcuts.get_mut(shortcut_id).ok_or_else(|| {
                    ShortcutError::NotFound(format!("shortcut {shortcut_id} does not exist"))
                })?;
                if cache {
                    shortcut.fields_mut().flags |= flag;
                } else {
                    shortcut.fields_mut().flags &= !flag;
                }
            }
            remove_orphans(&mut package);
            (before, package.shortcuts.clone())
        };
        self.record_changes(package_user_id, package_name, &before, &after)?;
        self.schedule_package_save(package_user_id, package_name)
    }

    pub fn shortcut_for_start(
        &self,
        caller: CallerIdentity,
        calling_package: &str,
        launcher_user_id: u32,
        package_user_id: u32,
        package_name: &str,
        shortcut_id: &str,
    ) -> Result<Option<(u32, Vec<crate::native_shortcut_state::ShortcutIntent>, Option<String>)>, ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.ensure_user_loaded(package_user_id)?;
        self.ensure_user_loaded(launcher_user_id)?;
        let can_see_any = self.can_see_any_pinned(caller, calling_package, launcher_user_id)?;

        // The shortcut launch path deliberately permits a former launcher to start a shortcut
        // that it still pins. Only callers that do not own that pin need current host access.
        let (pinned_by_caller, package_exists, shortcut) = {
            let state = lock(&self.state);
            let user = &state.users[&package_user_id].fields();
            let pinned_by_caller = user
                .launchers
                .get(&(launcher_user_id, calling_package.to_owned()))
                .and_then(|launcher| {
                    launcher
                        .pinned_shortcuts
                        .get(&(package_user_id, package_name.to_owned()))
                })
                .map_or(false, |ids| ids.contains(shortcut_id));
            let package = user.packages.get(package_name);
            let package_exists = package.is_some();
            let shortcut = package.and_then(|package| {
                let package = package.fields();
                if package.package_info.shadow { None } else { package.shortcuts.get(shortcut_id).cloned() }
            })
                .filter(|shortcut| {
                    can_see_any
                        || !shortcut.is_floating()
                        || shortcut.has_flags(FLAG_CACHED_ALL)
                        || pinned_by_caller
                })
                ;
            (pinned_by_caller, package_exists, shortcut)
        };
        if !pinned_by_caller {
            self.verify_launcher(caller, calling_package, launcher_user_id, false)?;
        }

        let shortcut = match shortcut {
            Some(shortcut) => {
                if !shortcut.is_enabled() || !(shortcut.is_alive() || can_see_any) {
                    return Ok(None);
                }
                shortcut
            }
            None if package_exists => {
                let Some(search) = self.app_search()?.map(Arc::clone) else {
                    return Ok(None);
                };
                // API 34 falls back to ShortcutPackage's AppSearch document only when the
                // in-memory launcher view misses.  An AppSearch/session failure is observed by
                // the consumer as a failed (false) launch, not a fabricated shortcut.
                let mut shortcuts = match self.query_app_search_ids(
                    search,
                    package_name,
                    package_user_id,
                    vec![shortcut_id.to_owned()],
                ) {
                    Ok(shortcuts) => shortcuts,
                    Err(_) => return Ok(None),
                };
                let Some(shortcut) = shortcuts.pop() else {
                    return Ok(None);
                };
                shortcut
            }
            None => return Ok(None),
        };
        if shortcut.intents().is_empty() {
            return Ok(None);
        }
        let Some(publisher_uid) = self
            .environment()?
            .package_uid(package_name, package_user_id)
        else {
            return Ok(None);
        };
        Ok(Some((
            publisher_uid,
            shortcut.get_intents()?,
            shortcut.starting_theme_resource_name(),
        )))
    }

    pub fn icon_path(
        &self,
        caller: CallerIdentity,
        calling_package: &str,
        launcher_user_id: u32,
        package_user_id: u32,
        package_name: &str,
        shortcut_id: &str,
    ) -> Result<Option<String>, ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.verify_launcher(caller, calling_package, launcher_user_id, false)?;
        self.ensure_user_loaded(package_user_id)?;
        let saver = lock(&self.state).users[&package_user_id].fields().packages.get(package_name)
            .map(|package| package.fields().bitmap_saver.clone());
        if let Some(saver) = saver { if !saver.wait_for_all_saves()? {
            lock(&self.state)
                .diagnostics
                .push(ShortcutStoreDiagnostic::BitmapWaitTimedOut);
            return Ok(None);
        } }
        let state = lock(&self.state);
        let path = state.users[&package_user_id].fields()
            .packages
            .get(package_name)
            .and_then(|package| package.fields().shortcuts.get(shortcut_id)
                .and_then(|shortcut| shortcut.bitmap_path()));
        Ok(path)
    }

    pub fn grant_icon_uri(
        &self,
        caller: CallerIdentity,
        calling_package: &str,
        launcher_user_id: u32,
        package_user_id: u32,
        package_name: &str,
        shortcut_id: &str,
    ) -> Result<Option<String>, ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.verify_launcher(caller, calling_package, launcher_user_id, false)?;
        self.ensure_user_loaded(package_user_id)?;
        let state = lock(&self.state);
        let uri = state.users[&package_user_id].fields()
            .packages
            .get(package_name)
            .and_then(|package| package.fields().shortcuts.get(shortcut_id)
                .and_then(|shortcut| shortcut.icon_uri()));
        let publisher_uid = self.environment()?.package_uid(package_name, package_user_id);
        drop(state);
        if let (Some(uri), Some(publisher_uid)) = (&uri, publisher_uid) {
            self.environment()?.grant_shortcut_uri(
                calling_package,
                launcher_user_id,
                publisher_uid,
                uri,
            )?;
        }
        Ok(uri)
    }

    pub(in crate::native_shortcut_state) fn verify_launcher(
        &self,
        caller: CallerIdentity,
        calling_package: &str,
        launcher_user_id: u32,
        strict_access: bool,
    ) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        let expected_uid = self
            .environment()?
            .package_uid(calling_package, launcher_user_id)
            .ok_or_else(|| {
                ShortcutError::Security("calling launcher package does not exist".into())
            })?;
        if expected_uid != caller.uid {
            return Err(ShortcutError::Security(format!(
                "calling package {calling_package} does not belong to uid {}",
                caller.uid
            )));
        }
        self.ensure_user_loaded(launcher_user_id)?;
        let access = self
            .environment()?
            .has_permission(caller.uid, PERMISSION_ACCESS_SHORTCUTS);
        if strict_access && !access {
            return Err(ShortcutError::Security("ACCESS_SHORTCUTS required".into()));
        }
        if access {
            return Ok(());
        }
        let host = {
            let state = lock(&self.state);
            state
                .users
                .get(&launcher_user_id)
                .map_or(false, |user| user.fields().nonpersistent_host_packages.get(&caller.uid)
                    .map_or(false, |package| package == calling_package))
        };
        if host
            || self
                .environment()?
                .default_launcher(launcher_user_id)
                .as_deref()
                == Some(calling_package)
        {
            Ok(())
        } else {
            Err(ShortcutError::Security(
                "caller is not the shortcut host".into(),
            ))
        }
    }

    fn can_see_any_pinned(
        &self,
        caller: CallerIdentity,
        calling_package: &str,
        launcher_user_id: u32,
    ) -> Result<bool, ShortcutError> {
        if self
            .environment()?
            .has_permission(caller.uid, PERMISSION_ACCESS_SHORTCUTS)
        {
            return Ok(true);
        }
        Ok(lock(&self.state)
            .users
            .get(&launcher_user_id)
            .map_or(false, |user| user.fields().nonpersistent_host_packages.get(&caller.uid)
                .map_or(false, |package| package == calling_package)))
    }

    fn enforce_manage_app_predictions(&self, caller: CallerIdentity) -> Result<(), ShortcutError> {
        if caller.is_system()
            || self
                .environment()?
                .has_permission(caller.uid, PERMISSION_MANAGE_APP_PREDICTIONS)
        {
            Ok(())
        } else {
            Err(ShortcutError::Security(
                "MANAGE_APP_PREDICTIONS required".into(),
            ))
        }
    }

    fn is_chooser_caller(&self, caller: CallerIdentity) -> Result<bool, ShortcutError> {
        let environment = self.environment()?;
        Ok(environment.chooser_package()
            .and_then(|package| environment.package_uid(&package, 0))
            .map_or(false, |uid| uid % PER_USER_RANGE == caller.app_id()))
    }

    pub(in crate::native_shortcut_state) fn ensure_user_loaded(&self, user_id: u32) -> Result<(), ShortcutError> {
        let _owner = self.owner_lock.enter();
        if !self.is_user_unlocked_l(user_id)? {
            if lock(&self.state).last_locked_user != user_id as i32 {
                self.boot.report_locked_user()?;
                lock(&self.state).last_locked_user = user_id as i32;
            }
        } else {
            lock(&self.state).last_locked_user = -1;
        }
        if lock(&self.state).users.contains_key(&user_id) { return Ok(()); }
        let mut construct = || {
            let mut user = ShortcutUser::new(user_id, String::new());
            user.runtime = Some(self.boot.new_user_fields(user_id as i32)?);
            Ok(user)
        };
        let mut construct_package = |name: &str, user| {
            let mut package = ShortcutPackage::new(name.into(), user, 0);
            package.runtime = Some(self.boot.new_package_fields(name, user)?);
            Ok(package)
        };
        let (loaded, diagnostics) = self.paths.load_user(user_id, &mut construct, &mut construct_package,
            &mut || self.schedule_user_save(user_id),
            &|| self.boot.wall_time_millis())?;
        let user = match loaded { Some(user) => user, None => construct()? };
        {
            let mut state = lock(&self.state);
            state.diagnostics.extend(diagnostics);
            // Original mUsers.put precedes checkPackageChanges. A failed scan MUST leave
            // this same user and any already-applied prefix visible, not roll back a local copy.
            state.users.insert(user_id, ShortcutUserObject::new(user, self.myself.clone()));
        }
        self.check_package_changes(user_id)?;
        Ok(())
    }

    fn is_user_unlocked_l(&self, user_id: u32) -> Result<bool, ShortcutError> {
        if lock(&self.state).unlocked_users.contains(&user_id) { return Ok(true); }
        self.boot.is_user_unlocking_or_unlocked(user_id as i32)
    }

    fn throw_if_user_locked_l(&self, user_id: u32) -> Result<(), ShortcutError> {
        if self.is_user_unlocked_l(user_id)? { return Ok(()); }
        Err(ShortcutError::Original(native_throwable_sdk::illegal_state_message(Some(
            &format!("User {} is locked or not running", user_id as i32).to_utf16_vec()))))
    }

    fn check_package_changes(&self, user_id: u32) -> Result<(), ShortcutError> {
        if self.boot.is_safe_mode_enabled()? {
            self.boot.log_safe_mode_scan_skipped()?;
            return Ok(());
        }
        #[cfg(target_os = "android")]
        let start = self.boot.stat_start_time();
        let result = (|| {
        let _monitor = self.owner_lock.enter();
        // Original forAllPackageItems visits launchers, then packages. Every entry
        // independently performs the original installed query; a bulk scan is not
        // an authority-equivalent substitute for those calls.
        let items = {
            let state = lock(&self.state);
            let user = &state.users[&user_id].fields();
            user.launchers.values().map(|item| (item.package_user_id, item.package_name.clone(), item.package_info.shadow))
                .chain(user.packages.values().map(|item| { let item = item.fields();
                    (item.package_user_id, item.package_name.clone(), item.package_info.shadow) }))
                .collect::<Vec<_>>()
        };
        let mut gone = Vec::new();
        for (package_user, name, shadow) in items {
            if !shadow && !self.boot.is_package_installed(&name, package_user as i32)? {
                gone.push((package_user, name));
            }
        }
        for (package_user, name) in gone.into_iter().rev() {
            self.clean_up_package_locked(&name, user_id, package_user, false)?;
        }
        let old_scan = lock(&self.state).users[&user_id].fields().last_app_scan_time;
        let now = self.boot.wall_time_millis();
        let fingerprint = self.boot.build_fingerprint()?;
        let after_ota = lock(&self.state).users[&user_id].fields().last_app_scan_os_fingerprint.as_deref()
            != Some(fingerprint.as_str());
        let installed = self.boot.installed_scan_packages(user_id as i32)?
            .ok_or_else(|| ShortcutError::Original(native_throwable_sdk::null_pointer_failure()))?;
        for info in installed.into_iter().rev() {
            if after_ota || info.last_update_time >= old_scan {
                self.attempt_restore_package(user_id, &info.package_name)?;
                self.rescan_package(user_id, &info.package_name, true)?;
            }
        }
        lock(&self.state).users.get_mut(&user_id).expect("published user").fields().last_app_scan_time = now;
        // Original obtains the fingerprint again after the scan, not from the earlier test.
        let fingerprint = self.boot.build_fingerprint()?;
        lock(&self.state).users.get_mut(&user_id).expect("published user")
            .fields().last_app_scan_os_fingerprint = Some(fingerprint);
        self.schedule_user_save(user_id)
        })();
        #[cfg(target_os = "android")]
        self.boot.log_duration_stat(8, start)?;
        result
    }

    fn rescan_package(
        &self,
        user_id: u32,
        package_name: &str,
        force: bool,
    ) -> Result<(), ShortcutError> {
        let is_new = !lock(&self.state).users[&user_id].fields().packages.contains_key(package_name);
        if is_new {
            let fields = self.new_package(package_name, user_id)?;
            lock(&self.state).users.get_mut(&user_id).expect("published user")
                .fields().packages.insert(package_name.into(), fields);
        } else { self.attempt_restore_package(user_id, package_name)?; }
        let package = lock(&self.state).users[&user_id].fields().packages[package_name].clone();
        let Some(snapshot) = self.boot.scan_package_info(package_name, user_id as i32, false)? else {
            if is_new { lock(&self.state).users.get_mut(&user_id).expect("published user").fields().packages.remove(package_name); }
            return Ok(());
        };
        let needs_scan = {
            let fields = package.fields();
            is_new || force || fields.package_info.version_code != snapshot.version_code
                || fields.package_info.last_update_time != snapshot.last_update_time
        };
        if !needs_scan && self.package_activities_enabled(&package, user_id)? {
            // The original still checks all distinct activities at this point.
            // This supply is separate from query's permissions and must not be guessed true.
            return Ok(());
        }
        let configuration = self.configuration();
        let mut clear = || { package.fields().share_targets.clear(); };
        let manifest = self.boot.manifest_shortcuts(package_name, user_id,
            configuration.max_shortcuts_per_activity, &mut clear)?;
        if is_new && manifest.as_ref().map_or(true, Vec::is_empty) {
            lock(&self.state).users.get_mut(&user_id).expect("published user").fields().packages.remove(package_name);
            return Ok(());
        }
        {
            let mut fields = package.fields();
            fields.package_info.version_code = snapshot.version_code;
            fields.package_info.last_update_time = snapshot.last_update_time;
            fields.package_info.backup_allowed = snapshot.backup_allowed;
            fields.package_info.backup_allowed_initialized = true;
            // updateFromPackageInfo does NOT refresh signatures or backup-source fields.
        }
        self.refresh_package_resources(&package, user_id, is_new)?;
        self.publish_manifest_shortcuts(&package, manifest.as_deref())?;
        if manifest.is_some() { self.push_out_excess_shortcuts(&package)?; }
        self.package_shortcuts_changed(package, None, None)
    }

    fn ensure_package_in_state(
        &self,
        state: &mut State,
        user_id: u32,
        package_name: &str,
        now: i64,
    ) -> Result<(), ShortcutError> {
        if state.users[&user_id].fields().packages.contains_key(package_name) {
            return Ok(());
        }
        let snapshot = self
            .environment()?
            .package_snapshot(package_name, user_id)
            .ok_or_else(|| ShortcutError::NotFound(package_name.to_owned()))?;
        let configuration = self.configuration();
        let manifest = self.environment()?.parse_manifest_shortcuts(
            package_name,
            user_id,
            configuration.max_shortcuts_per_activity,
        )?;
        let mut package = ShortcutPackage::new(package_name.to_owned(), user_id, now);
        package.package_info = ShortcutPackageInfo::from_snapshot(&snapshot);
        merge_manifest(&mut package, manifest.shortcuts, manifest.share_targets);
        state
            .users
            .get_mut(&user_id)
            .expect("loaded caller")
            .fields().packages
            .insert(package_name.to_owned(), ShortcutPackageObject::new(package));
        Ok(())
    }

    fn verify_publisher(
        &self,
        caller: CallerIdentity,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), ShortcutError> {
        if package_name.is_empty() {
            return Err(ShortcutError::InvalidArgument(
                "package name must not be empty".into(),
            ));
        }
        if !caller.is_system() {
            if caller.user_id() != user_id {
                return Err(ShortcutError::Security(
                    "cross-user publisher call denied".into(),
                ));
            }
            let expected_uid = self
                .environment()?
                .package_uid(package_name, user_id)
                .ok_or_else(|| ShortcutError::Security("publisher package not found".into()))?;
            if expected_uid != caller.uid {
                return Err(ShortcutError::Security(format!(
                    "package {package_name} does not belong to uid {}",
                    caller.uid
                )));
            }
            if self.environment()?.is_ephemeral_app(package_name, user_id) {
                return Err(ShortcutError::Security(
                    "ephemeral apps cannot use ShortcutManager".into(),
                ));
            }
        }
        if !self.environment()?.is_user_unlocked(user_id)
            && !lock(&self.state).unlocked_users.contains(&user_id)
        {
            return Err(ShortcutError::UserLocked(user_id));
        }
        Ok(())
    }

    fn prepare_incoming_shortcut(
        &self,
        package_name: &str,
        user_id: u32,
        shortcut: &mut ShortcutInfo,
        now: i64,
    ) -> Result<(), ShortcutError> {
        if shortcut.id().is_empty() {
            return Err(ShortcutError::InvalidArgument(
                "shortcut id must not be empty".into(),
            ));
        }
        if shortcut.package_name() != package_name {
            return Err(ShortcutError::Security(
                "Shortcut package name mismatch".into(),
            ));
        }
        shortcut.fields_mut().user_id = user_id;
        if let Some(activity) = &shortcut.activity() {
            if activity.package_name != package_name
                || !self
                    .environment()?
                    .is_activity_enabled_exported(activity, user_id)
            {
                return Err(ShortcutError::InvalidArgument(
                    "shortcut activity must be an enabled publisher main activity".into(),
                ));
            }
        } else {
            shortcut.fields_mut().activity = self
                .environment()?
                .publisher_main_activity(package_name, user_id);
        }
        if let Some(icon) = &shortcut.icon() {
            if icon.kind == IconKind::Resource
                && icon
                    .resource_package
                    .as_deref()
                    .map_or(false, |owner| owner != package_name)
            {
                return Err(ShortcutError::InvalidArgument(
                    "shortcut icon resource must belong to publisher".into(),
                ));
            }
            match icon.kind {
                IconKind::Resource => shortcut.fields_mut().flags |= FLAG_HAS_ICON_RES,
                IconKind::Uri | IconKind::AdaptiveUri => {
                    shortcut.fields_mut().flags |= FLAG_HAS_ICON_URI;
                    shortcut.fields_mut().icon_uri = icon.uri.clone();
                    if icon.kind == IconKind::AdaptiveUri {
                        shortcut.fields_mut().flags |= FLAG_ADAPTIVE_BITMAP;
                    }
                }
                IconKind::Bitmap | IconKind::AdaptiveBitmap => {}
            }
        }
        shortcut.fields_mut().flags &=
            FLAG_LONG_LIVED | FLAG_HAS_ICON_RES | FLAG_HAS_ICON_URI | FLAG_ADAPTIVE_BITMAP;
        shortcut.fields_mut().last_changed_timestamp = now;
        shortcut.fields_mut().disabled_reason = DISABLED_REASON_NOT_DISABLED;
        shortcut.fields_mut().rank_changed = false;
        Ok(())
    }

    fn refresh_package_quota(
        &self,
        package: &mut ShortcutPackage,
        now: i64,
        _elapsed: i64,
        foreground: bool,
        last_foreground: i64,
        configuration: &ShortcutConfiguration,
    ) {
        if foreground
            || last_foreground > package.last_known_foreground_elapsed_time
            || now < package.last_reset_time
            || now
                >= package
                    .last_reset_time
                    .saturating_add(configuration.reset_interval_millis)
        {
            package.api_call_count = 0;
            package.last_reset_time = now;
            package.last_known_foreground_elapsed_time = last_foreground;
        }
    }

    fn enqueue_bitmap_save(
        self: &Arc<Self>,
        user_id: u32,
        package_name: &str,
        shortcut_id: &str,
        bytes: Vec<u8>,
    ) -> Result<(), ShortcutError> {
        let directory = self.paths.bitmap_directory(user_id, package_name);
        let base_name = self.boot.wall_time_millis().to_string();
        let saver = lock(&self.state).users[&user_id].fields().packages[package_name].fields().bitmap_saver.clone();
        let weak = Arc::downgrade(self);
        let package_name = package_name.to_owned();
        let shortcut_id = shortcut_id.to_owned();
        saver.execute(Box::new(move || {
            let path = write_bitmap(&directory, &base_name, &bytes).ok();
            let Some(authority) = weak.upgrade() else { return };
            {
                let mut state = lock(&authority.state);
                let Some(package) = state
                    .users
                    .get_mut(&user_id)
                    .and_then(|user| user.fields().packages.get(&package_name).cloned())
                else {
                    if let Some(path) = path {
                        let _ = fs::remove_file(path);
                    }
                    return;
                };
                let mut package = package.fields();
                let Some(shortcut) = package.shortcuts.get_mut(&shortcut_id) else { return; };
                if shortcut.flags() & FLAG_ICON_FILE_PENDING_SAVE == 0 {
                    if let Some(path) = path {
                        let _ = fs::remove_file(path);
                    }
                    return;
                }
                if let Some(path) = path {
                    shortcut.fields_mut().bitmap_path = Some(path.to_string_lossy().into_owned());
                    shortcut.fields_mut().flags &= !FLAG_ICON_FILE_PENDING_SAVE;
                } else {
                    shortcut.clear_icon();
                }
            }
            let _ = authority.schedule_package_save(user_id, &package_name);
        }))
    }

    fn schedule_package_save(&self, user_id: u32, package_name: &str) -> Result<(), ShortcutError> {
        let package = lock(&self.state).users.get(&user_id)
            .and_then(|user| user.fields().packages.get(package_name).cloned());
        let Some(package) = package else { return Ok(()); };
        self.boot.post_package_work(package.rooted()?, ShortcutPackageWork::Save, true, CALLBACK_DELAY_MILLIS)
    }

    fn schedule_launcher_save(
        &self,
        owner_user_id: u32,
        launcher_user_id: u32,
        package_name: &str,
    ) -> Result<(), ShortcutError> {
        let delay_millis = self.configuration().save_delay_millis;
        let runtime = lock(&self.runtime);
        runtime
            .as_ref()
            .ok_or_else(|| ShortcutError::IllegalState("Shortcut runtime missing".into()))?
            .schedule_launcher_save(owner_user_id, launcher_user_id, package_name, delay_millis)
    }

    fn schedule_user_save(&self, user_id: u32) -> Result<(), ShortcutError> {
        {
            let mut state = lock(&self.state);
            if !state.dirty_user_ids.contains(&(user_id as i32)) { state.dirty_user_ids.push(user_id as i32); }
        }
        let delay_millis = self.configuration().save_delay_millis;
        let owner = self.myself.upgrade().expect("same original Shortcut owner is live");
        self.boot.schedule_dirty_save(owner, delay_millis)
    }

    fn record_changes(
        &self,
        user_id: u32,
        package_name: &str,
        before:&ShortcutBefore,
        after: &ShortcutStringMap<ShortcutInfo>,
    ) -> Result<(), ShortcutError> {
        let app_search_removals = before
            .iter()
            .filter(|(id,(_,fields))| {
                fields.has_flags(FLAG_DYNAMIC|FLAG_MANIFEST)
                    && after
                        .get(*id)
                        .map_or(true, |replacement| !is_app_search_persisted(replacement))
            })
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        let mut retired=Vec::new();
        let mut state=lock(&self.state);
        let pending = state
            .pending_changes
            .entry((user_id, package_name.to_owned()))
            .or_default();
        for (id, shortcut) in after {
            if before.get(id).map(|(_,fields)|fields)!=Some(&*shortcut.fields()) {
                retired.extend(pending.removed.remove(id));
                retired.extend(pending.updated.insert(id.clone(),shortcut.clone()));
            }
        }
        for(id,(shortcut,_fields))in before{
            if !after.contains_key(id){
                retired.extend(pending.updated.remove(id));
                retired.extend(pending.removed.insert(id.clone(),shortcut.clone()));
            }
        }
        let changed = !pending.updated.is_empty() || !pending.removed.is_empty();
        drop(state);drop(retired);
        if !app_search_removals.is_empty() {
            let package_for_task = package_name.to_owned();
            let _ = self.schedule_app_search_operation(
                package_for_task.clone(),
                user_id,
                move |search| {
                    let _ = search.remove(&package_for_task, user_id, &app_search_removals);
                },
            );
        }
        if changed {
            let runtime = lock(&self.runtime);
            runtime
                .as_ref()
                .ok_or_else(|| ShortcutError::IllegalState("Shortcut runtime missing".into()))?
                .schedule_shortcut_callback(user_id, package_name, CALLBACK_DELAY_MILLIS)?;
        }
        Ok(())
    }

    pub(in crate::native_shortcut_state) fn dispatch_runtime(&self, event: RuntimeEvent) {
        let _owner = self.owner_lock.enter();
        if lock(&self.state).shutdown {
            return;
        }
        let result = match event {
            #[cfg(not(target_os = "android"))]
            RuntimeEvent::SaveDirty => self.save_dirty(),
            #[cfg(not(target_os = "android"))]
            RuntimeEvent::SavePackage(user_id, package_name) => {
                self.save_package(user_id, &package_name)
            }
            RuntimeEvent::SaveLauncher(owner_user, launcher_user, package_name) => {
                self.save_launcher(owner_user, launcher_user, &package_name)
            }
            RuntimeEvent::DispatchShortcutChange(user_id, package_name) => {
                self.dispatch_shortcut_change(user_id, &package_name);
                Ok(())
            }
            RuntimeEvent::UidStateChanged(uid, process_state) => {
                self.on_uid_state_changed(uid, process_state);
                Ok(())
            }
            RuntimeEvent::RoleChanged(user_id) => {
                self.on_default_launcher_changed(user_id)
            }
            RuntimeEvent::PackageEvent(kind, user_id, package_name, replacing) => match kind {
                PackageEventKind::Added | PackageEventKind::Changed => {
                    self.on_package_added_or_updated(user_id, &package_name, replacing)
                }
                PackageEventKind::Removed => {
                    self.on_package_removed(user_id, &package_name, replacing)
                }
                PackageEventKind::DataCleared => {
                    self.on_package_data_cleared(user_id, &package_name)
                }
                _ => Ok(()),
            },
            RuntimeEvent::LocaleChanged => self.on_locale_changed(),
        };
        if let Err(error) = result {
            lock(&self.state)
                .diagnostics
                .push(ShortcutStoreDiagnostic::NonFatalWrite {
                    path: self.paths.global_file(),
                    error: error.to_string(),
                });
        }
    }

    fn dispatch_shortcut_change(&self, user_id: u32, package_name: &str) {
        let pending = lock(&self.state)
            .pending_changes
            .remove(&(user_id, package_name.to_owned()));
        let Some(pending) = pending else { return };
        let updated = pending.updated.into_values().collect::<Vec<_>>();
        let removed = pending.removed.into_values().collect::<Vec<_>>();
        let observers = {
            let mut observers = lock(&self.observers);
            let upgraded = observers
                .iter()
                .filter_map(Weak::upgrade)
                .collect::<Vec<_>>();
            observers.retain(|observer| observer.strong_count() > 0);
            upgraded
        };
        for observer in observers {
            observer.shortcuts_changed(user_id, package_name, &updated, &removed);
        }
    }

    fn save_global(&self) -> Result<(), ShortcutError> {
        #[cfg(target_os = "android")]
        {
            let path = self.paths.global_file();
            let mut file = self.paths.stream_file(None)?;
            let mut output = None;
            let result = (|| {
                { let _monitor = self.owner_lock.enter();
                    output = Some(file.start_write().map_err(ShortcutError::Original)?); }
                self.paths.write_global_stream(output.as_mut().expect("original output assigned"),
                    || lock(&self.state).raw_last_reset_time)?;
                file.finish_write(output.as_ref()).map_err(ShortcutError::Original)
            })();
            let result = match result {
                Err(ShortcutError::Original(cause)) if native_throwable_sdk::has_catch_membership(&cause,
                    native_throwable_sdk::CatchMembership::IOException) => {
                    match self.boot.report_package_file_error("Failed to write to file ", &path, cause) {
                        Ok(()) => file.fail_write(output.as_ref()).map_err(ShortcutError::Original),
                        Err(cause) => Err(cause),
                    }
                },
                result => result,
            };
            crate::native_pm_resilient_file::finish_resource(result.map_err(ShortcutError::into_callback_failure), file.close())
                .map_err(ShortcutError::Original)
        }
        #[cfg(not(target_os = "android"))]
        {
        let raw = lock(&self.state).raw_last_reset_time;
        let diagnostics = self.paths.save_global(raw)?;
        lock(&self.state).diagnostics.extend(diagnostics);
        Ok(())
        }
    }

    fn save_dirty(&self) -> Result<(), ShortcutError> {
        let users = {
            let _owner = self.owner_lock.enter();
            std::mem::take(&mut lock(&self.state).dirty_user_ids)
        };
        for user_id in users.into_iter().rev() {
            if user_id == -10000 { self.save_global()?; }
            else { self.save_user(user_id as u32)?; }
        }
        Ok(())
    }

    /// Original final Runnable receiver, also used by synchronous stop/shutdown. Only the
    /// original catch(Exception) is handled; Native opaque failures are not invented IO errors.
    pub fn save_dirty_info(&self) -> Result<(), ShortcutError> {
        if lock(&self.state).shutdown { return Ok(()); }
        const TAG: u64 = 1 << 19;
        #[cfg(target_os = "android")]
        native_trace_client::trace_begin(TAG, Some("shortcutSaveDirtyInfo"));
        let result = match self.save_dirty() {
            Ok(()) => Ok(()),
            Err(error) => {
                let original = error.into_callback_failure();
                if native_throwable_sdk::is_exception(&original) {
                    self.boot.report_wtf("Exception in saveDirtyInfo", original)
                } else { Err(ShortcutError::Original(original)) }
            },
        };
        #[cfg(target_os = "android")]
        native_trace_client::trace_end(TAG); // Original finally, including Error/failed WTF.
        result
    }

    fn save_user(&self, user_id: u32) -> Result<(), ShortcutError> {
        // ShortcutUser.saveToXml owns a full split-item rewrite, not just the small user header.
        // Restore and legacy migration rely on this to publish every restored package/launcher.
        self.flush_user(user_id)
    }

    fn wait_item_bitmap_saves(&self, saver: &crate::native_shortcut_state::bitmap::BitmapSaver)
        -> Result<(), ShortcutError> {
        if !saver.wait_for_all_saves()? {
            lock(&self.state).diagnostics.push(ShortcutStoreDiagnostic::BitmapWaitTimedOut);
        }
        Ok(())
    }

    fn wait_user_bitmap_saves(&self, user_id: u32) -> Result<bool, ShortcutError> {
        let savers = {
            let state = lock(&self.state);
            match state.users.get(&user_id) {
                Some(user) => { let user = user.fields(); user.packages.values().map(|package| package.fields().bitmap_saver.clone())
                    .chain(user.launchers.values().map(|launcher| launcher.bitmap_saver.clone()))
                    .collect::<Vec<_>>() },
                None => Vec::new(),
            }
        };
        let mut completed = true;
        for saver in savers { completed &= saver.wait_for_all_saves()?; }
        Ok(completed)
    }

    #[cfg(not(target_os = "android"))]
    fn save_package(&self, user_id: u32, package_name: &str) -> Result<(), ShortcutError> {
        let saver = lock(&self.state).users.get(&user_id)
            .and_then(|user| user.fields().packages.get(package_name).cloned())
            .map(|package| package.fields().bitmap_saver.clone());
        if let Some(saver) = saver { self.wait_item_bitmap_saves(&saver)?; }
        let (user_loaded, package) = {
            let state = lock(&self.state);
            (
                state.users.contains_key(&user_id),
                state
                    .users
                    .get(&user_id)
                    .and_then(|user| user.fields().packages.get(package_name).cloned()),
            )
        };
        match package {
            Some(package) => {
                let package = package.fields().clone();
                self.paths.save_package(&package)?;
                self.protect_package_item(self.paths.package_file(user_id, package_name))?;
                self.cleanup_dangling_bitmaps(user_id, package_name, &package)?;
                let shortcuts = package
                    .shortcuts
                    .values()
                    .filter(|shortcut| is_app_search_persisted(shortcut))
                    .cloned()
                    .collect::<Vec<_>>();
                if !shortcuts.is_empty() {
                    let package_for_task = package_name.to_owned();
                    let _ = self.schedule_app_search_operation(
                        package_for_task,
                        user_id,
                        move |search| {
                            for shortcut in shortcuts {
                                let _ = search.put(&shortcut);
                            }
                        },
                    );
                }
                Ok(())
            }
            None if user_loaded => {
                self.paths.delete_package(user_id, package_name)?;
                let package_for_task = package_name.to_owned();
                let _ = self.schedule_app_search_operation(
                    package_for_task.clone(),
                    user_id,
                    move |search| {
                        let _ = search.remove_all(&package_for_task, user_id);
                    },
                );
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn schedule_app_search_operation<F>(
        &self,
        package_name: String,
        user_id: u32,
        operation: F,
    ) -> Result<(), ShortcutError>
    where
        F: FnOnce(Arc<dyn AppSearchShortcutStore>) + Send + 'static,
    {
        let Some(search) = self.app_search()?.map(Arc::clone) else { return Ok(()) };
        self.foreground_executor.as_ref().ok_or_else(|| ShortcutError::Dependency(
            "NativeBoundary: selected Shortcut AppSearch executor is not paired".into()))?.execute(Box::new(move || {
            if search
                .ensure_schema(&package_name, user_id, APP_SEARCH_SCHEMA_VERSION)
                .is_err()
            {
                return;
            }
            // AndroidFuture.thenAccept runs on the thread completing ShortcutUser's future,
            // which is FgThread. Individual AppSearch callbacks also use that executor.
            operation(search);
        }))
    }

    fn query_app_search_ids(
        &self,
        search: Arc<dyn AppSearchShortcutStore>,
        package_name: &str,
        user_id: u32,
        shortcut_ids: Vec<String>,
    ) -> Result<Vec<ShortcutInfo>, ShortcutError> {
        let package_name = package_name.to_owned();
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        self.foreground_executor.as_ref().ok_or_else(|| ShortcutError::Dependency(
            "NativeBoundary: selected Shortcut AppSearch executor is not paired".into()))?.execute(Box::new(move || {
            let result = search
                .ensure_schema(&package_name, user_id, APP_SEARCH_SCHEMA_VERSION)
                .and_then(|()| search.query_ids(&package_name, user_id, &shortcut_ids));
            let _ = sender.send(result);
        }))?;
        receiver.recv().map_err(|_| {
            ShortcutError::Dependency("android.fg AppSearch query was abandoned".into())
        })?
    }

    fn save_launcher(
        &self,
        owner_user_id: u32,
        launcher_user_id: u32,
        package_name: &str,
    ) -> Result<(), ShortcutError> {
        let (user_loaded, launcher) = {
            let state = lock(&self.state);
            (
                state.users.contains_key(&owner_user_id),
                state
                    .users
                    .get(&owner_user_id)
                    .and_then(|user| {
                        user.fields().launchers
                            .get(&(launcher_user_id, package_name.to_owned()))
                            .cloned()
                    }),
            )
        };
        match launcher {
            Some(launcher) => {
                { let _monitor = launcher.monitor.0.enter(); self.wait_item_bitmap_saves(&launcher.bitmap_saver)?; }
                let path = self.paths.launcher_file(owner_user_id, package_name, launcher_user_id);
                let _monitor = launcher.monitor.0.enter();
                #[cfg(target_os = "android")]
                { self.paths.save_launcher_reported(&path, &launcher,
                    &mut |prefix, path, cause| self.boot.report_package_file_error(prefix, path, cause),
                    &mut || self.boot.protect_package_file(&path)) }
                #[cfg(not(target_os = "android"))]
                {
                self.paths.save_launcher(&launcher)?;
                self.protect_package_item(self.paths.launcher_file(
                    owner_user_id,
                    package_name,
                    launcher_user_id,
                ))?;
                Ok(())
                }
            }
            None if user_loaded => {
                self.paths
                    .delete_launcher(owner_user_id, package_name, launcher_user_id)?;
                Ok(())
            }
            None => Ok(()),
        }
    }

    #[cfg(not(target_os = "android"))]
    fn flush_user(&self, user_id: u32) -> Result<(), ShortcutError> {
        let diagnostics = self.paths.save_user_header(user_id, || self.owner_lock.enter(), || {
            // Original saveUserInternalLocked evaluates getUserShortcutsLocked only
            // after startWrite/startDocument, not before opening the actual file.
            self.ensure_user_loaded(user_id)?;
            Ok(lock(&self.state).users[&user_id].fields().clone())
        }, &mut |user| {
            let root = self.paths.user_directory(user_id);
            // Original ignores both Boolean results and retains the directories.
            let _ = self.boot.delete_directory_contents(&root.join("packages"))?;
            let _ = self.boot.delete_directory_contents(&root.join("launchers"))?;
            // User.saveToXml is launchers first, then packages, in each original
            // occupied-array order. Every Package invokes its own actual override.
            for launcher in user.launchers.values() {
                { let _monitor = launcher.monitor.0.enter(); self.wait_item_bitmap_saves(&launcher.bitmap_saver)?; }
                self.save_launcher_original(launcher)?;
            }
            for package in user.packages.values() {
                { let _monitor = package.monitor().enter();
                    let saver = package.fields().bitmap_saver.clone();
                    self.wait_item_bitmap_saves(&saver)?; }
                self.dispatch_package_work(&package.rooted()?, ShortcutPackageWork::Save)?;
            }
            Ok(())
        })?;
        lock(&self.state).diagnostics.extend(diagnostics);
        // finishWrite is complete and the service monitor has been released.
        self.cleanup_user_bitmap_directories(user_id)?;
        self.ensure_user_loaded(user_id)?;
        let user = lock(&self.state).users[&user_id].fields().clone();
        self.boot.log_sharing_shortcut_stats(&user)?;
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn flush_user(&self, user_id: u32) -> Result<(), ShortcutError> {
        let path = self.paths.user_file(user_id);
        let mut file = self.paths.stream_file(Some(user_id))?;
        let mut output = None;
        let result = (|| {
            {
                let _monitor = self.owner_lock.enter();
                output = Some(file.start_write().map_err(ShortcutError::Original)?);
                self.paths.write_user_stream(output.as_mut().expect("original output assigned"), || {
                    self.ensure_user_loaded(user_id)?;
                    Ok(lock(&self.state).users[&user_id].fields().clone())
                }, &mut |user| {
                    let root = self.paths.user_directory(user_id);
                    let _ = self.boot.delete_directory_contents(&root.join("packages"))?;
                    let _ = self.boot.delete_directory_contents(&root.join("launchers"))?;
                    for launcher in user.launchers.values() {
                        { let _monitor = launcher.monitor.0.enter(); self.wait_item_bitmap_saves(&launcher.bitmap_saver)?; }
                        self.save_launcher_original(launcher)?;
                    }
                    for package in user.packages.values() {
                        { let _monitor = package.monitor().enter();
                            let saver = package.fields().bitmap_saver.clone();
                            self.wait_item_bitmap_saves(&saver)?; }
                        self.dispatch_package_work(&package.rooted()?, ShortcutPackageWork::Save)?;
                    }
                    Ok(())
                })?;
            }
            file.finish_write(output.as_ref()).map_err(ShortcutError::Original)?;
            self.cleanup_user_bitmap_directories(user_id)
        })();
        let result = match result {
            Err(ShortcutError::Original(cause)) if native_throwable_sdk::has_catch_membership(&cause,
                native_throwable_sdk::CatchMembership::IOException)
                || native_throwable_sdk::has_catch_membership(&cause,
                    native_throwable_sdk::CatchMembership::XmlPullParser) => {
                match self.boot.report_package_file_error("Failed to write to file ", &path, cause) {
                    Ok(()) => file.fail_write(output.as_ref()).map_err(ShortcutError::Original),
                    Err(cause) => Err(cause),
                }
            },
            result => result,
        };
        crate::native_pm_resilient_file::finish_resource(result.map_err(ShortcutError::into_callback_failure), file.close())
            .map_err(ShortcutError::Original)?;
        self.ensure_user_loaded(user_id)?;
        let user = lock(&self.state).users[&user_id].fields().clone();
        self.boot.log_sharing_shortcut_stats(&user)
    }

    #[cfg(not(target_os = "android"))]
    fn protect_package_item(&self, path: PathBuf) -> Result<(), ShortcutError> {
        let integrity = self.file_integrity.as_ref().ok_or_else(|| ShortcutError::Dependency(
            "NativeBoundary: selected Shortcut FileIntegrity write is not paired".into()))?;
        if let Err(error) = integrity.set_up_fsverity(&path) {
            lock(&self.state)
                .diagnostics
                .push(ShortcutStoreDiagnostic::NonFatalWrite { path, error });
        }
        Ok(())
    }

    #[cfg(not(target_os = "android"))]
    fn cleanup_dangling_bitmaps(
        &self,
        user_id: u32,
        package_name: &str,
        package: &ShortcutPackage,
    ) -> Result<(), ShortcutError> {
        let directory = self.paths.bitmap_directory(user_id, package_name);
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let used = package
            .shortcuts
            .values()
            .filter_map(|shortcut| shortcut.bitmap_path())
            .collect::<BTreeSet<_>>();
        for entry in entries.flatten() {
            let path = entry.path();
            if !used.contains(path.to_string_lossy().as_ref()) {
                let _ = fs::remove_file(path);
            }
        }
        Ok(())
    }

    fn update_times_and_schedule_reset(&self) -> Result<(), ShortcutError> {
        let now = self.boot.wall_time_millis();
        let configuration = self.configuration();
        let changed = {
            let mut state = lock(&self.state);
            let previous = state.raw_last_reset_time;
            let mut next = previous;
            if next == 0 { next = now; }
            else if now < next {
                // Original isClockValid is handled by the same constructor clock/source;
                // the callback logs before publishing the rewound value.
                drop(state);
                return self.update_rewound_time(previous, now);
            } else if next.wrapping_add(configuration.reset_interval_millis) <= now {
                let interval = configuration.reset_interval_millis;
                if interval == 0 { return Err(ShortcutError::Original(
                    native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec())))); }
                let offset = next.wrapping_rem(interval);
                next = now.wrapping_div(interval).wrapping_mul(interval).wrapping_add(offset);
            }
            state.raw_last_reset_time = next;
            previous != next
        };
        if changed { self.schedule_base_save()?; }
        Ok(())
    }

    fn schedule_base_save(&self) -> Result<(), ShortcutError> {
        {
            let mut state = lock(&self.state);
            if !state.dirty_user_ids.contains(&-10000) { state.dirty_user_ids.push(-10000); }
        }
        let owner = self.myself.upgrade().expect("same original Shortcut owner is live");
        self.boot.schedule_dirty_save(owner, self.configuration().save_delay_millis)
    }

    fn update_rewound_time(&self, previous: i64, now: i64) -> Result<(), ShortcutError> {
        if self.boot.clock_rewound(now)? {
            lock(&self.state).raw_last_reset_time = now;
            if previous != now { self.schedule_base_save()?; }
        }
        Ok(())
    }

    fn is_user_loaded_and_unlocked(&self, user_id: u32) -> Result<bool, ShortcutError> {
        let (loaded, unlocked) = { let state = lock(&self.state);
            (state.users.contains_key(&user_id), state.unlocked_users.contains(&user_id)) };
        Ok(loaded && (unlocked || self.environment()?.is_user_unlocked(user_id)))
    }

    fn attempt_restore_for_installed_packages(&self, user_id: u32) -> Result<(), ShortcutError> {
        let packages = lock(&self.state).users[&user_id].fields()
            .packages
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        for package in packages {
            self.attempt_restore_package(user_id, &package)?;
        }
        Ok(())
    }

    fn attempt_restore_package(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<(), ShortcutError> {
        let package = lock(&self.state).users.get(&user_id)
            .and_then(|user| user.fields().packages.get(package_name).cloned());
        let Some(package) = package else { return Ok(()); };
        // Original first branch precedes ANY installed/signing lookup.
        if !package.fields().package_info.shadow { return Ok(()); }
        if !self.boot.is_package_installed(package_name, user_id as i32)? { return Ok(()); }
        let stored = package.fields().package_info.clone();
        let reason = if stored.signatures.is_empty() {
            self.boot.report_wtf_message(&format!("Attempted to restore package {package_name}/u{user_id} but signatures not found in the restore data."))?;
            DISABLED_REASON_SIGNATURE_MISMATCH
        } else {
            let snapshot = self.boot.scan_package_info(package_name, user_id as i32, true)?
                .ok_or_else(|| ShortcutError::Original(native_throwable_sdk::null_pointer_failure()))?;
            restore_block_reason(&stored, &snapshot, false)
        };
        {
            let _monitor = package.monitor().enter();
            let mut fields = package.fields();
            for shortcut in fields.shortcuts.values_mut().rev() {
                if reason == DISABLED_REASON_NOT_DISABLED && !shortcut.has_flags(FLAG_SHADOW)
                    && shortcut.disabled_reason() == reason { continue; }
                shortcut.fields_mut().flags &= !FLAG_SHADOW;
                shortcut.fields_mut().disabled_reason = reason;
                if reason != DISABLED_REASON_NOT_DISABLED { shortcut.fields_mut().flags |= FLAG_DISABLED; }
            }
        }
        {
            let parent = package.rooted()?.user();
            refresh_pinned_flags(&mut parent.fields(), package_name);
        }
        package.fields().package_info.shadow = false;
        self.schedule_package_save(user_id, package_name)
    }

    pub fn is_request_pin_item_supported(&self, user_id: u32, request_type: i32) -> Result<bool, ShortcutError> {
        let _owner = self.owner_lock.enter();
        if request_type != REQUEST_TYPE_SHORTCUT && request_type != REQUEST_TYPE_APP_WIDGET {
            return Ok(false);
        }
        let launcher_user_id = self.environment()?.parent_or_self_user_id(user_id);
        let Some(launcher) = self.environment()?.default_launcher(launcher_user_id) else {
            return Ok(false);
        };
        Ok(self.environment()?
            .pin_confirmation_activity(&launcher, launcher_user_id, request_type)
            .is_some())
    }

    pub fn request_pin(
        self: &Arc<Self>,
        caller: CallerIdentity,
        request: PinRequest,
        result_callback: Option<Arc<dyn PinResultCallback>>,
    ) -> Result<bool, ShortcutError> {
        let _owner = self.owner_lock.enter();
        match self.prepare_pin_request(caller, request, result_callback)? {
            PreparedPinRequest::Unavailable => Ok(false),
            PreparedPinRequest::Confirmation(confirmation) => {
                self.environment()?.send_pin_confirmation(confirmation)
            }
        }
    }

    pub fn create_pin_result_request(
        self: &Arc<Self>,
        caller: CallerIdentity,
        request: PinRequest,
    ) -> Result<Option<Arc<PinRequestState>>, ShortcutError> {
        let _owner = self.owner_lock.enter();
        match self.prepare_pin_request(caller, request, None)? {
            PreparedPinRequest::Unavailable => Ok(None),
            PreparedPinRequest::Confirmation(confirmation) => Ok(Some(confirmation.request)),
        }
    }

    pub fn prepare_pin_request(
        self: &Arc<Self>,
        caller: CallerIdentity,
        mut request: PinRequest,
        mut result_callback: Option<Arc<dyn PinResultCallback>>,
    ) -> Result<PreparedPinRequest, ShortcutError> {
        let _owner = self.owner_lock.enter();
        self.verify_publisher(caller, &request.package_name, request.user_id)?;
        let process_state = lock(&self.state)
            .uid_process_states
            .get(&caller.uid)
            .copied();
        let process_state = match process_state { Some(state) => state,
            None => self.environment()?.uid_process_state(caller.uid) };
        if process_state > PROCESS_STATE_BOUND_FOREGROUND_SERVICE {
            return Err(ShortcutError::IllegalState(
                "requestPinItem requires a foreground caller".into(),
            ));
        }
        let launcher_user_id = self.environment()?.parent_or_self_user_id(request.user_id);
        if !self.environment()?.is_user_unlocked(request.user_id)
            || !self.environment()?.is_user_unlocked(launcher_user_id)
        {
            return Err(ShortcutError::IllegalState(
                "publisher and launcher users must both be unlocked".into(),
            ));
        }
        let Some(launcher_package) = self.environment()?.default_launcher(launcher_user_id) else {
            return Ok(PreparedPinRequest::Unavailable);
        };
        let Some(confirmation_activity) = self.environment()?.pin_confirmation_activity(
            &launcher_package,
            launcher_user_id,
            request.request_type,
        ) else {
            return Ok(PreparedPinRequest::Unavailable);
        };
        let Some(launcher_uid) = self
            .environment()?
            .package_uid(&launcher_package, launcher_user_id)
        else {
            return Ok(PreparedPinRequest::Unavailable);
        };

        self.ensure_user_loaded(request.user_id)?;
        let mut request_for_launcher = request.clone();
        if request.request_type == REQUEST_TYPE_SHORTCUT {
            let shortcut = request.shortcut.as_mut().ok_or_else(|| {
                ShortcutError::InvalidArgument("shortcut pin request is empty".into())
            })?;
            self.prepare_incoming_shortcut(
                &request.package_name,
                request.user_id,
                shortcut,
                self.boot.wall_time_millis(),
            )?;
            let mut state = lock(&self.state);
            self.ensure_package_in_state(
                &mut state,
                request.user_id,
                &request.package_name,
                self.boot.wall_time_millis(),
            )?;
            let existing = state.users[&request.user_id].fields()
                .packages
                .get(&request.package_name)
                .and_then(|package| package.fields().shortcuts.get(&shortcut.id()).cloned());
            if let Some(existing) = existing.as_ref() {
                if !existing.is_enabled() {
                    return Err(ShortcutError::IllegalState(
                        "cannot pin a disabled shortcut".into(),
                    ));
                }
            } else {
                validate_complete_shortcut(shortcut)?;
                shortcut.fields_mut().flags &= FLAG_LONG_LIVED
                    | FLAG_HAS_ICON_RES
                    | FLAG_HAS_ICON_FILE
                    | FLAG_HAS_ICON_URI
                    | FLAG_ADAPTIVE_BITMAP
                    | FLAG_ICON_FILE_PENDING_SAVE;
            }
            let already_pinned = state.users[&request.user_id].fields()
                .launchers
                .get(&(launcher_user_id, launcher_package.clone()))
                .and_then(|launcher| {
                    launcher
                        .pinned_shortcuts
                        .get(&(request.user_id, request.package_name.clone()))
                })
                .map_or(false, |ids| ids.contains(&shortcut.id()));
            drop(state);
            let shortcut_for_launcher = if let Some(existing) = existing {
                let mut projected=existing.clone_filtered(CLONE_REMOVE_FOR_LAUNCHER)?;
                if !already_pinned {
                    projected.fields_mut().flags &= !FLAG_PINNED;
                }
                projected
            } else {
                shortcut.clone_filtered(CLONE_REMOVE_FOR_LAUNCHER_APPROVAL)?
            };
            request_for_launcher.shortcut = Some(shortcut_for_launcher);
            if already_pinned {
                if let Some(callback) = result_callback.take() {
                    let _ = callback.on_pin_result(true);
                }
            }
        } else if request.request_type != REQUEST_TYPE_APP_WIDGET {
            return Err(ShortcutError::InvalidArgument(format!(
                "invalid pin request type {}",
                request.request_type
            )));
        }

        let state = PinRequestState::new(
            self,
            request_for_launcher,
            request,
            launcher_uid,
            launcher_package.clone(),
            launcher_user_id,
            result_callback,
        );
        Ok(PreparedPinRequest::Confirmation(PinConfirmation {
            launcher_package,
            launcher_user_id,
            confirmation_activity,
            request: state,
        }))
    }

    pub(in crate::native_shortcut_state) fn accept_prepared_pin(
        &self,
        caller: CallerIdentity,
        launcher_package: &str,
        launcher_user_id: u32,
        request: &PinRequest,
        options: Option<&IntentSpec>,
    ) -> Result<bool, ShortcutError> {
        let _owner = self.owner_lock.enter();
        if request.request_type == REQUEST_TYPE_APP_WIDGET {
            return self.environment()?.accept_app_widget_pin(
                caller.uid,
                launcher_package,
                launcher_user_id,
                request,
                options,
            );
        }
        if !self.environment()?.is_user_unlocked(request.user_id)
            || !self.environment()?.is_user_unlocked(launcher_user_id)
        {
            return Ok(false);
        }
        let requested = request.shortcut.as_ref().ok_or_else(|| {
            ShortcutError::InvalidArgument("shortcut pin request is empty".into())
        })?;
        self.ensure_user_loaded(request.user_id)?;
        let (before, after) = {
            let mut state = lock(&self.state);
            self.ensure_package_in_state(
                &mut state,
                request.user_id,
                &request.package_name,
                self.boot.wall_time_millis(),
            )?;
            let user = state
                .users
                .get_mut(&request.user_id)
                .expect("user loaded above");
            let mut user = user.fields();
            let package = user
                .packages
                .get_mut(&request.package_name)
                .expect("package inserted above");
            let mut package = package.fields();
            let before=snapshot_shortcuts(&package.shortcuts);
            let newly_created = !package.shortcuts.contains_key(&requested.id());
            if newly_created {
                let mut temporary = requested.clone();
                temporary.fields_mut().flags |= FLAG_DYNAMIC;
                temporary.fields_mut().last_changed_timestamp = self.boot.wall_time_millis();
                package.shortcuts.insert(temporary.id(), temporary);
            } else if !package.shortcuts[&requested.id()].is_enabled() {
                return Err(ShortcutError::IllegalState(
                    "cannot pin a disabled shortcut".into(),
                ));
            }
            drop(package);
            let launcher_key = (launcher_user_id, launcher_package.to_owned());
            user.launchers
                .entry(launcher_key)
                .or_insert_with(|| {
                    ShortcutLauncher::new(
                        launcher_package.to_owned(),
                        launcher_user_id,
                        request.user_id,
                    )
                })
                .pinned_shortcuts
                .entry((request.user_id, request.package_name.clone()))
                .or_default()
                .insert(requested.id());
            refresh_pinned_flags(&mut user, &request.package_name);
            if newly_created {
                if let Some(package) = user.packages.get(&request.package_name) {
                    if let Some(shortcut) = package.fields().shortcuts.get_mut(&requested.id()) {
                        shortcut.fields_mut().flags &= !FLAG_DYNAMIC;
                    }
                }
            }
            let after = user.packages[&request.package_name].fields().shortcuts.clone();
            (before, after)
        };
        self.record_changes(request.user_id, &request.package_name, &before, &after)?;
        self.schedule_package_save(request.user_id, &request.package_name)?;
        self.schedule_launcher_save(request.user_id, launcher_user_id, launcher_package)?;
        Ok(true)
    }
}

pub struct ShortcutRuntimeHandle<'a> {
    authority: &'a ShortcutAuthority,
}

impl ShortcutRuntimeHandle<'_> {
    pub fn post_uid_state(&self, uid: u32, process_state: i32) -> Result<(), ShortcutError> {
        lock(&self.authority.runtime)
            .as_ref()
            .expect("runtime checked")
            .post_uid_state(uid, process_state)
    }

    pub fn post_role_changed(&self, user_id: u32) -> Result<(), ShortcutError> {
        lock(&self.authority.runtime)
            .as_ref()
            .expect("runtime checked")
            .post_role_changed(user_id)
    }

    pub fn post_package_event(
        &self,
        kind: PackageEventKind,
        user_id: u32,
        package_name: &str,
        replacing: bool,
    ) -> Result<(), ShortcutError> {
        lock(&self.authority.runtime)
            .as_ref()
            .expect("runtime checked")
            .post_package_event(kind, user_id, package_name, replacing)
    }

    pub fn post_locale_changed(&self) -> Result<(), ShortcutError> {
        lock(&self.authority.runtime)
            .as_ref()
            .expect("runtime checked")
            .post_locale_changed()
    }
}

// A native change-comparison loan: fields are a read-only value observation,
// while callbacks/removal retain the SAME original ShortcutInfo allocation.
type ShortcutBefore=ShortcutStringMap<(ShortcutInfo,ShortcutFields)>;
fn snapshot_shortcuts(values:&ShortcutStringMap<ShortcutInfo>)->ShortcutBefore{
    values.iter().map(|(id,shortcut)|(id.clone(),(shortcut.clone(),shortcut.fields().clone()))).collect()
}
fn shortcuts_changed(before:&ShortcutBefore,after:&ShortcutStringMap<ShortcutInfo>)->bool{
    before.len()!=after.len()||after.iter().any(|(id,shortcut)|
        before.get(id).map(|(_,fields)|fields)!=Some(&*shortcut.fields()))
}

fn uses_quota(kind: &PublisherMutationKind) -> bool {
    matches!(
        kind,
        PublisherMutationKind::SetDynamic
            | PublisherMutationKind::AddDynamic
            | PublisherMutationKind::Update
            | PublisherMutationKind::PushDynamic
    )
}

fn is_app_search_persisted(shortcut: &ShortcutInfo) -> bool {
    shortcut.flags() & (FLAG_DYNAMIC | FLAG_MANIFEST) != 0
}

fn apply_mutation(
    package_object: &ShortcutPackageObject,
    mutation: &PublisherMutation,
    now: i64,
    config: &ShortcutConfiguration,
) -> Result<(), ShortcutError> {
    let duplicate_count = mutation
        .shortcuts
        .iter()
        .map(|shortcut|shortcut.id())
        .collect::<BTreeSet<_>>()
        .len();
    if duplicate_count != mutation.shortcuts.len() {
        return Err(ShortcutError::InvalidArgument(
            "duplicate shortcut IDs".into(),
        ));
    }
    match mutation.kind {
        PublisherMutationKind::SetDynamic => {
            let mut fields=package_object.fields();
            let package=&mut *fields;
            for shortcut in &mutation.shortcuts {
                validate_complete_shortcut(shortcut)?;
                reject_immutable_replacement(package, shortcut)?;
            }
            for shortcut in package.shortcuts.values_mut() {
                shortcut.fields_mut().flags &= !FLAG_DYNAMIC;
            }
            for shortcut in &mutation.shortcuts {
                let old = package.shortcuts.get(&shortcut.id()).cloned();
                let mut replacement = shortcut.clone();
                replacement.fields_mut().flags |= FLAG_DYNAMIC;
                preserve_retained_flags(&mut replacement, old.as_ref());
                package
                    .shortcuts
                    .insert(replacement.id(), replacement);
            }
            remove_orphans(package);
        }
        PublisherMutationKind::AddDynamic => {
            let mut fields=package_object.fields();
            let package=&mut *fields;
            for shortcut in &mutation.shortcuts {
                validate_complete_shortcut(shortcut)?;
                reject_immutable_replacement(package, shortcut)?;
                let old = package.shortcuts.get(&shortcut.id()).cloned();
                let mut replacement = shortcut.clone();
                replacement.fields_mut().flags |= FLAG_DYNAMIC;
                preserve_retained_flags(&mut replacement, old.as_ref());
                package
                    .shortcuts
                    .insert(replacement.id(), replacement);
            }
        }
        PublisherMutationKind::Update => {
            for update in &mutation.shortcuts {
                let existing={let fields=package_object.fields();fields.shortcuts.get(&update.id()).cloned()};
                let Some(mut existing) = existing else {
                    continue;
                };
                if existing.is_immutable() {
                    return Err(ShortcutError::InvalidArgument(format!(
                        "manifest shortcut {} is immutable",
                        update.id()
                    )));
                }
                apply_update(&mut existing,update,now)?;
            }
        }
        PublisherMutationKind::PushDynamic => {
            let mut fields=package_object.fields();
            let package=&mut *fields;
            if mutation.shortcuts.len() != 1 {
                return Err(ShortcutError::InvalidArgument(
                    "pushDynamicShortcut requires exactly one shortcut".into(),
                ));
            }
            let shortcut = &mutation.shortcuts[0];
            validate_complete_shortcut(shortcut)?;
            reject_immutable_replacement(package, shortcut)?;
            let activity = shortcut.activity();
            let dynamic_for_activity = package
                .shortcuts
                .values()
                .filter(|candidate| {
                    candidate.has_flags(FLAG_DYNAMIC) && candidate.activity() == activity
                })
                .count() as u32;
            if dynamic_for_activity >= config.max_shortcuts_per_activity
                && !package
                    .shortcuts
                    .get(&shortcut.id())
                    .map_or(false, |value| value.has_flags(FLAG_DYNAMIC))
            {
                let victim = package
                    .shortcuts
                    .values()
                    .filter(|candidate| {
                        candidate.has_flags(FLAG_DYNAMIC)
                            && candidate.activity() == activity
                            && !candidate.is_immutable()
                    })
                    .max_by_key(|candidate| (candidate.rank(), candidate.last_changed_timestamp()))
                    .map(|candidate| candidate.id());
                if let Some(victim) = victim {
                    if let Some(victim) = package.shortcuts.get_mut(&victim) {
                        victim.fields_mut().flags &= !FLAG_DYNAMIC;
                    }
                    remove_orphans(package);
                }
            }
            let old = package.shortcuts.get(&shortcut.id()).cloned();
            let mut replacement = shortcut.clone();
            replacement.fields_mut().flags |= FLAG_DYNAMIC;
            preserve_retained_flags(&mut replacement, old.as_ref());
            package
                .shortcuts
                .insert(replacement.id(), replacement);
        }
        PublisherMutationKind::RemoveDynamic => {
            let mut fields=package_object.fields();
            let package=&mut *fields;
            for id in &mutation.shortcut_ids {
                if let Some(shortcut) = package.shortcuts.get_mut(id) {
                    if shortcut.is_immutable() {
                        return Err(ShortcutError::InvalidArgument(format!(
                            "manifest shortcut {id} is immutable"
                        )));
                    }
                    shortcut.fields_mut().flags &= !FLAG_DYNAMIC;
                    shortcut.fields_mut().last_changed_timestamp = now;
                }
            }
            remove_orphans(package);
        }
        PublisherMutationKind::RemoveAllDynamic => {
            let mut fields=package_object.fields();
            let package=&mut *fields;
            if package
                .shortcuts
                .values()
                .any(|shortcut| shortcut.has_flags(FLAG_DYNAMIC) && shortcut.is_immutable())
            {
                return Err(ShortcutError::InvalidArgument(
                    "manifest shortcuts are immutable".into(),
                ));
            }
            for shortcut in package.shortcuts.values_mut() {
                if shortcut.has_flags(FLAG_DYNAMIC) {
                    shortcut.fields_mut().flags &= !FLAG_DYNAMIC;
                    shortcut.fields_mut().last_changed_timestamp = now;
                }
            }
            remove_orphans(package);
        }
        PublisherMutationKind::Disable => {
            let mut fields=package_object.fields();
            let package=&mut *fields;
            for id in &mutation.shortcut_ids {
                if let Some(shortcut) = package.shortcuts.get_mut(id) {
                    if shortcut.is_immutable() {
                        return Err(ShortcutError::InvalidArgument(format!(
                            "manifest shortcut {id} is immutable"
                        )));
                    }
                    shortcut.fields_mut().flags &= !FLAG_DYNAMIC;
                    shortcut.fields_mut().flags |= FLAG_DISABLED;
                    shortcut.fields_mut().disabled_reason = DISABLED_REASON_BY_APP;
                    shortcut.fields_mut().disabled_message = mutation.disabled_message.clone();
                    shortcut.fields_mut().disabled_message_resource_id = mutation.disabled_message_resource_id;
                    shortcut.fields_mut().last_changed_timestamp = now;
                }
            }
            remove_orphans(package);
        }
        PublisherMutationKind::Enable => {
            let mut fields=package_object.fields();
            let package=&mut *fields;
            for id in &mutation.shortcut_ids {
                if let Some(shortcut) = package.shortcuts.get_mut(id) {
                    if shortcut.is_immutable() {
                        return Err(ShortcutError::InvalidArgument(format!(
                            "manifest shortcut {id} is immutable"
                        )));
                    }
                    shortcut.fields_mut().flags &= !FLAG_DISABLED;
                    shortcut.fields_mut().disabled_reason = DISABLED_REASON_NOT_DISABLED;
                    shortcut.fields_mut().disabled_message = None;
                    shortcut.fields_mut().disabled_message_resource_id = 0;
                    shortcut.fields_mut().last_changed_timestamp = now;
                }
            }
        }
        PublisherMutationKind::RemoveLongLived => {
            let mut fields=package_object.fields();
            let package=&mut *fields;
            for id in &mutation.shortcut_ids {
                if let Some(shortcut) = package.shortcuts.get_mut(id) {
                    if shortcut.is_immutable() {
                        return Err(ShortcutError::InvalidArgument(format!(
                            "manifest shortcut {id} is immutable"
                        )));
                    }
                    shortcut.fields_mut().flags &= !(FLAG_LONG_LIVED | FLAG_CACHED_ALL);
                    shortcut.fields_mut().last_changed_timestamp = now;
                }
            }
            remove_orphans(package);
        }
    }
    Ok(())
}

fn validate_complete_shortcut(shortcut: &ShortcutInfo) -> Result<(), ShortcutError> {
    if shortcut.short_label()
        .as_deref()
        .unwrap_or_default()
        .is_empty()
        && shortcut.short_label_resource_id() == 0
    {
        return Err(ShortcutError::InvalidArgument(
            "shortcut must have a short label".into(),
        ));
    }
    if shortcut.intents().is_empty() {
        return Err(ShortcutError::InvalidArgument(
            "shortcut must have at least one intent".into(),
        ));
    }
    for intent in &shortcut.intents() {
        if !intent_has_action(intent)? {
            return Err(ShortcutError::InvalidArgument(
                "shortcut intent action must not be empty".into(),
            ));
        }
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn intent_has_action(intent: &crate::native_shortcut_state::ShortcutIntent) -> Result<bool, ShortcutError> { Ok(intent.has_action()) }
#[cfg(not(target_os = "android"))]
fn intent_has_action(intent: &crate::native_shortcut_state::ShortcutIntent) -> Result<bool, ShortcutError> {
    Ok(!intent.action.as_deref().unwrap_or_default().is_empty())
}

fn reject_immutable_replacement(
    package: &ShortcutPackage,
    shortcut: &ShortcutInfo,
) -> Result<(), ShortcutError> {
    if package
        .shortcuts
        .get(&shortcut.id())
        .map_or(false, ShortcutInfo::is_immutable)
    {
        Err(ShortcutError::InvalidArgument(format!(
            "manifest shortcut {} is immutable",
            shortcut.id()
        )))
    } else {
        Ok(())
    }
}

fn preserve_retained_flags(replacement: &mut ShortcutInfo, old: Option<&ShortcutInfo>) {
    let Some(old) = old else { return };
    replacement.fields_mut().flags |= old.flags() & (FLAG_PINNED | FLAG_CACHED_ALL);
    if replacement.bitmap_path().is_none() && replacement.icon().is_none() {
        replacement.fields_mut().bitmap_path = old.bitmap_path();
        replacement.fields_mut().icon_resource_name = old.icon_resource_name();
        replacement.fields_mut().icon_uri = old.icon_uri();
        replacement.fields_mut().flags |= old.flags()
            & (FLAG_HAS_ICON_RES
                | FLAG_HAS_ICON_FILE
                | FLAG_HAS_ICON_URI
                | FLAG_ADAPTIVE_BITMAP
                | FLAG_ICON_FILE_PENDING_SAVE);
    }
}

fn apply_update(existing:&mut ShortcutInfo,update:&ShortcutInfo,now:i64)->Result<(),ShortcutError>{
    if update.activity().is_some() {
        existing.fields_mut().activity = update.activity();
    }
    if update.short_label().is_some() || update.short_label_resource_id() != 0 {
        existing.fields_mut().short_label = update.short_label();
        existing.fields_mut().short_label_resource_id = update.short_label_resource_id();
        existing.fields_mut().short_label_resource_name = update.short_label_resource_name();
    }
    if update.long_label().is_some() || update.long_label_resource_id() != 0 {
        existing.fields_mut().long_label = update.long_label();
        existing.fields_mut().long_label_resource_id = update.long_label_resource_id();
        existing.fields_mut().long_label_resource_name = update.long_label_resource_name();
    }
    if update.disabled_message().is_some() || update.disabled_message_resource_id() != 0 {
        existing.fields_mut().disabled_message = update.disabled_message();
        existing.fields_mut().disabled_message_resource_id = update.disabled_message_resource_id();
        existing.fields_mut().disabled_message_resource_name = update.disabled_message_resource_name();
    }
    if !update.categories().is_empty() {
        existing.fields_mut().categories = update.categories();
    }
    if !update.intents().is_empty(){
        #[cfg(target_os="android")]
        let copied=update.intents().iter().map(crate::native_shortcut_state::ShortcutIntent::copy_original).collect::<Result<Vec<_>,_>>()?;
        #[cfg(not(target_os="android"))]
        let copied=update.intents();
        existing.replace_intents(copied);
    }
    if !update.extras().is_empty() {
        existing.fields_mut().extras = update.extras();
    }
    if update.icon().is_some()
        || update.flags() & (FLAG_HAS_ICON_FILE | FLAG_HAS_ICON_RES | FLAG_HAS_ICON_URI) != 0
    {
        existing.clear_icon();
        existing.fields_mut().icon = update.icon();
        existing.fields_mut().bitmap_path = update.bitmap_path();
        existing.fields_mut().icon_resource_name = update.icon_resource_name();
        existing.fields_mut().icon_uri = update.icon_uri();
        existing.fields_mut().flags |= update.flags()
            & (FLAG_HAS_ICON_FILE
                | FLAG_HAS_ICON_RES
                | FLAG_HAS_ICON_URI
                | FLAG_ADAPTIVE_BITMAP
                | FLAG_ICON_FILE_PENDING_SAVE);
    }
    existing.fields_mut().rank = update.rank();
    existing.fields_mut().rank_changed = true;
    existing.fields_mut().locus_id = update.locus_id()
        .or_else(|| existing.locus_id());
    if update.starting_theme_resource_name()
        .as_ref()
        .map_or(false, |theme| !theme.is_empty())
    {
        existing.fields_mut().starting_theme_resource_name = update.starting_theme_resource_name();
    }
    if !update.persons().is_empty() {
        existing.fields_mut().persons = update.persons();
    }
    if !update.capability_bindings().is_empty() {
        existing.fields_mut().capability_bindings = update.capability_bindings();
    }
    existing.fields_mut().flags |= update.flags() & FLAG_LONG_LIVED;
    existing.fields_mut().last_changed_timestamp = now;
    Ok(())
}

fn verify_capacity(
    package: &ShortcutPackage,
    config: &ShortcutConfiguration,
) -> Result<(), ShortcutError> {
    let live_count = package
        .shortcuts
        .values()
        .filter(|shortcut| shortcut.is_alive())
        .count() as u32;
    if live_count > config.max_shortcuts_per_app {
        return Err(ShortcutError::InvalidArgument(format!(
            "package has {live_count} shortcuts, maximum is {}",
            config.max_shortcuts_per_app
        )));
    }
    let mut by_activity = BTreeMap::<Option<ComponentName>, u32>::new();
    for shortcut in package
        .shortcuts
        .values()
        .filter(|shortcut| shortcut.has_flags(FLAG_DYNAMIC | FLAG_MANIFEST))
    {
        *by_activity.entry(shortcut.activity()).or_default() += 1;
    }
    if let Some((_, count)) = by_activity
        .into_iter()
        .find(|(_, count)| *count > config.max_shortcuts_per_activity)
    {
        return Err(ShortcutError::InvalidArgument(format!(
            "activity has {count} shortcuts, maximum is {}",
            config.max_shortcuts_per_activity
        )));
    }
    Ok(())
}

fn normalize_ranks(package: &mut ShortcutPackage) {
    let mut activities = package
        .shortcuts
        .values()
        .filter(|shortcut| shortcut.has_flags(FLAG_DYNAMIC))
        .filter_map(|shortcut| shortcut.activity())
        .collect::<BTreeSet<_>>();
    for activity in std::mem::take(&mut activities) {
        let mut ids = package
            .shortcuts
            .values()
            .filter(|shortcut| {
                shortcut.has_flags(FLAG_DYNAMIC) && shortcut.activity().as_ref() == Some(&activity)
            })
            .map(|shortcut| (shortcut.rank(), shortcut.implicit_rank(), shortcut.id()))
            .collect::<Vec<_>>();
        ids.sort();
        for (rank, (_, _, id)) in ids.into_iter().enumerate() {
            if let Some(shortcut) = package.shortcuts.get_mut(&id) {
                shortcut.fields_mut().rank = rank as u32;
                shortcut.fields_mut().rank_changed = false;
            }
        }
    }
}

fn remove_orphans(package: &mut ShortcutPackage) {
    package.shortcuts.retain(|_, shortcut| shortcut.is_alive());
}

fn refresh_pinned_flags(user: &mut ShortcutUser, package_name: &str) {
    let pinned = user
        .launchers
        .values()
        .filter_map(|launcher| {
            launcher
                .pinned_shortcuts
                .get(&(user.user_id, package_name.to_owned()))
        })
        .flatten()
        .cloned()
        .collect::<BTreeSet<_>>();
    if let Some(package) = user.packages.get_mut(package_name) {
        let mut package = package.fields();
        for shortcut in package.shortcuts.values_mut() {
            if pinned.contains(&shortcut.id()) {
                shortcut.fields_mut().flags |= FLAG_PINNED;
            } else {
                shortcut.fields_mut().flags &= !FLAG_PINNED;
            }
        }
        remove_orphans(&mut package);
    }
}

fn merge_manifest(
    package: &mut ShortcutPackage,
    manifest_shortcuts: Vec<ShortcutInfo>,
    share_targets: Vec<ShareTarget>,
) {
    let new_ids = manifest_shortcuts
        .iter()
        .map(|shortcut| shortcut.id())
        .collect::<BTreeSet<_>>();
    for shortcut in package.shortcuts.values_mut() {
        if shortcut.has_flags(FLAG_MANIFEST) && !new_ids.contains(&shortcut.id()) {
            shortcut.fields_mut().flags &= !(FLAG_MANIFEST | FLAG_IMMUTABLE);
            shortcut.fields_mut().flags |= FLAG_DISABLED;
            shortcut.fields_mut().disabled_reason = DISABLED_REASON_APP_CHANGED;
        }
    }
    for mut shortcut in manifest_shortcuts {
        let retained = package
            .shortcuts
            .get(&shortcut.id())
            .map(|old| old.flags() & (FLAG_PINNED | FLAG_CACHED_ALL))
            .unwrap_or(0);
        shortcut.fields_mut().flags |= FLAG_MANIFEST | FLAG_IMMUTABLE | retained;
        package.shortcuts.insert(shortcut.id(), shortcut);
    }
    package.share_targets = share_targets;
    remove_orphans(package);
}

fn merge_restored_user(current: &mut ShortcutUser, restored: ShortcutUser) {
    for (name, restored_package) in restored.packages {
        let package = current
            .packages
            .entry(name)
            .or_insert_with(|| restored_package.clone());
        if package.fields().package_info.shadow {
            *package = restored_package;
            continue;
        }
        let restored_shortcuts = restored_package.fields().shortcuts.clone();
        let mut package = package.fields();
        for (id, mut shortcut) in restored_shortcuts {
            shortcut.fields_mut().flags |= FLAG_SHADOW;
            package.shortcuts.entry(id).or_insert(shortcut);
        }
    }
    for (key, restored_launcher) in restored.launchers {
        let launcher = current
            .launchers
            .entry(key)
            .or_insert_with(|| restored_launcher.clone());
        for (target, ids) in restored_launcher.pinned_shortcuts {
            launcher
                .pinned_shortcuts
                .entry(target)
                .or_default()
                .extend(ids);
        }
    }
}

fn restore_block_reason(
    restored: &ShortcutPackageInfo,
    current: &PackageSnapshot,
    any_version: bool,
) -> i32 {
    if restored.signatures.is_empty() || restored.signatures != current.signatures {
        DISABLED_REASON_SIGNATURE_MISMATCH
    } else if !current.backup_allowed || !restored.backup_allowed {
        DISABLED_REASON_BACKUP_NOT_SUPPORTED
    } else if !any_version && current.version_code < restored.version_code {
        DISABLED_REASON_VERSION_LOWER
    } else {
        DISABLED_REASON_NOT_DISABLED
    }
}

fn matches_query(
    shortcut: &ShortcutInfo,
    query: &ShortcutQuery,
    own_pins: Option<&BTreeSet<String>>,
    all_pinned: bool,
) -> bool {
    if shortcut.last_changed_timestamp() < query.changed_since {
        return false;
    }
    if !query.shortcut_ids.is_empty() && !query.shortcut_ids.contains(&shortcut.id()) {
        return false;
    }
    if !query.locus_ids.is_empty()
        && shortcut.locus_id()
            .as_ref()
            .map_or(true, |locus| !query.locus_ids.contains(locus))
    {
        return false;
    }
    if let Some(activity) = query.activity.as_ref() {
        if shortcut.activity()
            .as_ref()
            .map_or(false, |actual| actual != activity)
        {
            return false;
        }
    }
    let own_pinned = own_pins.map_or(false, |ids| ids.contains(&shortcut.id()));
    let matches_kind = (query.query_flags & MATCH_DYNAMIC != 0 && shortcut.has_flags(FLAG_DYNAMIC))
        || (query.query_flags & MATCH_MANIFEST != 0 && shortcut.has_flags(FLAG_MANIFEST))
        || (query.query_flags & MATCH_CACHED != 0 && shortcut.has_flags(FLAG_CACHED_ALL))
        || (query.query_flags & MATCH_PINNED != 0 && own_pinned)
        || (query.query_flags & MATCH_PINNED_BY_ANY_LAUNCHER != 0
            && all_pinned
            && shortcut.has_flags(FLAG_PINNED));
    if !matches_kind {
        return false;
    }
    let visible_to_launcher = !shortcut.is_floating()
        || shortcut.has_flags(FLAG_CACHED_ALL)
        || own_pinned
        || (all_pinned && shortcut.has_flags(FLAG_PINNED));
    if !visible_to_launcher {
        return false;
    }
    true
}

fn matches_publisher_query(shortcut: &ShortcutInfo, query: &ShortcutQuery) -> bool {
    if shortcut.disabled_reason() >= DISABLED_REASON_RESTORE_ISSUE
        || shortcut.last_changed_timestamp() < query.changed_since
        || (!query.shortcut_ids.is_empty() && !query.shortcut_ids.contains(&shortcut.id()))
        || (!query.locus_ids.is_empty()
            && shortcut.locus_id()
                .as_ref()
                .map_or(true, |locus| !query.locus_ids.contains(locus)))
        || query.activity.as_ref().map_or(false, |activity| {
            shortcut.activity().as_ref() != Some(activity)
        })
    {
        return false;
    }
    (query.query_flags & MATCH_DYNAMIC != 0 && shortcut.has_flags(FLAG_DYNAMIC))
        || (query.query_flags & MATCH_PINNED != 0 && shortcut.has_flags(FLAG_PINNED))
        || (query.query_flags & MATCH_MANIFEST != 0 && shortcut.has_flags(FLAG_MANIFEST))
        || (query.query_flags & MATCH_CACHED != 0 && shortcut.has_flags(FLAG_CACHED_ALL))
}

fn cache_flag(cache_flag: u32) -> Result<u32, ShortcutError> {
    match cache_flag {
        CACHE_FLAG_NOTIFICATIONS => Ok(FLAG_CACHED_NOTIFICATIONS),
        CACHE_FLAG_BUBBLES => Ok(FLAG_CACHED_BUBBLES),
        CACHE_FLAG_PEOPLE_TILE => Ok(FLAG_CACHED_PEOPLE_TILE),
        _ => Err(ShortcutError::InvalidArgument(format!(
            "invalid shortcut cache flag {cache_flag}"
        ))),
    }
}

fn share_target_matches(target: &ShareTarget, filter: &IntentSpec) -> bool {
    filter.mime_type.as_deref().map_or(false, |actual| {
        target
            .mime_types
            .iter()
            .any(|expected| mime_matches(expected, actual))
    })
}

fn mime_matches(expected: &str, actual: &str) -> bool {
    expected == actual
        || expected == "*/*"
        || expected.strip_suffix("/*").map_or(false, |prefix| {
            actual.starts_with(prefix) && actual.as_bytes().get(prefix.len()) == Some(&b'/')
        })
}

fn write_bitmap(
    directory: &std::path::Path,
    base_name: &str,
    bytes: &[u8],
) -> std::io::Result<PathBuf> {
    fs::create_dir_all(directory)?;
    fs::set_permissions(directory, fs::Permissions::from_mode(0o771))?;
    for suffix in 0u32.. {
        let name = if suffix == 0 {
            format!("{base_name}.png")
        } else {
            format!("{base_name}_{suffix}.png")
        };
        let path = directory.join(name);
        let mut options = fs::OpenOptions::new();
        match options.write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    unreachable!("u32 bitmap suffix space exhausted")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(native_services_image)]
use native_framework::native_trace_client;
