// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Serialized Android 14 BackgroundInstallControlService state machine.

use crate::persistence::{BackgroundInstallStore, BackgroundInstalledPackages};
use crate::system_server::{
    BackgroundInstallBinderCaller, BackgroundInstallClock, BackgroundInstallDiagnostics,
    BackgroundInstallPackageEffects, BackgroundInstallPackageEventListener,
    BackgroundInstallPermissionEffects, BackgroundInstallProperties, BackgroundInstallUsageEvent,
    BackgroundInstallUsageEventListener,
};
use native_handler_runtime::{
    HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler, THREAD_PRIORITY_FOREGROUND,
};
use native_service_thread::ServiceThread;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub(crate) const BACKGROUND_INSTALL_CONTROL_THREAD_NAME: &str = "BackgroundInstallControlService";

// These are the Java EventHandler `what` values.  They are normal synchronous Handler messages,
// so they do not bypass a sync barrier and are delivered in source-post order.
const MSG_USAGE_EVENT_RECEIVED: i32 = 0;
const MSG_PACKAGE_ADDED: i32 = 1;
const MSG_PACKAGE_REMOVED: i32 = 2;

const USAGE_EVENT_ACTIVITY_RESUMED: i32 = 1;
const USAGE_EVENT_ACTIVITY_PAUSED: i32 = 2;
const USAGE_EVENT_ACTIVITY_STOPPED: i32 = 23;
const MAX_FOREGROUND_TIME_FRAMES_SIZE: usize = 10;
const USER_ID_RANGE: i32 = 100_000;
const SHELL_PACKAGE_NAME: &str = "com.android.shell";
const MATCH_ALL: i64 = 0x0002_0000;

enum RuntimeEvent {
    Usage(BackgroundInstallUsageEvent),
    PackageAdded { package_name: String, uid: i32 },
    PackageRemoved { package_name: String, uid: i32 },
}

#[derive(Default)]
struct OwnerState {
    // Java initializes this only on the first get/add/remove path, rather than at service boot.
    background_installed_packages: Option<BackgroundInstalledPackages>,
    // SparseArrayMap<UserId, ArrayMap<PackageName, TreeSet<ForegroundTimeFrame>>>.  Option<String>
    // preserves the nullable package value accepted by the Java local callback path.
    installer_foreground_time_frames:
        BTreeMap<i32, BTreeMap<Option<String>, Vec<ForegroundTimeFrame>>>,
    next_frame_order: u64,
}

/// One Java `ForegroundTimeFrame`.  `end_timestamp_millis == 0` intentionally means unfinished,
/// including the unusual zero-timestamp pause event, exactly as `isDone()` does in AOSP.
#[derive(Clone)]
struct ForegroundTimeFrame {
    start_timestamp_millis: i64,
    end_timestamp_millis: i64,
    activities: BTreeSet<i32>,
    // TreeSet's secondary comparator is object hashCode.  Native records a unique construction
    // order only for equal timestamps; normal UsageStats timestamps make this unobservable.
    order: u64,
}

impl ForegroundTimeFrame {
    fn new(start_timestamp_millis: i64, order: u64) -> Self {
        Self {
            start_timestamp_millis,
            end_timestamp_millis: 0,
            activities: BTreeSet::new(),
            order,
        }
    }

    fn is_done(&self) -> bool {
        self.end_timestamp_millis != 0
    }

    fn add_event(&mut self, event: &BackgroundInstallUsageEvent) {
        match event.event_type {
            USAGE_EVENT_ACTIVITY_RESUMED => {
                self.activities.insert(event.instance_id);
            }
            USAGE_EVENT_ACTIVITY_PAUSED | USAGE_EVENT_ACTIVITY_STOPPED => {
                if self.activities.remove(&event.instance_id) && self.activities.is_empty() {
                    self.end_timestamp_millis = event.timestamp_millis;
                }
            }
            _ => {}
        }
    }
}

struct RuntimeInner {
    store: BackgroundInstallStore,
    package: Arc<dyn BackgroundInstallPackageEffects>,
    permission: Arc<dyn BackgroundInstallPermissionEffects>,
    properties: Arc<dyn BackgroundInstallProperties>,
    clock: Arc<dyn BackgroundInstallClock>,
    diagnostics: Arc<dyn BackgroundInstallDiagnostics>,
    debuggable_build: bool,
    state: Mutex<OwnerState>,
}

impl RuntimeInner {
    fn dispatch(&self, event: RuntimeEvent) {
        match event {
            RuntimeEvent::Usage(event) => self.handle_usage_event(event),
            RuntimeEvent::PackageAdded { package_name, uid } => {
                self.handle_package_add(package_name, user_id_from_uid(uid));
            }
            RuntimeEvent::PackageRemoved { package_name, uid } => {
                self.handle_package_remove(package_name, user_id_from_uid(uid));
            }
        }
    }

    fn handle_usage_event(&self, event: BackgroundInstallUsageEvent) {
        if !matches!(
            event.event_type,
            USAGE_EVENT_ACTIVITY_RESUMED
                | USAGE_EVENT_ACTIVITY_PAUSED
                | USAGE_EVENT_ACTIVITY_STOPPED
        ) {
            return;
        }

        if !self.is_installer(event.package_name.as_deref(), event.user_id) {
            return;
        }

        let mut state = self.lock_state();
        // Materialize the SparseArrayMap/ArrayMap entry before deciding whether an unmatched
        // pause/stop is ignored.  That detail makes this installer permanently known afterwards.
        let needs_new_frame = {
            let frames = state
                .installer_foreground_time_frames
                .entry(event.user_id)
                .or_default()
                .entry(event.package_name.clone())
                .or_default();
            frames.is_empty() || frames.last().map_or(false, ForegroundTimeFrame::is_done)
        };

        if needs_new_frame {
            // AOSP creates a frame only on ACTIVITY_RESUMED; an unmatched pause/stop still keeps
            // the SparseArrayMap entry, so later events no longer recheck Permission.
            if event.event_type != USAGE_EVENT_ACTIVITY_RESUMED {
                return;
            }
            let next_order = state.next_frame_order;
            state.next_frame_order = state.next_frame_order.wrapping_add(1);
            let frames = state
                .installer_foreground_time_frames
                .get_mut(&event.user_id)
                .and_then(|packages| packages.get_mut(&event.package_name))
                .expect("usage-event map entry was just materialized");
            frames.push(ForegroundTimeFrame::new(event.timestamp_millis, next_order));
            frames.sort_by_key(|frame| (frame.start_timestamp_millis, frame.order));
        }

        let frames = state
            .installer_foreground_time_frames
            .get_mut(&event.user_id)
            .and_then(|packages| packages.get_mut(&event.package_name))
            .expect("usage-event map entry was just materialized");
        if let Some(frame) = frames.last_mut() {
            frame.add_event(&event);
        }
        if frames.len() > MAX_FOREGROUND_TIME_FRAMES_SIZE {
            frames.remove(0);
        }
    }

    fn handle_package_add(&self, package_name: String, user_id: i32) {
        // The original EventHandler deliberately resolves all Package facts only after the
        // PackageList observer has posted to this thread.  Keep that ordering; no package facts
        // are copied into the observer callback.
        let create_timestamp = match self
            .package
            .application_create_timestamp_millis(&package_name, user_id)
        {
            Ok(Some(timestamp)) => timestamp,
            Ok(None) => {
                self.diagnostic(format!("Package's appInfo not found {package_name}"));
                return;
            }
            Err(error) => {
                self.diagnostic(format!(
                    "Package's appInfo not found {package_name}: {error}"
                ));
                return;
            }
        };

        let install_source = match self.package.install_source_for_system_server(&package_name) {
            Ok(Some(source)) => source,
            Ok(None) => {
                self.diagnostic(format!("Package's installer not found {package_name}"));
                return;
            }
            Err(error) => {
                self.diagnostic(format!(
                    "Package's installer not found {package_name}: {error}"
                ));
                return;
            }
        };

        match self.permission.has_install_packages_permission(
            install_source.installing_package_name.as_deref(),
            user_id,
        ) {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                // PermissionManagerServiceInternal is a mandatory AOSP owner.  A failed live
                // lookup is never treated as a grant or a synthetic background installation.
                self.diagnostic(format!(
                    "INSTALL_PACKAGES check failed for {package_name}: {error}"
                ));
                return;
            }
        }

        // Java uses `currentTimeMillis - (uptimeMillis - createTimestamp)`.  Wrapped arithmetic
        // retains long's bit-level behavior for malformed/extreme timestamps.
        let install_timestamp = self
            .clock
            .current_time_millis()
            .wrapping_sub(self.clock.uptime_millis().wrapping_sub(create_timestamp));
        if installed_by_adb(install_source.initiating_package_name.as_deref())
            || self.was_foreground_installation(
                install_source.installing_package_name.as_deref(),
                user_id,
                install_timestamp,
            )
        {
            return;
        }

        let (snapshot, diagnostics) = {
            let mut state = self.lock_state();
            let diagnostics = self.ensure_background_installed_packages(&mut state);
            let packages = state
                .background_installed_packages
                .as_mut()
                .expect("lazy background-install state initialized");
            packages.add(user_id, package_name);
            (packages.clone(), diagnostics)
        };
        self.emit_diagnostics(diagnostics);
        self.write_background_installed_packages(&snapshot);
    }

    fn handle_package_remove(&self, package_name: String, user_id: i32) {
        // This writes even if the package did not exist, matching Java's unconditional handler
        // call after SparseSetArray.remove.
        let (snapshot, diagnostics) = {
            let mut state = self.lock_state();
            let diagnostics = self.ensure_background_installed_packages(&mut state);
            let packages = state
                .background_installed_packages
                .as_mut()
                .expect("lazy background-install state initialized");
            packages.remove(user_id, &package_name);
            (packages.clone(), diagnostics)
        };
        self.emit_diagnostics(diagnostics);
        self.write_background_installed_packages(&snapshot);
    }

    fn is_installer(&self, package_name: Option<&str>, user_id: i32) -> bool {
        let known = {
            let state = self.lock_state();
            state
                .installer_foreground_time_frames
                .get(&user_id)
                .map_or(false, |packages| {
                    packages.contains_key(&package_name.map(str::to_owned))
                })
        };
        if known {
            return true;
        }
        match self
            .permission
            .has_install_packages_permission(package_name, user_id)
        {
            Ok(granted) => granted,
            Err(error) => {
                self.diagnostic(format!(
                    "INSTALL_PACKAGES check for usage event failed: {error}"
                ));
                false
            }
        }
    }

    fn was_foreground_installation(
        &self,
        installer_package_name: Option<&str>,
        user_id: i32,
        install_timestamp: i64,
    ) -> bool {
        let installer_package_name = installer_package_name.map(str::to_owned);
        let state = self.lock_state();
        let Some(frames) = state
            .installer_foreground_time_frames
            .get(&user_id)
            .and_then(|packages| packages.get(&installer_package_name))
        else {
            return false;
        };
        for frame in frames {
            if frame.start_timestamp_millis > install_timestamp {
                continue;
            }
            if !frame.is_done() || install_timestamp <= frame.end_timestamp_millis {
                return true;
            }
        }
        false
    }

    fn get_background_installed_package_names(
        &self,
        caller: BackgroundInstallBinderCaller,
        flags: i64,
        user_id: i32,
    ) -> Result<Vec<String>, String> {
        if self.debuggable_build {
            let property = self.properties.debug_background_install_apps()?;
            if property.as_deref().map_or(false, |value| !value.is_empty()) {
                return self.get_mock_background_installed_package_names(
                    property.as_deref().expect("checked non-empty property"),
                    caller,
                );
            }
        }

        // AOSP obtains the caller-visible installed PackageInfo list before it initializes and
        // filters the BIC set.  Preserve that read-before-membership ordering and Package's list
        // order.  The Native Binder returns just membership names; its Framework client uses the
        // same package read to retain full PackageInfo/flags semantics without copying Package.
        let candidates = self
            .package
            .installed_package_names_for_background_install(caller, flags, user_id)?;
        let (background, diagnostics) = {
            let mut state = self.lock_state();
            let diagnostics = self.ensure_background_installed_packages(&mut state);
            (
                state
                    .background_installed_packages
                    .as_ref()
                    .expect("lazy background-install state initialized")
                    .clone(),
                diagnostics,
            )
        };
        self.emit_diagnostics(diagnostics);
        Ok(candidates
            .into_iter()
            .filter(|package_name| background.contains(user_id, package_name))
            .collect())
    }

    fn get_mock_background_installed_package_names(
        &self,
        property: &str,
        caller: BackgroundInstallBinderCaller,
    ) -> Result<Vec<String>, String> {
        let mut results = Vec::new();
        for package_name in java_split_comma(property) {
            match self.package.package_name_for_match_all_system_user(
                caller,
                &package_name,
                MATCH_ALL,
            )? {
                Some(package_name) => results.push(package_name),
                None => self.diagnostic(format!("Package's PackageInfo not found {package_name}")),
            }
        }
        Ok(results)
    }

    fn ensure_background_installed_packages(&self, state: &mut OwnerState) -> Vec<String> {
        if state.background_installed_packages.is_some() {
            return Vec::new();
        }
        let (packages, diagnostics) = self.store.load();
        state.background_installed_packages = Some(packages);
        diagnostics
    }

    fn write_background_installed_packages(&self, packages: &BackgroundInstalledPackages) {
        if let Err(error) = self.store.write(packages) {
            // `writeBackgroundInstalledPackagesToDisk` logs and leaves the in-memory update live.
            self.diagnostic(format!(
                "Failed to finish write to states protobuf: {error}"
            ));
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, OwnerState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn diagnostic(&self, message: String) {
        self.diagnostics.diagnostic(&message);
    }

    fn emit_diagnostics(&self, diagnostics: Vec<String>) {
        for diagnostic in diagnostics {
            self.diagnostic(diagnostic);
        }
    }
}

/// The exact Handler/Looper owner.  Binder calls are synchronous on the binder pool; only
/// UsageStats and PackageList callbacks enter this `ServiceThread` through typed Handler events.
pub(crate) struct NativeBackgroundInstallRuntime {
    inner: Arc<RuntimeInner>,
    handler: TypedHandler<RuntimeEvent>,
    thread: Mutex<Option<ServiceThread>>,
}

impl NativeBackgroundInstallRuntime {
    pub(crate) fn new(
        store: BackgroundInstallStore,
        package: Arc<dyn BackgroundInstallPackageEffects>,
        permission: Arc<dyn BackgroundInstallPermissionEffects>,
        properties: Arc<dyn BackgroundInstallProperties>,
        clock: Arc<dyn BackgroundInstallClock>,
        diagnostics: Arc<dyn BackgroundInstallDiagnostics>,
        debuggable_build: bool,
    ) -> Result<Self, String> {
        // InjectorImpl.getLooper creates exactly this independent ServiceThread: foreground
        // priority, allowIo=true, and no sharing with PackageManagerBg/android.bg/android.io.
        let thread = ServiceThread::start(
            BACKGROUND_INSTALL_CONTROL_THREAD_NAME,
            THREAD_PRIORITY_FOREGROUND,
            true,
        )
        .map_err(|error| format!("starting {BACKGROUND_INSTALL_CONTROL_THREAD_NAME}: {error}"))?;
        let inner = Arc::new(RuntimeInner {
            store,
            package,
            permission,
            properties,
            clock,
            diagnostics,
            debuggable_build,
            state: Mutex::new(OwnerState::default()),
        });
        let weak = Arc::downgrade(&inner);
        let dispatcher: Arc<dyn TypedEventDispatcher<RuntimeEvent>> =
            Arc::new(move |event: RuntimeEvent| {
                if let Some(inner) = weak.upgrade() {
                    inner.dispatch(event);
                }
            });
        // `new Handler(looper)`: synchronous, non-shared identity on the one ServiceThread queue.
        let handler = thread.create_handler(false).typed(dispatcher);
        Ok(Self {
            inner,
            handler,
            thread: Mutex::new(Some(thread)),
        })
    }

    pub(crate) fn event_sink(&self) -> NativeBackgroundInstallEventSink {
        NativeBackgroundInstallEventSink {
            handler: self.handler.clone(),
            inner: Arc::downgrade(&self.inner),
        }
    }

    pub(crate) fn get_background_installed_package_names(
        &self,
        caller: BackgroundInstallBinderCaller,
        flags: i64,
        user_id: i32,
    ) -> Result<Vec<String>, String> {
        self.inner
            .get_background_installed_package_names(caller, flags, user_id)
    }

    pub(crate) fn shutdown(&self) -> Result<(), String> {
        let thread = {
            let mut slot = self
                .thread
                .lock()
                .map_err(|_| "BackgroundInstallControlService thread lock poisoned".to_owned())?;
            if slot.is_none() {
                return Ok(());
            }
            if self.handler.handler().is_current_thread() {
                return Err(
                    "BackgroundInstallControlService cannot join its own Handler thread".to_owned(),
                );
            }
            slot.take()
                .expect("BackgroundInstallControlService thread present")
        };
        let quit_error = thread
            .quit(true)
            .err()
            .map(|error| format!("quitting {BACKGROUND_INSTALL_CONTROL_THREAD_NAME}: {error}"));
        let join_error = match thread.join() {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(format!(
                "{BACKGROUND_INSTALL_CONTROL_THREAD_NAME} exited: {error}"
            )),
            Err(_) => Some(format!(
                "joining {BACKGROUND_INSTALL_CONTROL_THREAD_NAME} panicked"
            )),
        };
        match (quit_error, join_error) {
            (None, None) => Ok(()),
            (Some(error), None) | (None, Some(error)) => Err(error),
            (Some(quit), Some(join)) => Err(format!("{quit}; {join}")),
        }
    }
}

impl Drop for NativeBackgroundInstallRuntime {
    fn drop(&mut self) {
        // Normal SystemServer teardown calls `shutdown`.  This owner-local backstop only covers
        // failed composition/test teardown, so its one AOSP ServiceThread is never detached if a
        // host drops the unpublished owner before wiring it.
        let Ok(slot) = self.thread.get_mut() else {
            return;
        };
        let Some(thread) = slot.take() else {
            return;
        };
        if self.handler.handler().is_current_thread() {
            let _ = thread.quit(true);
        } else {
            let _ = thread.quit(true);
            let _ = thread.join();
        }
    }
}

/// Source callback endpoint retained by UsageStats and Package.  It does not own a thread or any
/// source state; it only posts the original three EventHandler message kinds to BIC's thread.
#[derive(Clone)]
pub(crate) struct NativeBackgroundInstallEventSink {
    handler: TypedHandler<RuntimeEvent>,
    inner: Weak<RuntimeInner>,
}

impl NativeBackgroundInstallEventSink {
    fn post(&self, event: RuntimeEvent, what: i32) {
        if let Err(error) = self.handler.send(
            event,
            MessageOptions {
                what,
                ..MessageOptions::default()
            },
        ) {
            self.rejected(error);
        }
    }

    fn rejected(&self, error: HandlerError) {
        if let Some(inner) = self.inner.upgrade() {
            inner.diagnostic(format!(
                "BackgroundInstallControlService Handler rejected source event: {error}"
            ));
        }
    }
}

impl BackgroundInstallUsageEventListener for NativeBackgroundInstallEventSink {
    fn on_usage_event(&self, event: BackgroundInstallUsageEvent) {
        self.post(RuntimeEvent::Usage(event), MSG_USAGE_EVENT_RECEIVED);
    }
}

impl BackgroundInstallPackageEventListener for NativeBackgroundInstallEventSink {
    fn on_package_added(&self, package_name: &str, uid: i32) {
        self.post(
            RuntimeEvent::PackageAdded {
                package_name: package_name.to_owned(),
                uid,
            },
            MSG_PACKAGE_ADDED,
        );
    }

    fn on_package_removed(&self, package_name: &str, uid: i32) {
        self.post(
            RuntimeEvent::PackageRemoved {
                package_name: package_name.to_owned(),
                uid,
            },
            MSG_PACKAGE_REMOVED,
        );
    }
}

fn user_id_from_uid(uid: i32) -> i32 {
    // API 34 UserHandle.MU_ENABLED is true and getUserId uses Java signed integer division.
    uid / USER_ID_RANGE
}

fn installed_by_adb(initiating_package_name: Option<&str>) -> bool {
    match initiating_package_name {
        None => true,
        Some(package_name) => package_name == SHELL_PACKAGE_NAME,
    }
}

/// Java `String.split(",")`: regex splitting drops every trailing empty result but retains a
/// leading/interior empty result, which is then passed to PackageManager.getPackageInfo.
fn java_split_comma(property: &str) -> Vec<String> {
    let mut parts: Vec<String> = property.split(',').map(ToOwned::to_owned).collect();
    while parts.last().map_or(false, |part| part.is_empty()) {
        parts.pop();
    }
    parts
}
