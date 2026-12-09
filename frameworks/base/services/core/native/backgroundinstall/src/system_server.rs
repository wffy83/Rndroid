// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production composition for Android 14 BackgroundInstallControlService.
//!
//! The original service starts at SystemServer's `StartBackgroundInstallControlService` point,
//! after Shortcut/LauncherApps/CrossProfileApps/People/MediaMetrics and before MediaProjection.
//! It owns one foreground-priority `ServiceThread`; it has no boot phase, DeviceConfig listener,
//! User lifecycle callback, executor, or Binder-death registry of its own.

use crate::binder_service::{BackgroundInstallLifecycle, NativeBackgroundInstallControlService};
use crate::persistence::BackgroundInstallStore;
use crate::runtime::NativeBackgroundInstallRuntime;
use crate::BACKGROUND_INSTALL_CONTROL_SERVICE_NAME;
use binder::Strong;
use native_background_install_control_aidl::aidl::com::android::server::pm::nativebackgroundinstall::INativeBackgroundInstallControl::INativeBackgroundInstallControl;
use std::path::PathBuf;
use std::sync::Arc;

/// The original Binder caller captured before BIC asks the live Package authority for a
/// caller-visible query.  BIC itself adds no permission gate or identity clear to that path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackgroundInstallBinderCaller {
    pub uid: i32,
    pub pid: i32,
}

/// Exact package-install source fields consumed by `handlePackageAdd`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackgroundInstallInstallSource {
    pub installing_package_name: Option<String>,
    pub initiating_package_name: Option<String>,
}

/// Owned copy of the one UsageStats event fields observed by BIC's Java Handler message.
///
/// UsageStats must copy these fields while its event is live and call the listener synchronously;
/// BIC intentionally queues the copy onto its own ServiceThread rather than re-entering
/// UsageStats under the source listener lock.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackgroundInstallUsageEvent {
    pub user_id: i32,
    pub event_type: i32,
    pub package_name: Option<String>,
    pub timestamp_millis: i64,
    pub instance_id: i32,
}

/// Live Package authority reads and the PackageManagerInternal.PackageList observer edge.
///
/// Every method must query/attach the restored Package owner.  This is deliberately not a
/// Package-state snapshot or local registry: BIC neither owns installation source nor caller
/// visibility, and it cannot replace Package's subscription/death behavior.
pub trait BackgroundInstallPackageEffects: Send + Sync {
    /// Java `PackageManager.getInstalledPackagesAsUser(flags, userId)` under the BIC Binder
    /// caller's identity.  Return names in the original PackageInfo list order, after Package has
    /// applied user/cross-user/visibility/flag policy.
    fn installed_package_names_for_background_install(
        &self,
        caller: BackgroundInstallBinderCaller,
        flags: i64,
        user_id: i32,
    ) -> Result<Vec<String>, String>;

    /// Java `getApplicationInfoAsUser(packageName, flags=0, userId).createTimestamp`.  `None`
    /// is the caught NameNotFoundException path; an error is an unavailable live Package owner
    /// and must not classify the install as background.
    fn application_create_timestamp_millis(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<i64>, String>;

    /// Java `PackageManager.getInstallSourceInfo(packageName)` from BIC's system Context.  `None`
    /// is its caught NameNotFoundException path.
    fn install_source_for_system_server(
        &self,
        package_name: &str,
    ) -> Result<Option<BackgroundInstallInstallSource>, String>;

    /// Java debug-only `getPackageInfo(packageName, MATCH_ALL)` from BIC's system Context under
    /// the original Binder caller.  `None` is NameNotFoundException; it must not manufacture a
    /// result for an absent/invisible package.
    fn package_name_for_match_all_system_user(
        &self,
        caller: BackgroundInstallBinderCaller,
        package_name: &str,
        match_all_flags: i64,
    ) -> Result<Option<String>, String>;

    /// `PackageManagerInternal.getPackageList(observer)`.  The returned subscription keeps the
    /// exact observer alive (as PackageList/PackageObserverHelper do) and unregisters it during
    /// Native host teardown; it must not synthesize an initial package-added pass.
    fn register_package_event_listener(
        &self,
        listener: Arc<dyn BackgroundInstallPackageEventListener>,
    ) -> Result<Box<dyn BackgroundInstallPackageEventSubscription>, String>;
}

/// PermissionManagerServiceInternal's `checkPermission(installer, INSTALL_PACKAGES, userId)`.
/// `None` is significant: AOSP passes the nullable installing package name through, and the
/// Permission owner decides the ordinary denied result.
pub trait BackgroundInstallPermissionEffects: Send + Sync {
    fn has_install_packages_permission(
        &self,
        package_name: Option<&str>,
        user_id: i32,
    ) -> Result<bool, String>;
}

/// `UsageStatsManagerInternal.registerListener` source.  There is no BIC-owned UsageStats cache
/// and no callback thread: UsageStats invokes this listener at its normal source edge.
pub trait BackgroundInstallUsageStatsEffects: Send + Sync {
    fn register_usage_event_listener(
        &self,
        listener: Arc<dyn BackgroundInstallUsageEventListener>,
    ) -> Result<Box<dyn BackgroundInstallUsageEventSubscription>, String>;
}

/// The callback shape of UsageStatsManagerInternal.UsageEventListener.
pub trait BackgroundInstallUsageEventListener: Send + Sync {
    fn on_usage_event(&self, event: BackgroundInstallUsageEvent);
}

/// The PackageManagerInternal.PackageListObserver subset BIC implements.  PackageChanged is
/// deliberately absent because API-34 BIC overrides only added and removed.
pub trait BackgroundInstallPackageEventListener: Send + Sync {
    fn on_package_added(&self, package_name: &str, uid: i32);
    fn on_package_removed(&self, package_name: &str, uid: i32);
}

/// Source-owned unregister token.  API-34 system_server keeps both registrations for process
/// life; Native uses this only for deterministic host teardown, never for a normal user stop.
pub trait BackgroundInstallUsageEventSubscription: Send + Sync {
    fn unregister(self: Box<Self>) -> Result<(), String>;
}

/// Source-owned PackageList observer token; see [`BackgroundInstallUsageEventSubscription`].
pub trait BackgroundInstallPackageEventSubscription: Send + Sync {
    fn unregister(self: Box<Self>) -> Result<(), String>;
}

/// `Build.IS_DEBUGGABLE` is supplied as a build fact; this remains only the `SystemProperties`
/// read used by the APCT debug test.  BIC has no AOSP DeviceConfig property or listener.
pub trait BackgroundInstallProperties: Send + Sync {
    /// `debug.transparency.bg-install-apps`, or `None` for an absent property.
    fn debug_background_install_apps(&self) -> Result<Option<String>, String>;
}

/// Android wall/uptime clocks used in `createTimestamp` conversion.
pub trait BackgroundInstallClock: Send + Sync {
    fn current_time_millis(&self) -> i64;
    fn uptime_millis(&self) -> i64;
}

/// BIC's existing system-server Slog path.  Diagnostics never become a policy fallback.
pub trait BackgroundInstallDiagnostics: Send + Sync {
    fn diagnostic(&self, message: &str);
}

/// All mandatory production dependencies.  There are intentionally no optional/mock/default
/// authorities: missing Package, Permission, UsageStats, property, clock, or diagnostic paths
/// prevent construction or fail closed at the exact operation.
pub struct NativeBackgroundInstallControlSystemServerDependencies {
    /// Android `/data` root.  The service lazily reads `/data/system/bic/states` only on first
    /// query/add/remove, just like API 34.
    pub data_root: PathBuf,
    pub package: Arc<dyn BackgroundInstallPackageEffects>,
    pub permission: Arc<dyn BackgroundInstallPermissionEffects>,
    pub usage_stats: Arc<dyn BackgroundInstallUsageStatsEffects>,
    pub properties: Arc<dyn BackgroundInstallProperties>,
    pub clock: Arc<dyn BackgroundInstallClock>,
    pub diagnostics: Arc<dyn BackgroundInstallDiagnostics>,
    pub debuggable_build: bool,
}

/// One unregistered BIC authority.  It owns the original `BackgroundInstallControlService`
/// ServiceThread and UsageStats listener.  The host must register its Binder under
/// `background_install_control` with `SystemService.publishBinderService`'s default
/// `allowIsolated=false` and `DUMP_FLAG_PRIORITY_DEFAULT`, immediately call
/// [`Self::on_binder_published`], and retain it through process shutdown.  If Package's
/// PackageList edge is not ready at that point, the host must later retry
/// [`Self::attach_package_event_listener`] rather than retracting the published authority.
#[must_use = "the host must publish BIC and then attach the PackageList observer"]
pub struct UnpublishedNativeBackgroundInstallControlService {
    binder: Strong<dyn INativeBackgroundInstallControl>,
    runtime: Arc<NativeBackgroundInstallRuntime>,
    package: Arc<dyn BackgroundInstallPackageEffects>,
    lifecycle: Arc<BackgroundInstallLifecycle>,
}

impl UnpublishedNativeBackgroundInstallControlService {
    /// The one AOSP Context service name for host registration.
    pub fn service_name() -> &'static str {
        BACKGROUND_INSTALL_CONTROL_SERVICE_NAME
    }

    /// Releases the Binder exactly once for `ServiceManager.addService`.  This corresponds to
    /// `publishBinderService` at the beginning of `BackgroundInstallControlService.onStart`.
    pub fn release_binder_for_publication(
        &self,
    ) -> Result<Strong<dyn INativeBackgroundInstallControl>, String> {
        self.lifecycle.release_binder_for_publication()?;
        Ok(self.binder.clone())
    }

    /// Must be called immediately after successful Binder registration.  It records publication
    /// first, then performs API-34's following `getPackageList(observer)` edge.  The latter has
    /// no initial replay.  A registration failure is surfaced to the host, but does not revoke
    /// the Binder that AOSP has already published or make its query path wait for a local
    /// readiness bit.  The host can retry only the narrow Package attachment with
    /// [`Self::attach_package_event_listener`].
    pub fn on_binder_published(&self) -> Result<(), String> {
        self.lifecycle.mark_published()?;
        self.attach_package_event_listener()
    }

    /// Retries only the PackageManagerInternal.PackageList observer edge after an explicit
    /// source-attachment error.  This cannot publish a second Binder, synthesize an initial
    /// package pass, or replace Package as the event authority.  A successful attachment is
    /// one-shot; a failed one leaves the already-published service callable exactly as the
    /// publish-before-observer interval in API 34.
    pub fn attach_package_event_listener(&self) -> Result<(), String> {
        self.lifecycle.require_published()?;
        let listener: Arc<dyn BackgroundInstallPackageEventListener> =
            Arc::new(self.runtime.event_sink());
        let subscription = self
            .package
            .register_package_event_listener(listener)
            .map_err(|error| format!("register PackageList observer: {error}"))?;
        self.lifecycle.install_package_subscription(subscription)
    }

    /// Releases source registrations and stops/joins BIC's one ServiceThread.  API-34 does not
    /// stop this service during a normal boot/user transition; this edge exists only for Native
    /// host shutdown and must run before the system_server Binder pool is dismantled.
    pub fn shutdown(&self) -> Result<(), String> {
        let (package_subscription, usage_subscription) = self.lifecycle.begin_shutdown()?;
        let mut errors = Vec::new();
        if let Some(subscription) = package_subscription {
            if let Err(error) = subscription.unregister() {
                errors.push(format!("unregister PackageList observer: {error}"));
            }
        }
        if let Some(subscription) = usage_subscription {
            if let Err(error) = subscription.unregister() {
                errors.push(format!("unregister UsageStats listener: {error}"));
            }
        }
        if let Err(error) = self.runtime.shutdown() {
            errors.push(error);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    /// Exact owner thread name for topology validation; no other BIC thread exists.
    pub fn handler_thread_name(&self) -> &'static str {
        crate::runtime::BACKGROUND_INSTALL_CONTROL_THREAD_NAME
    }
}

/// Builds the sole production BIC owner.
///
/// `InjectorImpl.getLooper()` starts the ServiceThread before `registerListener`; reproducing
/// that order ensures a synchronous first UsageStats callback can already enqueue its typed
/// event.  State-file reading remains lazy and no boot/user lifecycle hook is invented because
/// API 34 has none for this service.
pub fn compose_native_background_install_control(
    dependencies: NativeBackgroundInstallControlSystemServerDependencies,
) -> Result<UnpublishedNativeBackgroundInstallControlService, String> {
    let NativeBackgroundInstallControlSystemServerDependencies {
        data_root,
        package,
        permission,
        usage_stats,
        properties,
        clock,
        diagnostics,
        debuggable_build,
    } = dependencies;
    if !data_root.is_absolute() {
        return Err(
            "BackgroundInstallControlService requires an absolute Android data root".to_owned(),
        );
    }

    let runtime = Arc::new(NativeBackgroundInstallRuntime::new(
        BackgroundInstallStore::for_data_root(&data_root),
        package.clone(),
        permission,
        properties,
        clock,
        diagnostics,
        debuggable_build,
    )?);
    let usage_listener: Arc<dyn BackgroundInstallUsageEventListener> =
        Arc::new(runtime.event_sink());
    let usage_subscription = match usage_stats.register_usage_event_listener(usage_listener) {
        Ok(subscription) => subscription,
        Err(error) => {
            let _ = runtime.shutdown();
            return Err(format!("register UsageStats listener: {error}"));
        }
    };
    let lifecycle = Arc::new(BackgroundInstallLifecycle::new(usage_subscription));
    let binder =
        NativeBackgroundInstallControlService::from_runtime(runtime.clone(), lifecycle.clone())
            .into_binder();
    Ok(UnpublishedNativeBackgroundInstallControlService {
        binder,
        runtime,
        package,
        lifecycle,
    })
}
