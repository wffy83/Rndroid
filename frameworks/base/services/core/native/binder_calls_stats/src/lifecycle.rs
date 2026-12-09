// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! System-server composition for the original BinderCallsStatsService lifecycle.
//!
//! The original owner retains the observer, counters and delayed reporting.
//! This module owns only the Java `SettingsObserver` lifetime: it uses the process's one Settings
//! resolver and ContentService endpoint, registers before the first read, dispatches on the
//! existing BackgroundThread Handler, and tears that registration down before its owner state.

#![allow(missing_docs)]

use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverChange, ContentObserverRegistration,
    ContentObserverServiceEndpoint, ContentUri, NativeContentObserverTransport,
};
use binder::binder_impl::{
    Binder as RawBinder, BorrowedParcel, IBinderInternal, InterfaceClass, Remotable,
    TransactionCode,
};
use binder::{Interface, StatusCode};
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::{
    INativeAppOps::INativeAppOps,
    NativeAppOpTarget::NativeAppOpTarget,
};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_content_settings_client::NativeBinderCallsStatsSettingsClient;
use native_framework::native_cached_device_state::CachedDeviceStateReadonly;
use crate::native_battery_stats_device_idle::NativeBatteryStatsDeviceIdleOwner;
use crate::native_binder_calls_stats_service_owner::Lifecycle;
use native_framework::native_background_thread::BackgroundThread;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_package_client::NativePackageClient;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure, PHASE_SYSTEM_SERVICES_READY};
use native_framework::native_binder_calls_stats::{BinderCallStat, CallStatsObserver};
use native_framework::native_handler_runtime::CallbackFailure;
use std::{
    collections::BTreeSet,
    ffi::CStr,
    fs::File,
    io::Write,
    sync::{Arc, Mutex, MutexGuard, Weak},
};

const TAG: &str = "BinderCallsStatsService";
/// Java's `BinderCallsStatsService.SERVICE_NAME`.
pub const BINDER_CALLS_STATS_SERVICE: &str = "binder_calls_stats";
const DUMP_PERMISSION: &str = "android.permission.DUMP";
const PACKAGE_USAGE_STATS_PERMISSION: &str = "android.permission.PACKAGE_USAGE_STATS";
const OP_GET_USAGE_STATS: i32 = 43;
const MODE_ALLOWED: i32 = 0;
const MODE_DEFAULT: i32 = 3;
const BINDER_CALLS_STATS_URI: &str = "content://settings/global/binder_calls_stats";
const PER_USER_RANGE: i32 = 100_000;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn log_error(message: impl AsRef<str>) {
    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG, message.as_ref());
}

impl CallStatsObserver for NativeBatteryStatsDeviceIdleOwner {
    fn note_call_stats(&self, work_source_uid: i32, incremental_call_count: i64,
        stats: Vec<BinderCallStat>) {
        if let Err(error) = self.note_binder_call_stats(work_source_uid, incremental_call_count, stats) {
            // The original CallStatsObserver returns void. Keep the actual delivery failure in logs.
            log_error(format!("BatteryStatsInternal.noteBinderCallStats failed: {error}"));
        }
    }

    fn note_binder_thread_native_ids(&self, tids: &[i32]) -> Result<(), CallbackFailure> {
        Self::note_binder_thread_native_ids(self, tids)
    }
}

/// The public Java Binder has no AIDL transaction surface.  Its only service operation is the
/// inherited `dump` entrypoint; accounting still belongs to the opaque BinderCallsStats owner.
///
/// This deliberately performs the complete available DumpUtils access sequence itself rather
/// than treating the system-server caller as automatically trusted.  In particular, a caller
/// which holds `DUMP` but not `PACKAGE_USAGE_STATS` must receive the latter denial, and a caller
/// with both permissions still has to pass the real AppOps authority for one of its packages.
struct BinderCallsStatsBinderService {
    context: NativeApplicationContext,
}

impl BinderCallsStatsBinderService {
    fn write_denial(
        file: &File,
        pid: i32,
        uid: u32,
        reason: &str,
    ) -> Result<(), StatusCode> {
        let mut output = file;
        writeln!(
            output,
            "Permission Denial: can't dump {BINDER_CALLS_STATS_SERVICE} from from pid={pid}, uid={uid} due to {reason}"
        )
        .map_err(|_| StatusCode::FAILED_TRANSACTION)
    }

    /// Uses AppOpsService's one published legacy Binder and its owner-defined typed extension.
    /// It is the native form of `AppOpsManager.noteOpNoThrow(OP_GET_USAGE_STATS, uid, package)`;
    /// no host-provided permission decision or cached package list can stand in for it.
    fn has_usage_stats_app_op(&self, uid: i32) -> Result<bool, String> {
        let packages = NativePackageClient::connect()
            .map_err(|error| format!("getting PackageManager for DumpUtils: {error:?}"))?
            .ok_or_else(|| "PackageManager unavailable while checking dump usage stats".to_owned())?
            .get_packages_for_uid(
                u32::try_from(uid)
                    .map_err(|_| format!("DumpUtils received negative Android UID {uid}"))?,
            )
            .map_err(|error| format!("getting packages for dump UID {uid}: {error:?}"))?;

        let mut legacy = binder::get_service("appops")
            .ok_or_else(|| "AppOps service unavailable while checking dump usage stats".to_owned())?;
        let extension = legacy
            .get_extension()
            .map_err(|error| format!("getting AppOps native Binder extension: {error:?}"))?
            .ok_or_else(|| "AppOps native Binder extension unavailable".to_owned())?;
        let app_ops = extension
            .into_interface::<dyn INativeAppOps>()
            .map_err(|error| format!("opening AppOps native Binder extension: {error:?}"))?;

        for package in packages {
            let target = NativeAppOpTarget {
                r#uid,
                r#packageName: Some(package.package_name),
                r#attributionTag: None,
            };
            let result = app_ops
                .r#noteOperation(OP_GET_USAGE_STATS, &target, false, Some(""), false)
                .map_err(|error| {
                    format!("noting android:get_usage_stats for dump UID {uid}: {error:?}")
                })?;
            if matches!(result.r#mode, MODE_ALLOWED | MODE_DEFAULT) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Returns false only for a normal DumpUtils denial.  Authority transport failures remain a
    /// real Binder failure rather than becoming a permissive or synthetic denial result.
    fn check_dump_and_usage_stats_permission(&self, file: &File) -> Result<bool, StatusCode> {
        let pid = binder::ThreadState::get_calling_pid();
        let uid = binder::ThreadState::get_calling_uid();
        let has_dump = self
            .context
            .check_calling_or_self_permission(DUMP_PERMISSION)
            .map_err(|error| {
                log_error(format!("checking DUMP permission for BinderCallsStats dump: {error:?}"));
                StatusCode::FAILED_TRANSACTION
            })?
            == 0;
        if !has_dump {
            Self::write_denial(
                file,
                pid,
                uid,
                "missing android.permission.DUMP permission",
            )?;
            return Ok(false);
        }

        // DumpUtils's system-internal bypass applies only after the DUMP permission check.
        if matches!(uid, 0 | 1000 | 1067 | 2000) {
            return Ok(true);
        }

        let has_usage_permission = self
            .context
            .check_calling_or_self_permission(PACKAGE_USAGE_STATS_PERMISSION)
            .map_err(|error| {
                log_error(format!(
                    "checking PACKAGE_USAGE_STATS permission for BinderCallsStats dump: {error:?}"
                ));
                StatusCode::FAILED_TRANSACTION
            })?
            == 0;
        if !has_usage_permission {
            Self::write_denial(
                file,
                pid,
                uid,
                "missing android.permission.PACKAGE_USAGE_STATS permission",
            )?;
            return Ok(false);
        }

        let signed_uid = i32::try_from(uid).map_err(|_| {
            log_error(format!("BinderCallsStats dump UID {uid} exceeds Android signed UID range"));
            StatusCode::FAILED_TRANSACTION
        })?;
        let has_app_op = self.has_usage_stats_app_op(signed_uid).map_err(|error| {
            // DumpUtils does not replace a failed AppOps transaction with an allowed/default
            // mode. Retain its native source diagnostic and propagate the transaction failure.
            log_error(error);
            StatusCode::FAILED_TRANSACTION
        })?;
        if !has_app_op {
            Self::write_denial(
                file,
                pid,
                uid,
                "android:get_usage_stats app-op not allowed",
            )?;
            return Ok(false);
        }
        Ok(true)
    }
}

impl Remotable for BinderCallsStatsBinderService {
    fn get_descriptor() -> &'static str {
        // `BinderCallsStatsService extends Binder` has no application AIDL descriptor.
        ""
    }

    fn on_transact(
        &self,
        _code: TransactionCode,
        _data: &BorrowedParcel<'_>,
        _reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }

    fn on_dump(&self, file: &File, _args: &[&CStr]) -> Result<(), StatusCode> {
        if !self.check_dump_and_usage_stats_permission(file)? {
            return Ok(());
        }

        // Publication and access control are wired here because they are on the required
        // SystemService path.  Rendering (`BinderCallsStats.dump` plus AppIdToPackageMap's fixed
        // system-user snapshot) and shell-command transaction handling are intentionally not
        // represented by a fabricated partial report.  Failing this authorized dump makes that
        // remaining product obligation visible instead of claiming an empty/complete dump.
        log_error("BinderCallsStats dump rendering is not yet attached to the native owner");
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }

    fn get_class() -> InterfaceClass {
        static INIT: std::sync::Once = std::sync::Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            CLASS = Some(InterfaceClass::new::<RawBinder<Self>>());
        });
        // SAFETY: `INIT` serializes the one process-global class construction.
        unsafe { CLASS.expect("BinderCallsStats Binder class initialized") }
    }
}

// The guard serializes Settings callbacks with service teardown.
struct SettingsTarget {
    lifecycle: Arc<Mutex<Option<Weak<Lifecycle>>>>,
    settings: NativeBinderCallsStatsSettingsClient,
}

impl SettingsTarget {
    fn apply_current_value(&self) -> Result<(), String> {
        let lifecycle = lock(&self.lifecycle);
        let Some(lifecycle) = lifecycle.as_ref().and_then(Weak::upgrade) else {
            // A callback already queued before ContentObserverRegistration::drop is allowed to
            // run after release.  Java's released transport has no service callback at that
            // point; likewise, do not recreate one here.
            return Ok(());
        };
        // This is the first statement of SettingsObserver.onChange().  In particular, do not
        // ask Settings for a value when the persist property is nonempty.
        if lifecycle.settings_override_active() {
            return Ok(());
        }
        let value = self
            .settings
            .get()
            .map_err(|error| format!("reading Settings.Global.BINDER_CALLS_STATS: {error}"))?;
        lifecycle.apply_settings(value.as_deref()).map_err(|error| {
            log_error(error);
            "BinderCallsStats owner rejected Settings.Global.BINDER_CALLS_STATS".to_owned()
        })
    }

    fn deactivate(&self) {
        // An in-flight callback completes under this same lock. Later turns see None.
        lock(&self.lifecycle).take();
    }
}

/// Retains the exact one Global setting observer registered by BinderCallsStatsService.
struct SettingsObserver {
    target: Arc<SettingsTarget>,
    registration: Option<ContentObserverRegistration>,
}

impl SettingsObserver {
    fn register_then_read(
        target: Arc<SettingsTarget>,
        content_service: Arc<dyn ContentObserverServiceEndpoint>,
        background_handler: &Handler,
        target_sdk: i32,
    ) -> Result<Self, String> {
        let observed_uri = ContentUri::parse(BINDER_CALLS_STATS_URI)
            .map_err(|error| format!("parsing BinderCallsStats Settings URI: {error}"))?;
        let callback_target = Arc::clone(&target);
        let observer = NativeContentObserverTransport::new(
            allocate_content_observer_id(),
            Some(Arc::new(HandlerExecutor::new(background_handler))),
            Arc::new(move |change: ContentObserverChange| {
                // ContentObserver's API-34 collection delivery can contain several URIs. The
                // original service's Uri overload invokes onChange once for every exact match;
                // keep that behavior rather than treating any Settings URI as this setting.
                for uri in &change.uris {
                    if uri == &observed_uri {
                        if let Err(error) = callback_target.apply_current_value() {
                            // A delivered ContentObserver callback has no result channel.  Keep
                            // the real Content failure visible; never replace it with a cached or
                            // default setting value.
                            log_error(error);
                        }
                    }
                }
            }),
        )
        .map_err(|error| format!("constructing BinderCallsStats SettingsObserver: {error}"))?;
        // The shared client performs Context.getContentResolver().registerContentObserver on the
        // actual system resolver, for USER_SYSTEM and without descendants. Register before the
        // initial read exactly as the Java SettingsObserver constructor does.
        let registration = target
            .settings
            .register_observer(content_service, observer, target_sdk)?;
        let result = target.apply_current_value();
        match result {
            Ok(()) => Ok(Self {
                target,
                registration: Some(registration),
            }),
            Err(error) => {
                // The registration is owned locally until this branch ends, so an initial read
                // failure follows the normal registration release ordering rather than leaking
                // a live observer or silently applying defaults.
                drop(registration);
                Err(error)
            }
        }
    }
}

impl Drop for SettingsObserver {
    fn drop(&mut self) {
        // ContentObserverRegistration first releases its transport and unregisters it. A
        // handler turn that was posted before that release is synchronized by deactivate below.
        drop(self.registration.take());
        self.target.deactivate();
    }
}

/// Pairs the service lifecycle with its existing BackgroundThread Settings registration.
struct BinderCallsStatsOwnerLifecycle {
    lifecycle: Arc<Lifecycle>,
    lifecycle_guard: Arc<Mutex<Option<Weak<Lifecycle>>>>,
    background_handler: Handler,
    phase500_complete: Mutex<bool>,
    settings_observer: Mutex<Option<SettingsObserver>>,
}

impl BinderCallsStatsOwnerLifecycle {
    /// Mirrors `LifeCycle.onStart`: transfers one reference to the existing BackgroundThread
    /// Handler and creates the one original observer/counter owner.  It publishes
    /// `LocalServices.Internal`, then the plain `binder_calls_stats` Binder, and only then runs
    /// the persistent detailed-tracking branch.  It has no Settings read or observer registration
    /// side effect; those occur at phase 500 after mandatory dependencies.
    pub fn on_start(
        context: NativeApplicationContext,
        background_handler: &Handler,
        own_process_uid: i32,
    ) -> Result<Self, String> {
        let lifecycle = Lifecycle::on_start(background_handler.clone(), own_process_uid)?;
        let result = Self {
            lifecycle_guard: Arc::new(Mutex::new(Some(Arc::downgrade(&lifecycle)))),
            lifecycle,
            background_handler: background_handler.clone(),
            phase500_complete: Mutex::new(false),
            settings_observer: Mutex::new(None),
        };

        let binder = RawBinder::new(BinderCallsStatsBinderService { context });
        if let Err(error) = binder::add_service(BINDER_CALLS_STATS_SERVICE, binder.as_binder()) {
            // Java has already published the LocalServices projection at this point.  Preserve
            // that exact partial-publication fact.  Dropping this unreturned Rust lifecycle
            // releases its own handler/counter reference; the LocalServices registry retains its
            // independently published projection exactly as it would after a fatal Java onStart.
            return Err(format!("BinderCallsStatsService Binder publication failed: {error:?}"));
        }
        result.lifecycle.finish_on_start();
        Ok(result)
    }

    /// Completes `LifeCycle.onBootPhase(PHASE_SYSTEM_SERVICES_READY)`: gets the real readonly
    /// CachedDeviceState and BatteryStatsInternal LocalServices, installs the fixed Package
    /// `UPDATE_DEVICE_STATS` trustlist, then registers and initially reads the one Global setting.
    /// No caller-supplied device/battery state, package list, or Settings value is accepted.
    pub fn on_system_services_ready(
        &self,
        settings: NativeBinderCallsStatsSettingsClient,
        content_service: Arc<dyn ContentObserverServiceEndpoint>,
        target_sdk: i32,
    ) -> Result<(), SystemServicePhaseFailure> {
        let mut phase500 = lock(&self.phase500_complete);
        if *phase500 {
            return Err(SystemServicePhaseFailure::Diagnostic("BinderCallsStatsService phase 500 already completed".to_owned()));
        }
        let device = CachedDeviceStateReadonly::get().ok_or_else(|| {
            "CachedDeviceState.Readonly LocalService unavailable at BinderCallsStats phase 500"
                .to_owned()
        }).map_err(SystemServicePhaseFailure::Diagnostic)?;
        let battery = NativeBatteryStatsDeviceIdleOwner::local_service().ok_or_else(|| {
            "BatteryStatsInternal LocalService unavailable at BinderCallsStats phase 500".to_owned()
        }).map_err(SystemServicePhaseFailure::Diagnostic)?;
        let installed = self.lifecycle.set_dependencies(device, battery);
        let installed = match installed {
            Ok(installed) => installed,
            Err(original) => {
                // Java stores the observer before its immediate callback. Keep those leases
                // and that entered lifecycle even when the callback throws; no delayed post.
                *phase500 = true;
                return Err(SystemServicePhaseFailure::Original(original));
            }
        };
        if !installed {
            return Err(SystemServicePhaseFailure::Diagnostic("BinderCallsStats owner rejected phase-500 LocalServices dependencies".to_owned()));
        }
        // setDeviceState/setCallStatsObserver have now transferred the LocalServices leases to
        // the owner and scheduled its initial delayed delivery. A later Package/Settings error
        // cannot be retried by constructing a second observer, so preserve that original
        // partially-entered lifecycle fact instead of advertising a reusable phase call.
        *phase500 = true;

        // This is the fixed API-34 PackageManager query owned by BCS, not a host-generated
        // trustlist. PackageManager has already applied user-0, direct-boot and UPDATE_DEVICE_STATS
        // permission semantics before returning these UIDs.
        let rest = (|| -> Result<(), String> {
        let package_client = NativePackageClient::connect()
            .map_err(|error| format!("connecting PackageManager for BinderCallsStats: {error}"))?
            .ok_or_else(|| "PackageManager unavailable at BinderCallsStats phase 500".to_owned())?;
        let packages = package_client
            .binder_calls_stats_trusted_packages()
            .map_err(|error| format!("querying BinderCallsStats trusted packages: {error}"))?;
        let app_ids = packages
            .into_iter()
            .map(|package| package.uid.rem_euclid(PER_USER_RANGE))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        self.lifecycle.set_trusted_app_ids(&app_ids);
        self.install_settings_observer(settings, content_service, target_sdk)?;
        Ok(())
        })();
        rest.map_err(SystemServicePhaseFailure::Diagnostic)
    }

    /// Installs the exact SettingsObserver only after phase-500's LocalServices and Package
    /// ordering is complete. Kept private so the final host cannot install it with a partial
    /// BinderCallsStats setup.
    fn install_settings_observer(
        &self,
        settings: NativeBinderCallsStatsSettingsClient,
        content_service: Arc<dyn ContentObserverServiceEndpoint>,
        target_sdk: i32,
    ) -> Result<(), String> {
        let mut observer_slot = lock(&self.settings_observer);
        if observer_slot.is_some() {
            return Err("BinderCallsStatsService SettingsObserver already registered".to_owned());
        }
        let target = Arc::new(SettingsTarget {
            lifecycle: Arc::clone(&self.lifecycle_guard),
            settings,
        });
        let observer = SettingsObserver::register_then_read(
            Arc::clone(&target),
            content_service,
            &self.background_handler,
            target_sdk,
        )?;
        // Store the observer only after the initial original onChange completed.
        *observer_slot = Some(observer);
        Ok(())
    }
}

impl Drop for BinderCallsStatsOwnerLifecycle {
    fn drop(&mut self) {
        // Drop registration before freeing the owner. SettingsObserver synchronizes any
        // already-posted BackgroundThread callback before its target is deactivated.
        drop(lock(&self.settings_observer).take());
        lock(&self.lifecycle_guard).take();
    }
}

struct SystemServicesReadyInputs {
    settings: NativeBinderCallsStatsSettingsClient,
    content_service: Arc<dyn ContentObserverServiceEndpoint>,
    target_sdk: i32,
}

/// Native form of `BinderCallsStatsService.LifeCycle`.
///
/// Construction retains only the same system Context and process-shared `android.bg` Handler
/// source used by the Java lifecycle. The ContentResolver/ContentService Settings path is attached
/// later, once its original owners exist; it is never replaced with a host-provided setting value
/// or callback policy.
pub struct BinderCallsStatsLifecycle {
    context: NativeApplicationContext,
    background_handler: Handler,
    owner: Mutex<Option<BinderCallsStatsOwnerLifecycle>>,
    system_services_ready_inputs: Mutex<Option<SystemServicesReadyInputs>>,
}

impl BinderCallsStatsLifecycle {
    /// Creates the unstarted lifecycle around the existing system Context and the one shared
    /// `android.bg` thread. No Binder, LocalServices, Package, Settings, or ContentService action
    /// occurs until the corresponding original lifecycle callback.
    pub fn new(
        context: NativeApplicationContext,
        android_background_thread: &BackgroundThread,
    ) -> Self {
        Self {
            context,
            background_handler: android_background_thread.handler(),
            owner: Mutex::new(None),
            system_services_ready_inputs: Mutex::new(None),
        }
    }

    /// Supplies the real Context Settings attachment after ContentService and Settings have been
    /// constructed, but before `PHASE_SYSTEM_SERVICES_READY`. This is a narrow owner input, not a
    /// host-side Settings read, trustlist, or observer substitute.
    pub fn attach_system_services_ready_inputs(
        &self,
        settings: NativeBinderCallsStatsSettingsClient,
        content_service: Arc<dyn ContentObserverServiceEndpoint>,
        target_sdk: i32,
    ) -> Result<(), String> {
        let mut inputs = lock(&self.system_services_ready_inputs);
        if inputs.is_some() {
            return Err(
                "BinderCallsStatsService system-services-ready inputs already attached".to_owned(),
            );
        }
        *inputs = Some(SystemServicesReadyInputs {
            settings,
            content_service,
            target_sdk,
        });
        Ok(())
    }
}

impl SystemService for BinderCallsStatsLifecycle {
    fn name(&self) -> &'static str {
        "com.android.server.BinderCallsStatsService$LifeCycle"
    }

    fn on_start(&self) -> Result<(), String> {
        let mut owner = lock(&self.owner);
        if owner.is_some() {
            return Err("BinderCallsStatsService onStart called more than once".to_owned());
        }
        extern "C" {
            fn getuid() -> u32;
        }
        let own_process_uid = i32::try_from(unsafe { getuid() })
            .map_err(|_| "system_server UID exceeds Android signed UID range".to_owned())?;
        let started = BinderCallsStatsOwnerLifecycle::on_start(
            self.context.clone(),
            &self.background_handler,
            own_process_uid,
        )?;
        *owner = Some(started);
        Ok(())
    }

    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.on_boot_phase_typed(phase).map_err(|failure| match failure {
            SystemServicePhaseFailure::Diagnostic(text) => text,
            SystemServicePhaseFailure::Original(original) => original.to_string(),
        })
    }

    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        if phase != PHASE_SYSTEM_SERVICES_READY {
            return Ok(());
        }
        let inputs = lock(&self.system_services_ready_inputs)
            .take()
            .ok_or_else(|| {
                "BinderCallsStatsService phase 500 requires the real Settings/ContentService attachment"
                    .to_owned()
            }).map_err(SystemServicePhaseFailure::Diagnostic)?;
        let owner = lock(&self.owner);
        let owner = owner.as_ref().ok_or_else(|| {
            "BinderCallsStatsService phase 500 arrived before onStart".to_owned()
        }).map_err(SystemServicePhaseFailure::Diagnostic)?;
        owner.on_system_services_ready(inputs.settings, inputs.content_service, inputs.target_sdk)
    }
}
