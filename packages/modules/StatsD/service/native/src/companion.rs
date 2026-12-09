// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StatsCompanionService's original statsd readiness, alarm and restart lifecycle.

use super::StatsManagerService;
use crate::host::{
    HostAlarmListener, HostAlarmManager, HostBroadcastDelivery, HostDeviceConfigProperties,
    HostDeviceConfigRegistration, HostHandler, HostPackageInfo, HostReceiver, HostThread, HostWakeLock,
    StatsHost, PACKAGE_RECEIVER, SHUTDOWN_RECEIVER, USER_RECEIVER,
};
use binder::binder_impl::IBinderInternal;
use binder::unstable_api::{AIBinder, AsNative};
use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, ParcelFileDescriptor,
    Status, Strong,
};
use native_package_broadcast_codec::install_broadcast_consumer::{
    PackageInstallDecodedBroadcastExtras, PackageInstallUserBroadcastPayloadCodec,
};
use native_package_broadcast_codec::system_data_loader_removal_consumer::{
    PackageSystemDataLoaderRemovalDecodedBroadcastExtras,
    PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec,
};
use statsd_aidl::aidl::android::os::{
    IStatsCompanionService::{BnStatsCompanionService, IStatsCompanionService},
    IStatsd::IStatsd,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, CString};
use std::fs::File;
use std::io::Write;
use std::os::fd::FromRawFd;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

const TAG: &str = "StatsCompanionService";
const STATSD_SERVICE: &str = "stats";
const STATSD_JAVA_NAMESPACE: &str = "statsd_java";
const AID_STATSD: u32 = 1066;
const USER_ALL: i32 = -1;
const USER_SYSTEM: i32 = 0;
const PERMISSION_GRANTED: i32 = 0;
const MILLIS_IN_A_DAY: u64 = 86_400_000;
const DEATH_THRESHOLD: usize = 10;
const CONFIG_DIR: &str = "/data/misc/stats-service";

const ACTION_PACKAGE_REPLACED: &str = "android.intent.action.PACKAGE_REPLACED";
const ACTION_PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
const ACTION_PACKAGE_REMOVED: &str = "android.intent.action.PACKAGE_REMOVED";
const ACTION_USER_INITIALIZE: &str = "android.intent.action.USER_INITIALIZE";
const ACTION_USER_REMOVED: &str = "android.intent.action.USER_REMOVED";
const ACTION_REBOOT: &str = "android.intent.action.REBOOT";
const ACTION_SHUTDOWN: &str = "android.intent.action.ACTION_SHUTDOWN";
const ACTION_STATSD_STARTED: &str = "android.app.action.STATSD_STARTED";
const FLAG_RECEIVER_FOREGROUND: u32 = 0x1000_0000;
const FLAG_RECEIVER_INCLUDE_BACKGROUND: u32 = 0x0100_0000;
const THREAD_PRIORITY_BACKGROUND: i32 = 10;
const THREAD_PRIORITY_DEFAULT: i32 = 0;

pub(crate) fn log(priority: i32, message: &str) {
    let message = CString::new(message)
        .unwrap_or_else(|_| CString::new("invalid log message").unwrap());
    unsafe { __android_log_write(priority, b"StatsCompanionService\0".as_ptr().cast(), message.as_ptr()); }
}

extern "C" {
    fn __android_log_write(priority: i32, tag: *const c_char, text: *const c_char) -> i32;
}

#[derive(Clone, Copy)]
enum AlarmKind {
    Pull,
    Periodic,
}

extern "C" {
    fn native_statsd_update_properties(
        binder: *mut AIBinder,
        properties: *const StatsdPropertyView,
        count: usize,
    ) -> i32;
}

#[repr(C)]
struct StatsdPropertyView {
    property: *const u8,
    property_length: usize,
    value: *const u8,
    value_length: usize,
    value_present: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}

struct ReadyRegistration {
    id: u64,
    binder: binder::SpIBinder,
    receivers: Vec<HostReceiver>,
    _death: Option<DeathRecipient>,
    active: bool,
}

#[derive(Default)]
struct State {
    statsd: Option<Strong<dyn IStatsd>>,
    registrations: Vec<ReadyRegistration>,
    // DeviceConfig's static listener registry is not unwound by StatsdDeathRecipient in API 34.
    device_config_registrations: Vec<HostDeviceConfigRegistration>,
    death_times: BTreeSet<u64>,
    deleted_files: BTreeMap<u64, String>,
}

struct Inner {
    host: StatsHost,
    _handler: HostHandler,
    alarm_manager: Option<HostAlarmManager>,
    manager: Mutex<Option<StatsManagerService>>,
    alarms: Mutex<(Option<HostAlarmListener>, Option<HostAlarmListener>)>,
    state: Arc<Mutex<State>>,
    boot_completed: AtomicBool,
    next_registration: AtomicU64,
}

impl Inner {
    fn manager(&self) -> binder::Result<StatsManagerService> {
        lock(&self.manager).clone().ok_or_else(|| {
            illegal_state("StatsManagerService was not attached before StatsCompanion readiness")
        })
    }

    fn current_statsd(&self) -> Option<Strong<dyn IStatsd>> {
        lock(&self.state).statsd.clone()
    }

    fn set_alarm(&self, kind: AlarmKind, timestamp_ms: i64) -> binder::Result<()> {
        let manager = self.alarm_manager.as_ref().ok_or_else(|| {
            Status::new_exception_str(ExceptionCode::NULL_POINTER, Some("AlarmManager is null"))
        })?;
        let listener = match kind {
            AlarmKind::Pull => lock(&self.alarms).0.clone(),
            AlarmKind::Periodic => lock(&self.alarms).1.clone(),
        }
        .ok_or_else(|| illegal_state("StatsCompanion alarm listener is unavailable"))?;
        let tag = match kind {
            AlarmKind::Pull => "StatsCompanionService.pull",
            AlarmKind::Periodic => "StatsCompanionService.periodic",
        };
        let _identity = self.host.clear_calling_identity();
        listener.set_exact_elapsed_realtime(manager, &self._handler, timestamp_ms, tag)
    }

    fn cancel_alarm(&self, kind: AlarmKind) -> binder::Result<()> {
        let manager = self.alarm_manager.as_ref().ok_or_else(|| {
            Status::new_exception_str(ExceptionCode::NULL_POINTER, Some("AlarmManager is null"))
        })?;
        let listener = match kind {
            AlarmKind::Pull => lock(&self.alarms).0.clone(),
            AlarmKind::Periodic => lock(&self.alarms).1.clone(),
        }
        .ok_or_else(|| illegal_state("StatsCompanion alarm listener is unavailable"))?;
        let _identity = self.host.clear_calling_identity();
        listener.cancel(manager)
    }

    fn alarm_fired(host: &StatsHost, state: &Mutex<State>, kind: AlarmKind) -> binder::Result<()> {
        let Some(statsd) = lock(state).statsd.clone() else {
            log(5, match kind {
                AlarmKind::Pull => "Could not access statsd to inform it of pulling alarm firing.",
                AlarmKind::Periodic => "Could not access statsd to inform it of periodic alarm firing.",
            });
            return Ok(());
        };
        let tag = match kind {
            AlarmKind::Pull => {
                "com.android.server.stats.StatsCompanionService.PullingAlarmListener"
            }
            AlarmKind::Periodic => {
                "com.android.server.stats.StatsCompanionService.PeriodicAlarmListener"
            }
        };
        // super Thread() precedes the subclass WakeLock construction. The private field
        // slot is assigned before start; neither construction nor acquire runs the body.
        let wake_lock_slot: Arc<Mutex<Option<Arc<HostWakeLock>>>> = Arc::new(Mutex::new(None));
        let body_wake_lock = wake_lock_slot.clone();
        let body_host = host.clone();
        let thread = HostThread::create(host, move || {
            let wake_lock = lock(&body_wake_lock).as_ref().expect("constructed mWl").clone();
            let call = match kind {
                AlarmKind::Pull => statsd.informPollAlarmFired(),
                AlarmKind::Periodic => statsd.informAlarmForSubscriberTriggeringFired(),
            };
            let result = match call {
                Err(error) if body_host.is_remote_aidl_exception(&error) => {
                    log(5, match kind {
                        AlarmKind::Pull => "Failed to inform statsd of pulling alarm firing.",
                        AlarmKind::Periodic => "Failed to inform statsd of periodic alarm firing.",
                    });
                    Ok(())
                }
                other => other,
            };
            // Java finally: a release failure replaces a pending Runnable exception.
            wake_lock.release()?;
            result
        })?;
        let wake_lock = Arc::new(HostWakeLock::create(host, tag)?);
        *lock(&wake_lock_slot) = Some(wake_lock.clone());
        wake_lock.acquire()?;
        thread.start()
    }

    fn enforce_statsd(&self) -> binder::Result<()> {
        let my_pid = unsafe { libc::getpid() };
        if self.host.calling_pid() == my_pid || self.host.calling_uid() as u32 == AID_STATSD {
            Ok(())
        } else {
            Err(security("Not allowed to access StatsCompanion"))
        }
    }

    fn ready_broadcast(&self) -> binder::Result<()> {
        self.host.send_broadcast(ACTION_STATSD_STARTED, FLAG_RECEIVER_INCLUDE_BACKGROUND,
            USER_SYSTEM, &["android.permission.DUMP"])
    }

    fn update_properties(&self, properties: HostDeviceConfigProperties) -> binder::Result<()> {
        if properties.is_empty() {
            return Ok(());
        }
        let Some(statsd) = self.current_statsd() else {
            log(5, "Could not access statsd to update statsd_java properties");
            return Ok(());
        };
        let properties = properties.into_iter().collect::<Vec<_>>();
        let views = properties
            .iter()
            .map(|(property, value)| StatsdPropertyView {
                property: property.as_ptr(),
                property_length: property.len(),
                value: value
                    .as_ref()
                    .map_or(std::ptr::null(), |value| value.as_ptr()),
                value_length: value.as_ref().map_or(0, String::len),
                value_present: value.is_some(),
            })
            .collect::<Vec<_>>();
        let mut binder = statsd.as_binder();
        let status = unsafe {
            native_statsd_update_properties(binder.as_native_mut(), views.as_ptr(), views.len())
        };
        if status != 0 {
            let error = Status::from_ndk_fields(binder::ExceptionCode::TRANSACTION_FAILED as i32,
                status, 0, None, None);
            if self.host.is_remote_aidl_exception(&error) {
                log(5, "Failed to inform statsd of updated statsd_java properties");
            } else { return Err(error); }
        }
        Ok(())
    }

    fn register_receiver(
        self: &Arc<Self>,
        kind: ReceiverKind,
        actions: &[&str],
        package_scheme: bool,
    ) -> binder::Result<HostReceiver> {
        let owner = Arc::downgrade(self);
        let host_kind = match kind { ReceiverKind::Package => PACKAGE_RECEIVER,
            ReceiverKind::User => USER_RECEIVER, ReceiverKind::Shutdown => SHUTDOWN_RECEIVER };
        HostReceiver::register(&self.host, host_kind, actions, package_scheme, USER_ALL, 0,
            move |delivery| {
                let Some(owner) = owner.upgrade() else { return Ok(()); };
                match kind { ReceiverKind::Package => { owner.package_broadcast(&delivery); Ok(()) },
                    ReceiverKind::User => owner.inform_all_uids(),
                    ReceiverKind::Shutdown => owner.shutdown_broadcast(&delivery) }
            })
    }

    fn say_hi(self: &Arc<Self>) -> binder::Result<()> {
        {
            let mut state = lock(&self.state);
            state
                .registrations
                .retain(|registration| registration.active);
            if state
                .statsd
                .as_ref()
                .map_or(false, |statsd| statsd.as_binder().is_binder_alive())
            {
                log(6, "statsd has already been fetched before");
                return Ok(());
            }
            state.statsd = binder::get_interface::<dyn IStatsd>(STATSD_SERVICE).ok();
        }
        let Some(statsd) = self.current_statsd() else {
            log(4, "Could not yet find statsd to tell it that StatsCompanion is alive.");
            return Ok(());
        };

        // Alarm cleanup precedes StatsManager cache replay and statsCompanionReady, ensuring a
        // restarted statsd cannot race against the preceding daemon's alarm choices.
        self.cancel_alarm(AlarmKind::Pull)?;
        self.cancel_alarm(AlarmKind::Periodic)?;
        self.manager()?.statsd_ready(Some(statsd.clone()))?;
        match statsd.statsCompanionReady() {
            Err(error) if self.host.is_remote_aidl_exception(&error) => {
                log(6, "Failed to inform statsd that statscompanion is ready");
                return Ok(());
            }
            Err(error) => return Err(error),
            Ok(()) => {}
        }

        let app = self
            .register_receiver(
                ReceiverKind::Package,
                &[
                    ACTION_PACKAGE_REPLACED,
                    ACTION_PACKAGE_ADDED,
                    ACTION_PACKAGE_REMOVED,
                ],
                true,
            )?;
        let user = match self.register_receiver(
            ReceiverKind::User,
            &[ACTION_USER_INITIALIZE, ACTION_USER_REMOVED],
            false,
        ) {
            Ok(receiver) => receiver,
            Err(error) => return Err(error),
        };
        let shutdown = self
            .register_receiver(
                ReceiverKind::Shutdown,
                &[ACTION_REBOOT, ACTION_SHUTDOWN],
                false,
            )?;
        let receivers = vec![app, user, shutdown];

        let weak = Arc::downgrade(self);
        let registration = self.host.register_device_config_listener(
            STATSD_JAVA_NAMESPACE, "android",
            move |properties| {
                if let Some(owner) = weak.upgrade() {
                    owner.update_properties(properties)
                } else {
                    Ok(())
                }
            },
        )?;
        lock(&self.state)
            .device_config_registrations
            .push(registration);
        {
            let _identity = self.host.clear_calling_identity();
            let properties = self.host
                .read_device_config_properties(STATSD_JAVA_NAMESPACE, "android")?;
            // Java's finally restores the inbound statsd identity only after updateProperties,
            // including the nested IStatsd Binder call made by that helper.
            self.update_properties(properties)?;
        }

        let id = self.next_registration.fetch_add(1, Ordering::Relaxed);
        let binder = statsd.as_binder();
        let weak = Arc::downgrade(self);
        let mut death = DeathRecipient::new(move || {
            if let Some(owner) = weak.upgrade() {
                owner.statsd_died(id);
            }
        });
        {
            lock(&self.state).registrations.push(ReadyRegistration {
                id,
                binder: binder.clone(),
                receivers,
                _death: None,
                active: true,
            });
        }
        let mut link_binder = binder;
        match link_binder.link_to_death(&mut death) {
            Ok(()) => {
                if let Some(record) = lock(&self.state)
                    .registrations
                    .iter_mut()
                    .find(|record| record.id == id)
                {
                    record._death = Some(death);
                }
            }
            Err(_) => {
                log(6, "linkToDeath (StatsdDeathRecipient) failed");
                self.statsd_link_failed(id)?;
            }
        }

        if self.boot_completed.load(Ordering::Acquire) {
            // The original catch handles only RemoteException. An unchecked statsd failure
            // escapes with its original Status; either failure prevents the later UID send.
            match statsd.bootCompleted() {
                Err(error) if self.host.is_remote_aidl_exception(&error) => {
                    log(6, "Failed to replay boot-completed to statsd");
                    return Ok(());
                }
                Err(error) => return Err(error),
                Ok(()) => {}
            }
        }
        self.inform_all_uids()?;
        log(4, "Told statsd that StatsCompanionService is alive.");
        Ok(())
    }

    fn statsd_died(self: &Arc<Self>, id: u64) {
        log(4, "Statsd is dead - erase all my knowledge, except pullers");
        let mut state = lock(&self.state);
        let now = self.host.elapsed_realtime_millis();
        state
            .death_times
            .retain(|time| now.saturating_sub(*time) <= MILLIS_IN_A_DAY);
        state
            .deleted_files
            .retain(|time, _| now.saturating_sub(*time) <= MILLIS_IN_A_DAY.saturating_mul(7));
        state.death_times.insert(now);
        if state.death_times.len() >= DEATH_THRESHOLD {
            state.death_times.clear();
            if let Ok(mut entries) = std::fs::read_dir(CONFIG_DIR) {
                if let Some(Ok(entry)) = entries.next() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if std::fs::remove_file(entry.path()).is_ok() {
                        state.deleted_files.insert(now, name);
                    }
                }
            }
        }
        let Some(index) = state.registrations.iter().position(|record| record.id == id) else {
            return;
        };
        if state.registrations[index].active {
            state.registrations[index].active = false;
            for receiver in &state.registrations[index].receivers {
                if let Err(error) = receiver.unregister() {
                    log(5, &format!("Failed to unregister StatsCompanion receiver: {error}"));
                }
            }
        }
        let dead_binder = state.registrations[index].binder.clone();
        if state
            .statsd
            .as_ref()
            .map_or(false, |statsd| statsd.as_binder() == dead_binder)
        {
            state.statsd = None;
            if let Some(manager) = lock(&self.manager).clone() {
                manager.statsd_not_ready();
            }
        }
    }

    fn statsd_link_failed(&self, id: u64) -> binder::Result<()> {
        let mut state = lock(&self.state);
        let Some(index) = state
            .registrations
            .iter()
            .position(|record| record.id == id)
        else {
            return Ok(());
        };
        state.registrations[index].active = false;
        for receiver in &state.registrations[index].receivers {
            receiver.unregister()?;
        }
        let failed_binder = state.registrations[index].binder.clone();
        if state
            .statsd
            .as_ref()
            .map_or(false, |statsd| statsd.as_binder() == failed_binder)
        {
            state.statsd = None;
            if let Some(manager) = lock(&self.manager).clone() {
                manager.statsd_not_ready();
            }
        }
        Ok(())
    }

    fn boot_completed(&self) {
        self.boot_completed.store(true, Ordering::Release);
        if let Some(statsd) = self.current_statsd() {
            if statsd.bootCompleted().is_err() {
                log(6, "Failed to notify statsd that boot completed");
            }
        }
    }

    fn package_broadcast(&self, delivery: &HostBroadcastDelivery) {
        let action = delivery.action.as_str();
        let decoded = if action == ACTION_PACKAGE_REMOVED {
            PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec::decode_bytes(
                &delivery.owner_payload,
            )
            .ok()
            .and_then(|payload| match payload.extras() {
                PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(extras) => {
                    Some((extras.uid(), extras.replacing().unwrap_or(false)))
                }
                PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(_)
                | PackageSystemDataLoaderRemovalDecodedBroadcastExtras::None => None,
            })
        } else {
            PackageInstallUserBroadcastPayloadCodec::decode_bytes(&delivery.owner_payload)
                .ok()
                .and_then(|payload| match payload.extras() {
                    PackageInstallDecodedBroadcastExtras::Install(extras) => {
                        Some((extras.uid(), extras.replacing().unwrap_or(false)))
                    }
                    PackageInstallDecodedBroadcastExtras::SystemPackageRestore(extras) => {
                        Some((extras.uid(), extras.replacing()))
                    }
                    PackageInstallDecodedBroadcastExtras::None => None,
                })
                // Restoring a system-image package is owned by PackageRemovedInfo, so its ADDED
                // and REPLACED broadcasts retain that distinct Package codec.
                .or_else(|| {
                    PackageSystemDataLoaderRemovalUserBroadcastPayloadCodec::decode_bytes(
                        &delivery.owner_payload,
                    )
                    .ok()
                    .and_then(|payload| match payload.extras() {
                        PackageSystemDataLoaderRemovalDecodedBroadcastExtras::SystemPackageRestored(
                            extras,
                        ) => Some((extras.uid(), extras.replacing())),
                        PackageSystemDataLoaderRemovalDecodedBroadcastExtras::Removal(_)
                        | PackageSystemDataLoaderRemovalDecodedBroadcastExtras::None => None,
                    })
                })
        };
        let Some((uid, replacing)) = decoded else {
            log(5, "Failed to decode Package-owned StatsCompanion broadcast extras");
            return;
        };
        if action != ACTION_PACKAGE_REPLACED && replacing {
            return;
        }
        let Some(package_name) = delivery.package_name.as_deref() else {
            log(5, "StatsCompanion package broadcast has no package data");
            return;
        };
        let state = lock(&self.state);
        let Some(statsd) = state.statsd.as_ref() else {
            log(5, "Could not access statsd to inform it of an app update");
            return;
        };
        let result = if action == ACTION_PACKAGE_REMOVED {
            statsd.informOnePackageRemoved(package_name, uid)
        } else {
            let info = self.host.package_info(package_name, uid);
            match info {
                Ok(Some(info)) => match certificate_hash(&self.host, &info.signing_certificate_blob) {
                    Ok(hash) => statsd.informOnePackage(
                        package_name,
                        uid,
                        info.version_code,
                        info.version_name.as_deref().unwrap_or(""),
                        &info.installer_package_name,
                        &hash,
                    ),
                    Err(error) => Err(illegal_state(error)),
                },
                Ok(None) => Err(illegal_state(
                    "PackageManager could not find updated package",
                )),
                Err(error) => Err(error),
            }
        };
        if result.is_err() {
            log(5, "Failed to inform statsd of an app update");
        }
        // The original receiver holds sStatsdLock across PackageManager and statsd calls.
        drop(state);
    }

    fn shutdown_broadcast(&self, delivery: &HostBroadcastDelivery) -> binder::Result<()> {
        let relevant = match delivery.action.as_str() {
            ACTION_REBOOT => true,
            ACTION_SHUTDOWN => delivery.intent_flags & FLAG_RECEIVER_FOREGROUND != 0,
            _ => false,
        };
        if !relevant {
            return Ok(());
        }
        let Some(statsd) = self.current_statsd() else {
            log(5, "Could not access statsd to inform it of a shutdown event");
            return Ok(());
        };
        if let Err(error) = statsd.informDeviceShutdown() {
            if self.host.is_remote_aidl_exception(&error) {
                log(5, "Failed to inform statsd of a shutdown event");
            } else { return Err(error); }
        }
        Ok(())
    }

    fn inform_all_uids(self: &Arc<Self>) -> binder::Result<()> {
        let mut fds = [-1_i32; 2];
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            log(6, "Failed to create a pipe to send uid map data.");
            return Ok(());
        }
        let read = ParcelFileDescriptor::new(unsafe { File::from_raw_fd(fds[0]) });
        let mut write = unsafe { File::from_raw_fd(fds[1]) };
        let thread = HostHandler::start(&self.host, "statsCompanionService.bg", THREAD_PRIORITY_BACKGROUND)?;
        let executor = thread.clone();
        let quit = thread.clone();
        let weak = Arc::downgrade(self);
        let result = executor.execute_fallible(move || {
            struct Quit(Option<HostHandler>);
            impl Drop for Quit {
                fn drop(&mut self) {
                    if let Some(handler) = self.0.take() {
                        let _ = handler.quit(false);
                    }
                }
            }
            let Some(owner) = weak.upgrade() else { return Ok(()); };
            let users = owner.host.user_handles(true)?;
            let Some(statsd) = owner.current_statsd() else { return Ok(()); };
            if let Err(error) = statsd.informAllUidData(&read) {
                if owner.host.is_remote_aidl_exception(&error) {
                    log(6, "Failed to send uid map to statsd");
                } else { return Err(error); }
            }
            drop(read);
            // Original Java finally begins around ProtoOutputStream iteration, not around
            // the preceding UserManager query or IStatsd call.
            let _quit = Quit(Some(quit));
            for user in users {
                let packages = owner.host.uid_map_packages(&[user])?;
                for package in packages {
                    let hash = match certificate_hash(&owner.host, &package.signing_certificate_blob) {
                        Ok(hash) => hash,
                        Err(error) => {
                            log(5, &format!("Invalid Package signer projection: {error}"));
                            continue;
                        }
                    };
                    let message = uid_application_info_proto(&package, &hash);
                    let mut record = Vec::with_capacity(message.len().saturating_add(12));
                    record.push(0x0a);
                    write_varint(message.len() as u64, &mut record);
                    record.extend_from_slice(&message);
                    if write.write_all(&record).is_err() {
                        log(5, "Failed to write statsd UID-map pipe");
                        return Ok(());
                    }
                }
            }
            let _ = write.flush();
            Ok(())
        });
        if result.is_err() {
            let _ = thread.quit(false);
            log(6, "StatsCompanion UID-map Handler rejected delivery");
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum ReceiverKind {
    Package,
    User,
    Shutdown,
}

fn certificate_hash(host: &StatsHost, blob: &[u8]) -> Result<Vec<u8>, String> {
    let mut cursor = 0_usize;
    let mut signers = Vec::<Vec<u8>>::new();
    while cursor < blob.len() {
        let end = cursor
            .checked_add(4)
            .ok_or_else(|| "signer length overflow".to_owned())?;
        let bytes: [u8; 4] = blob
            .get(cursor..end)
            .ok_or_else(|| "truncated signer length".to_owned())?
            .try_into()
            .expect("four-byte signer length");
        cursor = end;
        let length = usize::try_from(u32::from_le_bytes(bytes))
            .map_err(|_| "signer length exceeds usize".to_owned())?;
        let end = cursor
            .checked_add(length)
            .ok_or_else(|| "signer length overflow".to_owned())?;
        signers.push(
            blob.get(cursor..end)
                .ok_or_else(|| "truncated signer bytes".to_owned())?
                .to_vec(),
        );
        cursor = end;
    }
    if signers.is_empty() {
        return Ok(Vec::new());
    }
    // Signature.hashCode delegates to Arrays.hashCode(byte[]) and Arrays.sort(Object[],
    // Comparator) is stable, retaining Package's signer order when hashes collide.
    signers.sort_by_key(|signer| {
        signer.iter().fold(1_i32, |hash, byte| {
            hash.wrapping_mul(31).wrapping_add(i32::from(*byte as i8))
        })
    });
    let mut concatenated = Vec::new();
    for signer in signers {
        concatenated.extend_from_slice(&signer);
    }
    match host.sha256(&concatenated) {
        Ok(hash) => Ok(hash.to_vec()),
        Err(error) => {
            // API 34 treats an unavailable SHA-256 MessageDigest as an empty certificate hash and
            // still informs statsd about the package.
            log(6, &format!("Failed to get SHA-256 instance of MessageDigest: {error}"));
            Ok(Vec::new())
        }
    }
}

fn write_varint(mut value: u64, output: &mut Vec<u8>) {
    while value >= 0x80 {
        output.push((value as u8) | 0x80);
        value >>= 7;
    }
    output.push(value as u8);
}

fn write_bytes(field: u8, value: &[u8], output: &mut Vec<u8>) {
    output.push((field << 3) | 2);
    write_varint(value.len() as u64, output);
    output.extend_from_slice(value);
}

fn uid_application_info_proto(
    info: &HostPackageInfo,
    certificate_hash: &[u8],
) -> Vec<u8> {
    let mut output = Vec::new();
    if info.uid != 0 {
        output.push(0x08);
        write_varint(info.uid as i64 as u64, &mut output);
    }
    if info.version_code != 0 {
        output.push(0x10);
        write_varint(info.version_code as u64, &mut output);
    }
    if let Some(version) = info.version_name.as_deref().filter(|value| !value.is_empty()) {
        write_bytes(3, version.as_bytes(), &mut output);
    }
    if !info.package_name.is_empty() {
        write_bytes(4, info.package_name.as_bytes(), &mut output);
    }
    if !info.installer_package_name.is_empty() {
        write_bytes(5, info.installer_package_name.as_bytes(), &mut output);
    }
    if !certificate_hash.is_empty() {
        write_bytes(6, certificate_hash, &mut output);
    }
    output
}

/// Unpublished companion/manager pair constructed in original Lifecycle order.
pub(crate) struct UnpublishedStatsCompanionServices {
    companion: StatsCompanionService,
    companion_binder: Strong<dyn IStatsCompanionService>,
    manager_binder: Strong<dyn native_stats_manager_aidl::aidl::android::os::IStatsManagerService::IStatsManagerService>,
}

impl UnpublishedStatsCompanionServices {
    pub(crate) fn companion_binder(&self) -> Strong<dyn IStatsCompanionService> {
        self.companion_binder.clone()
    }
    pub(crate) fn manager_binder(&self) -> Strong<dyn native_stats_manager_aidl::aidl::android::os::IStatsManagerService::IStatsManagerService>{
        self.manager_binder.clone()
    }
    pub(crate) fn system_ready(&self) -> binder::Result<()> {
        self.companion.system_ready()
    }
    pub(crate) fn boot_completed(&self) {
        self.companion.boot_completed();
    }
}

#[derive(Clone)]
pub(crate) struct StatsCompanionService(Arc<Inner>);
impl Interface for StatsCompanionService {}

impl StatsCompanionService {
    fn new(host: StatsHost) -> binder::Result<(Self, Strong<dyn IStatsCompanionService>)> {
        // StatsCompanion's constructor retains this Context-cached wrapper before starting its
        // HandlerThread. A missing service remains a null manager and fails only when used.
        let alarm_manager = host.alarm_manager()?;
        let handler = HostHandler::start(&host, TAG, THREAD_PRIORITY_DEFAULT)?;
        let inner = Arc::new(Inner {
            host,
            _handler: handler,
            alarm_manager,
            manager: Mutex::new(None),
            alarms: Mutex::new((None, None)),
            state: Arc::new(Mutex::new(State::default())),
            boot_completed: AtomicBool::new(false),
            next_registration: AtomicU64::new(1),
        });
        let make_alarm = |kind| {
            // Static original listeners retain Context and read the same statsd state. They
            // do not capture the enclosing service or create an Arc self-cycle.
            let host = inner.host.clone();
            let state = inner.state.clone();
            HostAlarmListener::create(&inner.host, move || {
                Inner::alarm_fired(&host, &state, kind)
            })
        };
        let pulling = make_alarm(AlarmKind::Pull)?;
        let periodic = make_alarm(AlarmKind::Periodic)?;
        *lock(&inner.alarms) = (Some(pulling), Some(periodic));
        let service = Self(inner);
        let binder =
            BnStatsCompanionService::new_binder(service.clone(), BinderFeatures::default());
        Ok((service, binder))
    }

    pub(crate) fn system_ready(&self) -> binder::Result<()> {
        self.0.say_hi()
    }
    pub(crate) fn boot_completed(&self) {
        self.0.boot_completed();
    }
}

pub(crate) fn compose_stats_companion_services(
    host: StatsHost,
) -> binder::Result<UnpublishedStatsCompanionServices> {
    let (companion, companion_binder) = StatsCompanionService::new(host.clone())?;
    let (manager, manager_binder) = StatsManagerService::new(host);
    *lock(&companion.0.manager) = Some(manager);
    Ok(UnpublishedStatsCompanionServices {
        companion,
        companion_binder,
        manager_binder,
    })
}

impl IStatsCompanionService for StatsCompanionService {
    fn r#statsdReady(&self) -> binder::Result<()> {
        self.0.enforce_statsd()?;
        self.0.say_hi()?;
        self.0.ready_broadcast()
    }
    fn r#setAnomalyAlarm(&self, _timestamp_ms: i64) -> binder::Result<()> {
        Ok(())
    }
    fn r#cancelAnomalyAlarm(&self) -> binder::Result<()> {
        Ok(())
    }
    fn r#setPullingAlarm(&self, next_pull_time_ms: i64) -> binder::Result<()> {
        self.0.enforce_statsd()?;
        self.0.set_alarm(AlarmKind::Pull, next_pull_time_ms)
    }
    fn r#cancelPullingAlarm(&self) -> binder::Result<()> {
        self.0.enforce_statsd()?;
        self.0.cancel_alarm(AlarmKind::Pull)
    }
    fn r#setAlarmForSubscriberTriggering(&self, timestamp_ms: i64) -> binder::Result<()> {
        self.0.enforce_statsd()?;
        self.0.set_alarm(AlarmKind::Periodic, timestamp_ms)
    }
    fn r#cancelAlarmForSubscriberTriggering(&self) -> binder::Result<()> {
        self.0.enforce_statsd()?;
        self.0.cancel_alarm(AlarmKind::Periodic)
    }
    fn r#checkPermission(&self, permission: &str, pid: i32, uid: i32) -> binder::Result<bool> {
        self.0.enforce_statsd()?;
        self.0.host.check_permission(permission, pid, uid)
            .map(|result| result == PERMISSION_GRANTED)
    }
}
