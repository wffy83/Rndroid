// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder server and callback-death ownership for Android 14 LauncherAppsService.
//!
//! The service captures the Binder caller before clearing identity, then passes that immutable
//! `(uid,pid)` cookie through every Package/User/Shortcut edge.  Callback registrations own a
//! Binder death recipient and nothing else; the authority remains the source of registration and
//! PackageMonitor state.

#![allow(missing_docs)]

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use crate::native_launcher_apps_owner::authority::LauncherAppsAuthority;
use crate::native_launcher_apps_owner::model::*;
use crate::native_launcher_apps_owner::wire;
use native_framework::native_binder_failure_sdk;
use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, SpIBinder, Status, Strong,
};
use native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_launcher_apps_aidl::aidl::com::android::server::pm::nativelauncherapps::{
    INativeAppsChangedListener::INativeAppsChangedListener,
    INativeInstallerSessionListener::INativeInstallerSessionListener,
    INativeLauncherApps::{BnNativeLauncherApps, INativeLauncherApps},
    INativeLauncherIntentSender::INativeLauncherIntentSender,
    INativeShortcutChangeListener::INativeShortcutChangeListener,
    NativeLauncherAction::NativeLauncherAction,
    NativeLauncherRequest::NativeLauncherRequest,
    NativeLauncherResult::NativeLauncherResult,
    NativeShortcutQuery::NativeShortcutQuery,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub const LAUNCHER_APPS_SERVICE_NAME: &str = "launcherapps";

#[derive(Clone)]
pub struct NativeLauncherAppsService {
    authority: Arc<LauncherAppsAuthority>,
    listeners: Arc<BinderLauncherListenerRegistry>,
}

impl NativeLauncherAppsService {
    pub(crate) fn new(authority: Arc<LauncherAppsAuthority>) -> Self {
        Self {
            listeners: BinderLauncherListenerRegistry::new(authority.clone()),
            authority,
        }
    }

    pub fn into_binder(self) -> Strong<dyn INativeLauncherApps> {
        BnNativeLauncherApps::new_binder(self, BinderFeatures::default())
    }

    pub fn authority(&self) -> Arc<LauncherAppsAuthority> {
        self.authority.clone()
    }

    fn caller(transaction: &BinderTransactionContext) -> CallerIdentity {
        CallerIdentity {
            uid: transaction.calling_uid(),
            pid: transaction.calling_pid().max(0) as u32,
        }
    }
}

impl Interface for NativeLauncherAppsService {}

impl INativeLauncherApps for NativeLauncherAppsService {
    fn r#registerDumpCallback(&self, callback: Option<&Strong<dyn native_idump_callback_aidl::aidl::android::window::IDumpCallback::IDumpCallback>>)
        -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.authority.register_dump_callback(Self::caller(&transaction), callback).map_err(launcher_status)
    }
    fn r#unRegisterDumpCallback(&self, callback: Option<&Strong<dyn native_idump_callback_aidl::aidl::android::window::IDumpCallback::IDumpCallback>>)
        -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.authority.unregister_dump_callback(Self::caller(&transaction), callback).map_err(launcher_status)
    }
    fn r#hasShortcutHostPermission(&self, package: Option<&[u16]>) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.authority.read_shortcut_host_permission(Self::caller(&transaction), package).map_err(launcher_status)
    }
    fn r#getShortcuts(&self, package: Option<&[u16]>, query: &NativeShortcutQuery, user: i32)
        -> binder::Result<Vec<native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::
            NativeShortcutInfo::NativeShortcutInfo>> {
        let transaction = BinderTransactionContext::capture();
        self.authority.read_shortcuts(Self::caller(&transaction), package, query, user).map_err(launcher_status)
    }
    fn r#registerPackageInstallerCallback(&self, calling_package: Option<&[u16]>,
        callback: &Strong<LauncherInstallerCallback>) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.authority.register_package_installer_callback_original(
            Self::caller(&transaction), calling_package, callback).map_err(launcher_status)
    }

    fn r#getLauncherActivities(&self, _calling_package: Option<&[u16]>, package: Option<&[u16]>,
        user: i32) -> binder::Result<Option<Vec<Option<LauncherActivityRead>>>> {
        let transaction = BinderTransactionContext::capture();
        self.authority.read_launcher_activities(Self::caller(&transaction), package, user)
            .map(|activities| activities.map(|activities| activities.into_iter().map(Some).collect()))
            .map_err(launcher_status)
    }

    fn r#resolveLauncherActivityInternal(&self, _calling_package: Option<&[u16]>,
        component: Option<&LauncherComponentRead>, user: i32) -> binder::Result<Option<LauncherActivityRead>> {
        let transaction = BinderTransactionContext::capture();
        self.authority.read_resolve_activity(Self::caller(&transaction), component, user)
            .map_err(launcher_status)
    }

    fn r#isPackageEnabled(&self, _calling_package: Option<&[u16]>, package: Option<&[u16]>,
        user: i32) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.authority.read_package_enabled(Self::caller(&transaction), package, user).map_err(launcher_status)
    }

    fn r#isActivityEnabled(&self, _calling_package: Option<&[u16]>,
        component: Option<&LauncherComponentRead>, user: i32) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.authority.read_activity_enabled(Self::caller(&transaction), component, user).map_err(launcher_status)
    }

    fn r#getApplicationInfo(&self, _calling_package: Option<&[u16]>, package: Option<&[u16]>,
        flags: i32, user: i32) -> binder::Result<Option<LauncherApplicationRead>> {
        let transaction = BinderTransactionContext::capture();
        self.authority.read_application_info(Self::caller(&transaction), package, flags, user).map_err(launcher_status)
    }

    fn r#getShortcutConfigActivities(&self, _calling_package: Option<&[u16]>, package: Option<&[u16]>,
        user: i32) -> binder::Result<Option<Vec<Option<LauncherActivityRead>>>> {
        let transaction = BinderTransactionContext::capture();
        self.authority.read_shortcut_config_activities(Self::caller(&transaction), package, user)
            .map(|activities| activities.map(|activities| activities.into_iter().map(Some).collect()))
            .map_err(launcher_status)
    }

    fn r#getAllSessions(&self, calling_package: Option<&[u16]>) -> binder::Result<Vec<LauncherSessionRead>> {
        let transaction = BinderTransactionContext::capture();
        self.authority.read_all_sessions(Self::caller(&transaction), calling_package).map_err(launcher_status)
    }

    fn r#query(&self, request: &NativeLauncherRequest) -> binder::Result<NativeLauncherResult> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let request = wire::request_from_aidl(request).map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .query(caller, request)
            .map(|result| wire::result_to_aidl(&result))
            .map_err(launcher_status)
    }

    fn r#execute(&self, action: &NativeLauncherAction) -> binder::Result<NativeLauncherResult> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let action = wire::action_from_aidl(action).map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .execute(caller, action)
            .map(|result| wire::result_to_aidl(&result))
            .map_err(launcher_status)
    }

    fn r#createLaunchToken(
        &self,
        request: &NativeLauncherRequest,
    ) -> binder::Result<Option<Strong<dyn INativeLauncherIntentSender>>> {
        let transaction = BinderTransactionContext::capture();
        let caller = Self::caller(&transaction);
        let request = wire::request_from_aidl(request).map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.authority.create_launch_token(caller, request).map_err(launcher_status)
    }

    fn r#registerAppsChangedListener(
        &self,
        calling_package: Option<&[u16]>,
        listener: &Strong<dyn INativeAppsChangedListener>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.listeners.register_apps(Self::caller(&transaction), calling_package, listener)
    }

    fn r#unregisterAppsChangedListener(
        &self,
        listener: &Strong<dyn INativeAppsChangedListener>,
    ) -> binder::Result<()> {
        self.listeners.unregister_apps(listener)
    }

    fn r#registerShortcutChangeCallback(
        &self,
        calling_package: &str,
        query: &NativeShortcutQuery,
        listener: &Strong<dyn INativeShortcutChangeListener>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let query = wire::shortcut_query_from_aidl(query).map_err(illegal_argument)?;
        self.listeners.register_shortcuts(
            Self::caller(&transaction),
            calling_package,
            query,
            listener,
        )
    }

    fn r#unregisterShortcutChangeCallback(
        &self,
        calling_package: &str,
        listener: &Strong<dyn INativeShortcutChangeListener>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.listeners.unregister_shortcuts(Self::caller(&transaction), calling_package, listener)
    }

    fn r#registerInstallerSessionListener(
        &self,
        calling_package: &str,
        listener: &Strong<dyn INativeInstallerSessionListener>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.listeners.register_installer(Self::caller(&transaction), calling_package, listener)
    }

    fn r#unregisterInstallerSessionListener(
        &self,
        listener: &Strong<dyn INativeInstallerSessionListener>,
    ) -> binder::Result<()> {
        self.listeners.unregister_installer(listener)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ListenerKind {
    Shortcuts,
    Installer,
}

struct ListenerRecord {
    id: u64,
    binder: SpIBinder,
    kind: ListenerKind,
    death: Option<DeathRecipient>,
}

/// Binder-keyed mirror of `RemoteCallbackList` death bookkeeping.  It does not retain callback
/// payload state; each record maps exactly to one authority registration ID.
pub(crate) struct BinderLauncherListenerRegistry {
    authority: Arc<LauncherAppsAuthority>,
    /// Serializes one Binder-keyed register/replace/remove operation across both the authority
    /// and death-link tables, matching AOSP's synchronized callback-list transitions.
    operations: Mutex<()>,
    records: Mutex<Vec<ListenerRecord>>,
    shutdown: AtomicBool,
}

impl BinderLauncherListenerRegistry {
    fn new(authority: Arc<LauncherAppsAuthority>) -> Arc<Self> {
        Arc::new(Self {
            authority,
            operations: Mutex::new(()),
            records: Mutex::new(Vec::new()),
            shutdown: AtomicBool::new(false),
        })
    }

    fn register_apps(
        self: &Arc<Self>,
        caller: CallerIdentity,
        package_name: Option<&[u16]>,
        callback: &Strong<dyn INativeAppsChangedListener>,
    ) -> binder::Result<()> {
        let binder = callback.as_binder();
        let listener: Arc<dyn AppsChangedListener> =
            Arc::new(BinderAppsListener { callback: callback.clone() });
        self.authority.register_apps_listener(caller, package_name, listener, binder)
            .map_err(launcher_status)
    }

    fn register_shortcuts(
        self: &Arc<Self>,
        caller: CallerIdentity,
        package_name: &str,
        query: ShortcutQuery,
        callback: &Strong<dyn INativeShortcutChangeListener>,
    ) -> binder::Result<()> {
        let _operation = lock(&self.operations);
        self.require_active()?;
        let binder = callback.as_binder();
        let replacing = self.find_id(&binder, ListenerKind::Shortcuts);
        let listener: Arc<dyn ShortcutChangeListener> =
            Arc::new(BinderShortcutListener { callback: callback.clone() });
        let id = self
            .authority
            .register_shortcut_listener(caller, package_name.to_owned(), query, listener, replacing)
            .map_err(launcher_status)?;
        self.finish_register(id, binder, ListenerKind::Shortcuts, replacing)
    }

    fn register_installer(
        self: &Arc<Self>,
        caller: CallerIdentity,
        package_name: &str,
        callback: &Strong<dyn INativeInstallerSessionListener>,
    ) -> binder::Result<()> {
        let _operation = lock(&self.operations);
        self.require_active()?;
        let binder = callback.as_binder();
        let replacing = self.find_id(&binder, ListenerKind::Installer);
        let listener: Arc<dyn InstallerSessionListener> =
            Arc::new(BinderInstallerListener { callback: callback.clone() });
        let id = self
            .authority
            .register_installer_listener(caller, package_name.to_owned(), listener, replacing)
            .map_err(launcher_status)?;
        self.finish_register(id, binder, ListenerKind::Installer, replacing)
    }

    fn finish_register(
        self: &Arc<Self>,
        id: u64,
        binder: SpIBinder,
        kind: ListenerKind,
        replacing: Option<u64>,
    ) -> binder::Result<()> {
        if let Err(error) = self.require_active() {
            self.deactivate(id, kind);
            return Err(error);
        }
        // The authority replaced the old callback while retaining its first/last-monitor state.
        // Drop only its old death link here; calling `deactivate` would incorrectly unregister the
        // just-installed replacement during this no-gap handoff.
        if let Some(old_id) = replacing {
            if let Some(record) = self.take_id(old_id) {
                unlink(record);
            }
        }
        self.link(id, binder, kind)
    }

    fn link(
        self: &Arc<Self>,
        id: u64,
        mut binder: SpIBinder,
        kind: ListenerKind,
    ) -> binder::Result<()> {
        let remote = binder.is_remote();
        let death = if remote {
            let weak = Arc::downgrade(self);
            let mut recipient = DeathRecipient::new(move || {
                let Some(registry) = weak.upgrade() else { return };
                registry.remove_id(id);
            });
            if let Err(error) = binder.link_to_death(&mut recipient) {
                self.deactivate(id, kind);
                return Err(error.into());
            }
            Some(recipient)
        } else {
            None
        };
        lock(&self.records).push(ListenerRecord { id, binder: binder.clone(), kind, death });
        // Close the link-before-record race.  A successful death link followed by a failed ping
        // must remove the authority callback immediately, never leave a dead RemoteCallbackList
        // entry until a later broadcast.
        if remote {
            if let Err(error) = binder.ping_binder() {
                self.remove_id_locked(id);
                return Err(error.into());
            }
        }
        if let Err(error) = self.require_active() {
            self.remove_id_locked(id);
            return Err(error);
        }
        Ok(())
    }

    fn unregister_apps(
        &self,
        callback: &Strong<dyn INativeAppsChangedListener>,
    ) -> binder::Result<()> {
        self.authority.unregister_apps_listener(&callback.as_binder()).map_err(launcher_status)
    }

    fn unregister_shortcuts(
        &self,
        caller: CallerIdentity,
        calling_package: &str,
        callback: &Strong<dyn INativeShortcutChangeListener>,
    ) -> binder::Result<()> {
        let _operation = lock(&self.operations);
        self.authority
            .verify_shortcut_callback_caller(&caller, calling_package)
            .map_err(launcher_status)?;
        self.unregister(&callback.as_binder(), ListenerKind::Shortcuts)
    }

    fn unregister_installer(
        &self,
        callback: &Strong<dyn INativeInstallerSessionListener>,
    ) -> binder::Result<()> {
        let _operation = lock(&self.operations);
        self.unregister(&callback.as_binder(), ListenerKind::Installer)
    }

    fn unregister(&self, binder: &SpIBinder, kind: ListenerKind) -> binder::Result<()> {
        if let Some(record) = self.take_matching(binder, kind) {
            self.deactivate(record.id, record.kind);
            unlink(record);
        }
        Ok(())
    }

    fn remove_id(&self, id: u64) {
        let _operation = lock(&self.operations);
        self.remove_id_locked(id);
    }

    fn remove_id_locked(&self, id: u64) {
        if let Some(record) = self.take_id(id) {
            self.deactivate(record.id, record.kind);
            unlink(record);
        }
    }

    fn deactivate(&self, id: u64, kind: ListenerKind) {
        match kind {
            ListenerKind::Shortcuts => self.authority.unregister_shortcut_listener(id),
            ListenerKind::Installer => {
                let _ = self.authority.unregister_installer_listener(id);
            }
        }
    }

    fn find_id(&self, binder: &SpIBinder, kind: ListenerKind) -> Option<u64> {
        lock(&self.records)
            .iter()
            .find(|record| record.binder == *binder && record.kind == kind)
            .map(|record| record.id)
    }

    fn take_id(&self, id: u64) -> Option<ListenerRecord> {
        let mut records = lock(&self.records);
        records.iter().position(|record| record.id == id).map(|index| records.remove(index))
    }

    fn take_matching(&self, binder: &SpIBinder, kind: ListenerKind) -> Option<ListenerRecord> {
        let mut records = lock(&self.records);
        records
            .iter()
            .position(|record| record.binder == *binder && record.kind == kind)
            .map(|index| records.remove(index))
    }

    fn require_active(&self) -> binder::Result<()> {
        if self.shutdown.load(Ordering::Acquire) {
            Err(launcher_status(LauncherAppsError::IllegalState(
                "LauncherApps callback registry is shutting down".to_owned(),
            )))
        } else {
            Ok(())
        }
    }
}

struct BinderAppsListener {
    callback: Strong<dyn INativeAppsChangedListener>,
}

impl AppsChangedListener for BinderAppsListener {
    fn on_package_event(&self, event: AppsChangedEvent) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.callback
            .r#onPackageEvent(&wire::package_event_to_aidl(&event))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}

struct BinderShortcutListener {
    callback: Strong<dyn INativeShortcutChangeListener>,
}

impl ShortcutChangeListener for BinderShortcutListener {
    fn on_shortcuts_added_or_updated(
        &self,
        package_name: &str,
        user_id: u32,
        shortcuts: Vec<CallbackShortcutInfo>,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        let values = shortcuts.iter().map(|value| wire::callback_shortcut_to_aidl(value, false)).collect::<Vec<_>>();
        self.callback
            .r#onShortcutsAddedOrUpdated(
                package_name,
                signed(user_id),
                &values,
            )
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    fn on_shortcuts_removed(
        &self,
        package_name: &str,
        user_id: u32,
        shortcuts: Vec<CallbackShortcutInfo>,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        let values = shortcuts.iter().map(|value| wire::callback_shortcut_to_aidl(value, true)).collect::<Vec<_>>();
        self.callback
            .r#onShortcutsRemoved(
                package_name,
                signed(user_id),
                &values,
            )
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}

struct BinderInstallerListener {
    callback: Strong<dyn INativeInstallerSessionListener>,
}

impl InstallerSessionListener for BinderInstallerListener {
    fn on_installer_session_event(&self, event: InstallerSessionEvent) -> Result<(), String> {
        let result = match event {
            InstallerSessionEvent::Created { session_id, .. } => {
                self.callback.r#onSessionCreated(session_id)
            }
            InstallerSessionEvent::BadgingChanged { session_id, .. } => {
                self.callback.r#onSessionBadgingChanged(session_id)
            }
            InstallerSessionEvent::ActiveChanged { session_id, active, .. } => {
                self.callback.r#onSessionActiveChanged(session_id, active)
            }
            InstallerSessionEvent::ProgressChanged { session_id, progress, .. } => {
                self.callback.r#onSessionProgressChanged(session_id, progress)
            }
            InstallerSessionEvent::Finished { session_id, success, .. } => {
                self.callback.r#onSessionFinished(session_id, success)
            }
        };
        result.map_err(|error| format!("PackageInstaller callback failed: {error:?}"))
    }
}

fn unlink(mut record: ListenerRecord) {
    if let Some(mut recipient) = record.death.take() {
        let _ = record.binder.unlink_to_death(&mut recipient);
    }
}

fn signed(value: u32) -> i32 {
    i32::try_from(value).expect("Android uid/user id must fit signed Binder int")
}

fn launcher_status(error: LauncherAppsError) -> Status {
    if let LauncherAppsError::Original(original) = error {
        return native_binder_failure_sdk::callback_failure_to_status(original);
    }
    let message = error.to_string();
    match error {
        LauncherAppsError::Original(_) => unreachable!("original failure was transferred"),
        LauncherAppsError::Security(_) => {
            Status::new_exception_str(ExceptionCode::SECURITY, Some(message))
        }
        LauncherAppsError::IllegalArgument(_) | LauncherAppsError::NotFound(_) => {
            illegal_argument(message)
        }
        LauncherAppsError::ActivityNotFound(_)
        | LauncherAppsError::IllegalState(_)
        | LauncherAppsError::Dependency(_) => {
            Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message))
        }
    }
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
