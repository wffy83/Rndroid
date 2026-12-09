// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework-side connection to the Android 14 LauncherApps owner.
//!
//! This is intentionally an owner-specific typed Binder client.  It neither recreates Package,
//! Shortcut, or PendingIntent state nor creates a callback thread: the Framework API layer keeps
//! its AOSP Handler/Executor placement and supplies the callback Binder it owns.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{DeathRecipient, ExceptionCode, IBinder, Status, StatusCode, Strong};
use native_launcher_apps_aidl::aidl::com::android::server::pm::nativelauncherapps::{
    INativeAppsChangedListener::INativeAppsChangedListener,
    INativeInstallerSessionListener::INativeInstallerSessionListener,
    INativeLauncherApps::INativeLauncherApps,
    INativeLauncherIntentSender::INativeLauncherIntentSender,
    INativeShortcutChangeListener::INativeShortcutChangeListener,
    NativeLauncherAction::NativeLauncherAction, NativeLauncherRequest::NativeLauncherRequest,
    NativeLauncherResult::NativeLauncherResult, NativeShortcutQuery::NativeShortcutQuery,
    NativeActivityInfo::NativeActivityInfo, NativeApplicationInfo::NativeApplicationInfo,
    NativeComponent::NativeComponent,
};
use native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::
    NativeInstallSessionInfo::NativeInstallSessionInfo;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

pub const LAUNCHER_APPS_SERVICE_NAME: &str = "launcherapps";

struct LauncherConnection {
    id: u64,
    service: Strong<dyn INativeLauncherApps>,
    death: Option<DeathRecipient>,
}

impl Drop for LauncherConnection {
    fn drop(&mut self) {
        if let Some(mut recipient) = self.death.take() {
            let mut binder = self.service.as_binder();
            let _ = binder.unlink_to_death(&mut recipient);
        }
    }
}

struct ClientInner {
    service_name: Option<&'static str>,
    connection: Mutex<Option<LauncherConnection>>,
    next_id: AtomicU64,
}

/// A client is package-bound just like `LauncherApps(Context, UserHandle)`: callers cannot send a
/// request claiming a different `callingPackage` through this API façade.
#[derive(Clone)]
pub struct NativeLauncherAppsClient {
    inner: Arc<ClientInner>,
    package_name: String,
}

impl NativeLauncherAppsClient {
    /// Original captured mService, nullable callback and owner-specific Binder.
    /// Catch/rethrowAsRuntimeException belongs to the Framework API caller.
    pub fn register_dump_callback(&self, callback: Option<&Strong<dyn native_idump_callback_aidl::aidl::android::window::IDumpCallback::IDumpCallback>>)
        -> binder::Result<()> { self.service()?.registerDumpCallback(callback) }
    pub fn unregister_dump_callback(&self, callback: Option<&Strong<dyn native_idump_callback_aidl::aidl::android::window::IDumpCallback::IDumpCallback>>)
        -> binder::Result<()> { self.service()?.unRegisterDumpCallback(callback) }
    /// Construct for an already obtained Binder, used by the system-server Framework host.
    pub fn new(service: Strong<dyn INativeLauncherApps>, package_name: impl Into<String>) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: None,
                connection: Mutex::new(Some(LauncherConnection { id: 0, service, death: None })),
                next_id: AtomicU64::new(1),
            }),
            package_name: package_name.into(),
        }
    }

    /// Lazily obtains `launcherapps` and clears the cached proxy on Binder death.  Reconnection is
    /// not a fallback implementation; it is the normal Framework service-cache death behavior.
    pub fn connect(package_name: impl Into<String>) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: Some(LAUNCHER_APPS_SERVICE_NAME),
                connection: Mutex::new(None),
                next_id: AtomicU64::new(1),
            }),
            package_name: package_name.into(),
        }
    }

    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    pub fn query(&self, request: &NativeLauncherRequest) -> binder::Result<NativeLauncherResult> {
        self.require_calling_package(&request.r#callingPackage)?;
        self.call(|service| service.r#query(request))
    }

    pub fn execute(&self, action: &NativeLauncherAction) -> binder::Result<NativeLauncherResult> {
        self.require_calling_package(&action.r#callingPackage)?;
        self.call(|service| service.r#execute(action))
    }

    pub fn create_launch_token(
        &self,
        request: &NativeLauncherRequest,
    ) -> binder::Result<Option<Strong<dyn INativeLauncherIntentSender>>> {
        self.require_calling_package(&request.r#callingPackage)?;
        self.call(|service| service.r#createLaunchToken(request))
    }

    pub fn register_apps_changed_listener(
        &self,
        listener: Strong<dyn INativeAppsChangedListener>,
    ) -> binder::Result<AppsListenerRegistration> {
        self.call(|service| service.r#registerAppsChangedListener(
            Some(&self.package_name.to_utf16_vec()), &listener))?;
        Ok(AppsListenerRegistration { client: self.clone(), listener: Some(listener) })
    }
    /// Framework LauncherApps.registerCallback's original non-RAII first-listener
    /// IPC. The manager retains its own CallbackMessageHandler list and logical
    /// mAppsChangedListener, including when this service call throws. No return
    /// value's Drop is allowed to invent an unregister at the API call site.
    pub fn add_apps_changed_listener_original(
        &self, package_name: &str, listener: &Strong<dyn INativeAppsChangedListener>) -> binder::Result<()> {
        // Original LauncherApps keeps constructor-captured mService after
        // DEAD_OBJECT; do not enter the unrelated reconnect/clear helper.
        self.service()?.r#registerAppsChangedListener(
            Some(&package_name.to_utf16_vec()), listener)
    }
    /// Original explicit last-callback removal; a failed call does not restore
    /// the manager's already removed callback list or recreate the listener.
    pub fn remove_apps_changed_listener_original(
        &self, listener: &Strong<dyn INativeAppsChangedListener>) -> binder::Result<()> {
        self.service()?.r#unregisterAppsChangedListener(listener)
    }

    /// Original LauncherApps.getActivityList service call. The returned null
    /// slice is still null here; its Framework API caller performs the original
    /// empty-list mapping AFTER the synchronous service reply.
    pub fn launcher_activities_original(&self, package: Option<&[u16]>, user: i32)
        -> binder::Result<Option<Vec<Option<NativeActivityInfo>>>> {
        self.service()?.getLauncherActivities(
            Some(&self.package_name.to_utf16_vec()), package, user)
    }
    /// Original resolveLauncherActivityInternal, not the generic query facade.
    /// Only Intent.getComponent crosses this IPC; other Intent state is neither
    /// rebuilt nor discarded by an APP projection.
    pub fn resolve_launcher_activity_original(&self, component: Option<&NativeComponent>, user: i32)
        -> binder::Result<Option<NativeActivityInfo>> {
        self.service()?.resolveLauncherActivityInternal(
            Some(&self.package_name.to_utf16_vec()), component, user)
    }
    /// Original selected isPackageEnabled, keeping nullable package and signed user.
    pub fn is_package_enabled_original(&self, package: Option<&[u16]>, user: i32)
        -> binder::Result<bool> {
        self.service()?.isPackageEnabled(
            Some(&self.package_name.to_utf16_vec()), package, user)
    }
    /// Original selected component check; this is not a PackageManager re-query.
    pub fn is_activity_enabled_original(&self, component: Option<&NativeComponent>, user: i32)
        -> binder::Result<bool> {
        self.service()?.isActivityEnabled(
            Some(&self.package_name.to_utf16_vec()), component, user)
    }
    /// Original service-generated ApplicationInfo from the SAME Computer result.
    pub fn application_info_original(&self, package: Option<&[u16]>, flags: i32, user: i32)
        -> binder::Result<Option<NativeApplicationInfo>> {
        self.service()?.getApplicationInfo(
            Some(&self.package_name.to_utf16_vec()), package, flags, user)
    }
    /// Original loader discovery of shortcut configuration activities, with no
    /// APP activity launch or shortcut-write functionality made a dependency.
    pub fn shortcut_config_activities_original(&self, package: Option<&[u16]>, user: i32)
        -> binder::Result<Option<Vec<Option<NativeActivityInfo>>>> {
        self.service()?.getShortcutConfigActivities(
            Some(&self.package_name.to_utf16_vec()), package, user)
    }
    /// Original LauncherApps.getAllPackageInstallerSessions service result.
    pub fn all_sessions_original(&self) -> binder::Result<Vec<NativeInstallSessionInfo>> {
        self.service()?.getAllSessions(Some(&self.package_name.to_utf16_vec()))
    }

    /// Original hasShortcutHostPermission, on the constructor-captured service.
    pub fn has_shortcut_host_permission_original(&self) -> binder::Result<bool> {
        self.service()?.hasShortcutHostPermission(Some(&self.package_name.to_utf16_vec()))
    }
    /// Original selected default ShortcutQuery with only queryFlags changed.
    /// The service keeps the complete original ShortcutInfo Parcelable value.
    pub fn shortcuts_original(&self, flags: i32, user: i32) -> binder::Result<Vec<
        native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::NativeShortcutInfo::NativeShortcutInfo>> {
        let query = NativeShortcutQuery { queryFlags: flags, ..NativeShortcutQuery::default() };
        self.service()?.getShortcuts(Some(&self.package_name.to_utf16_vec()), &query, user)
    }

    /// Original direct PackageInstaller.SessionCallbackDelegate Binder, without
    /// the unrelated legacy installer-listener bridge or a second callback ID.
    pub fn register_package_installer_callback_original(&self, package: &[u16], callback: &Strong<dyn
        native_package_installer_aidl::aidl::com::android::server::pm::nativepackageinstaller::
            INativePackageInstallerCallback::INativePackageInstallerCallback>) -> binder::Result<()> {
        self.service()?.registerPackageInstallerCallback(Some(package), callback)
    }

    pub fn register_shortcut_change_callback(
        &self,
        query: &NativeShortcutQuery,
        listener: Strong<dyn INativeShortcutChangeListener>,
    ) -> binder::Result<ShortcutListenerRegistration> {
        self.call(|service| {
            service.r#registerShortcutChangeCallback(&self.package_name, query, &listener)
        })?;
        Ok(ShortcutListenerRegistration { client: self.clone(), listener: Some(listener) })
    }

    pub fn register_installer_session_listener(
        &self,
        listener: Strong<dyn INativeInstallerSessionListener>,
    ) -> binder::Result<InstallerListenerRegistration> {
        self.call(|service| {
            service.r#registerInstallerSessionListener(&self.package_name, &listener)
        })?;
        Ok(InstallerListenerRegistration { client: self.clone(), listener: Some(listener) })
    }

    fn require_calling_package(&self, package_name: &str) -> binder::Result<()> {
        if package_name == self.package_name {
            Ok(())
        } else {
            Err(illegal_argument("LauncherApps callingPackage mismatch"))
        }
    }

    fn service(&self) -> binder::Result<Strong<dyn INativeLauncherApps>> {
        if let Some(connection) = lock(&self.inner.connection).as_ref() {
            return Ok(connection.service.clone());
        }
        let name = self.inner.service_name.ok_or(StatusCode::DEAD_OBJECT)?;
        let service = binder::get_interface::<dyn INativeLauncherApps>(name)?;
        self.install(service)
    }

    fn install(
        &self,
        service: Strong<dyn INativeLauncherApps>,
    ) -> binder::Result<Strong<dyn INativeLauncherApps>> {
        // Serialize the empty-check and death-link install. Otherwise two first callers can each
        // link a recipient while only one recipient is retained in the service cache.
        let mut connection = lock(&self.inner.connection);
        if let Some(existing) = connection.as_ref() {
            return Ok(existing.service.clone());
        }
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let mut binder = service.as_binder();
        let remote = binder.is_remote();
        let mut death = if remote {
            let weak = Arc::downgrade(&self.inner);
            let mut recipient = DeathRecipient::new(move || {
                let Some(inner) = weak.upgrade() else { return };
                let removed = {
                    let mut connection = lock(&inner.connection);
                    if connection.as_ref().map(|connection| connection.id) == Some(id) {
                        connection.take()
                    } else {
                        None
                    }
                };
                // Unlink/drop outside the cache mutex so Binder cleanup cannot re-enter it.
                drop(removed);
            });
            binder.link_to_death(&mut recipient)?;
            Some(recipient)
        } else {
            None
        };
        // Close the link-before-cache race. The death callback waits on `connection`; after the
        // record is installed it can remove exactly this generation by ID.
        if remote {
            if let Err(error) = binder.ping_binder() {
                if let Some(recipient) = death.as_mut() {
                    let _ = binder.unlink_to_death(recipient);
                }
                return Err(error.into());
            }
        }
        *connection = Some(LauncherConnection { id, service: service.clone(), death });
        Ok(service)
    }

    fn call<T>(
        &self,
        call: impl FnOnce(&Strong<dyn INativeLauncherApps>) -> binder::Result<T>,
    ) -> binder::Result<T> {
        let service = self.service()?;
        let result = call(&service);
        if result
            .as_ref()
            .err()
            .map_or(false, |status| status.transaction_error() == StatusCode::DEAD_OBJECT)
        {
            let removed = lock(&self.inner.connection).take();
            drop(removed);
        }
        result
    }
}

pub struct AppsListenerRegistration {
    client: NativeLauncherAppsClient,
    listener: Option<Strong<dyn INativeAppsChangedListener>>,
}

impl AppsListenerRegistration {
    pub fn unregister(&mut self) -> binder::Result<()> {
        let Some(listener) = self.listener.take() else { return Ok(()) };
        let result = self.client.call(|service| service.r#unregisterAppsChangedListener(&listener));
        if result.is_err() {
            self.listener = Some(listener);
        }
        result
    }
}

impl Drop for AppsListenerRegistration {
    fn drop(&mut self) {
        if let Some(listener) = self.listener.take() {
            let _ = self.client.call(|service| service.r#unregisterAppsChangedListener(&listener));
        }
    }
}

pub struct ShortcutListenerRegistration {
    client: NativeLauncherAppsClient,
    listener: Option<Strong<dyn INativeShortcutChangeListener>>,
}

impl ShortcutListenerRegistration {
    pub fn unregister(&mut self) -> binder::Result<()> {
        let Some(listener) = self.listener.take() else { return Ok(()) };
        let result = self.client.call(|service| {
            service.r#unregisterShortcutChangeCallback(&self.client.package_name, &listener)
        });
        if result.is_err() {
            self.listener = Some(listener);
        }
        result
    }
}

impl Drop for ShortcutListenerRegistration {
    fn drop(&mut self) {
        if let Some(listener) = self.listener.take() {
            let _ = self.client.call(|service| {
                service.r#unregisterShortcutChangeCallback(&self.client.package_name, &listener)
            });
        }
    }
}

pub struct InstallerListenerRegistration {
    client: NativeLauncherAppsClient,
    listener: Option<Strong<dyn INativeInstallerSessionListener>>,
}

impl InstallerListenerRegistration {
    pub fn unregister(&mut self) -> binder::Result<()> {
        let Some(listener) = self.listener.take() else { return Ok(()) };
        let result =
            self.client.call(|service| service.r#unregisterInstallerSessionListener(&listener));
        if result.is_err() {
            self.listener = Some(listener);
        }
        result
    }
}

impl Drop for InstallerListenerRegistration {
    fn drop(&mut self) {
        if let Some(listener) = self.listener.take() {
            let _ =
                self.client.call(|service| service.r#unregisterInstallerSessionListener(&listener));
        }
    }
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
