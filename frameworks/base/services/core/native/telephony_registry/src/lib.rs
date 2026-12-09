// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/TelephonyRegistry.java
// Copyright (C) 2007 The Android Open Source Project

//! Original TelephonyRegistry authority: one Binder-keyed mRecords table and monitor.
#![allow(missing_docs)]
mod binder_service;
mod system_running;
use binder::{SpIBinder, Status, ExceptionCode};
use native_framework::native_binder_death::{BinderDeathRecipient, object_identity};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAppOpsManager};
use native_device_config_read::{DeviceConfigInterface};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_telephony_registry_manager::{notify_carrier_privileges, notify_carrier_service};
use native_framework::native_telephony_callback::{DisplayInfo, notify_display_info};
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex, MutexGuard, atomic::{AtomicI32, Ordering}};
type Error = Box<dyn std::error::Error + Send + Sync>;
type Result<T> = std::result::Result<T, Error>;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|error| error.into_inner()) }
#[derive(Clone)]
struct SlotState { packages: Vec<String>, uids: Vec<i32>, service: Option<String>, service_uid: i32,
    call_state: i32, incoming_number: Option<Vec<u16>>, display_info: Option<DisplayInfo> }
impl Default for SlotState {
    fn default() -> Self { Self { packages: Vec::new(), uids: Vec::new(), service: None,
        service_uid: -1, call_state: 0, incoming_number: Some(Vec::new()), display_info: None } }
}
struct Record {
    binder: SpIBinder, death: Arc<BinderDeathRecipient>,
    caller_uid: u32, caller_pid: i32, package: String, feature: Option<String>, phone_id: i32,
    carrier: Option<SpIBinder>,
    subscriptions: Option<SpIBinder>,
    phone: Option<SpIBinder>, sub_id: i32, events: Option<Vec<i32>>, renounce_fine: bool, renounce_coarse: bool,
}
type RecordRef = Arc<Mutex<Record>>;
struct State { slots: Vec<SlotState>, records: Vec<RecordRef>, remove_list: Vec<SpIBinder>,
    has_notified_subscription_info: bool }
struct Inner {
    context: NativeApplicationContext, app_ops: Option<NativeContextAppOpsManager>,
    config: SystemServerDeviceConfig, records_monitor: ReentrantMutex<()>, state: Mutex<State>,
    listen_log: native_framework::LocalLog,
}
pub(in crate::telephony_registry_permission_policy) struct PhoneListen<'a> {
    pub renounce_fine: bool, pub renounce_coarse: bool, pub sub_id: i32,
    pub package: Option<&'a str>, pub feature: Option<&'a str>, pub callback: Option<SpIBinder>,
    pub events: Option<&'a [i32]>, pub notify_now: bool,
}
pub struct NativeTelephonyRegistryPermissionPolicyOwner {
    inner: Arc<Inner>,
    active_data_sub_id: AtomicI32,
    _battery_stats: Option<Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>>,
    boot: system_running::BootState,
}
fn exception(kind: ExceptionCode, message: &str) -> Error { Box::new(Status::new_exception_str(kind, Some(message))) }
impl Inner {
    fn check_package(&self, package: &str) -> Result<()> {
        let caller = BinderTransactionContext::capture();
        let app_ops = self.app_ops.as_ref().ok_or_else(|| exception(ExceptionCode::NULL_POINTER,
            "TelephonyRegistry AppOpsManager is null"))?;
        // Caller-supplied package, checked BEFORE permission enforcement, with original identity.
        app_ops.check_package(caller.calling_uid() as i32, package).map_err(|error| -> Error {
            use native_framework::native_appops_framework_client::QueryError;
            match error { QueryError::Framework(status) => Box::new(status),
                error => Box::new(error) } // Never flatten an unread RuntimeException to its remote cause.
        })?;
        Ok(())
    }
    fn enforce_carrier_registration(&self, package: &str, method: &str) -> Result<()> {
        self.check_package(package)?;
        self.context.enforce_calling_or_self_permission("android.permission.READ_PRIVILEGED_PHONE_STATE", Some(method))?;
        Ok(())
    }
    fn remove(&self, identity: u64) {
        let _monitor = self.records_monitor.lock();
        let retained = lock(&self.state).records.iter().find_map(|record| {
            let record = lock(record);
            (object_identity(&record.binder) == identity).then(|| (record.binder.clone(), record.death.clone())) });
        let Some((binder, death)) = retained else { return; };
        // Original catches NoSuchElementException; shared unlink maps all errors to that class.
        let _ = death.unlink(&binder);
        let removed = { let mut state = lock(&self.state);
            state.records.iter().position(|record| object_identity(&lock(record).binder) == identity)
                .map(|index| state.records.remove(index)) };
        drop(removed);
    }
    fn add_record(self: &Arc<Self>, binder: &SpIBinder, uid: u32, pid: i32, does_limit_apply: bool)
        -> Result<Option<RecordRef>> {
        let _monitor = self.records_monitor.lock();
        let identity = object_identity(binder);
        let count = {
            let state = lock(&self.state);
            if let Some(record) = state.records.iter().find(|record| object_identity(&lock(record).binder) == identity) {
                return Ok(Some(record.clone()));
            }
            state.records.iter().filter(|record| lock(record).caller_pid == pid).count()
        };
        // Original add reads the shared config even when doesLimitApply=false (carrier).
        let limit = { let _identity = BinderCallingIdentity::clear();
            self.config.get_int("telephony", "phone_state_listener_per_pid_registration_limit", 50)? };
        if does_limit_apply && limit >= 1 && count >= limit as usize {
            let message = format!("Pid {pid} has exceeded the number of permissible registered listeners. Ignoring request to add.");
            native_framework::native_log_output::error(1, "TelephonyRegistry", &message);
            let enabled = { let _identity = BinderCallingIdentity::clear();
                native_framework::native_compat_changes_client::is_change_enabled_by_uid(150_880_553, uid as i32)? };
            if enabled { return Err(exception(ExceptionCode::ILLEGAL_STATE, &message)); }
        } else if count >= 25 { native_framework::native_log_output::warning(1 /* Rlog: LOG_ID_RADIO */, "TelephonyRegistry",
            &format!("Pid {pid} has exceeded half the number of permissible registered listeners. Now at {count}")); }
        let weak = Arc::downgrade(self);
        let death = Arc::new(BinderDeathRecipient::new(move |_| {
            if let Some(owner) = weak.upgrade() { owner.remove(identity); } Ok(())
        }));
        if let Err(error) = death.link(binder) {
            if error.is_remote_failure() { return Ok(None); }
            return Err(Box::new(error.original_link_exception_status()));
        }
        let record = Arc::new(Mutex::new(Record { binder: binder.clone(), death, caller_uid: uid,
            caller_pid: pid, package: String::new(), feature: None, phone_id: -1, carrier: None, subscriptions: None,
            phone: None, sub_id: -1, events: None, renounce_fine: false, renounce_coarse: false }));
        lock(&self.state).records.push(record.clone());
        Ok(Some(record))
    }
}
impl NativeTelephonyRegistryPermissionPolicyOwner {
    pub fn new(context: NativeApplicationContext,
        config: SystemServerDeviceConfig) -> Result<Arc<Self>> {
        let listen_log = native_framework::LocalLog::new(200);
        let boot = system_running::BootState::new()?;
        let battery_stats = crate::native_battery_stats_device_idle::BatteryStatsServiceClient::get_service()?;
        let count = usize::try_from(context.telephony_manager()?.ok_or_else(||
            exception(ExceptionCode::NULL_POINTER, "TelephonyRegistry TelephonyManager is null"))?.active_modem_count()?)?;
        let slots = vec![SlotState::default(); count];
        let app_ops = context.appops_manager().map_err(|error| -> Error { match error {
            native_framework::native_context_impl::NativeAppOpsConstructionError::Framework(status) => Box::new(status),
            native_framework::native_context_impl::NativeAppOpsConstructionError::Pending(message) => message.into(),
        } })?;
        Ok(Arc::new(Self { _battery_stats: battery_stats, boot,
            active_data_sub_id: AtomicI32::new(-1), inner: Arc::new(Inner {
            context, app_ops, config, records_monitor: ReentrantMutex::new(()), listen_log,
            state: Mutex::new(State { slots, records: Vec::new(), remove_list: Vec::new(),
                has_notified_subscription_info: false }),
        }) }))
    }
    pub fn binder(self: &Arc<Self>) -> SpIBinder { binder_service::create(self.clone()) }
    pub(in crate::telephony_registry_permission_policy) fn listen(&self, request: PhoneListen<'_>) -> Result<()> {
        let mut events = request.events.ok_or_else(|| exception(ExceptionCode::NULL_POINTER,
            "TelephonyRegistry events is null"))?.to_vec();
        events.sort_unstable(); events.dedup();
        let caller = BinderTransactionContext::capture();
        let user = caller.calling_uid() as i32 / 100_000;
        let package = request.package.ok_or("Native AppOps null-package check is not implemented")?;
        self.inner.check_package(package)?;
        let pii = if native_framework::native_runtime_abi::boot_runtime_abi_facts()?.is_debuggable() { package } else { "***" };
        extern "C" { fn getuid() -> u32; }
        let event_text = events.iter().map(i32::to_string).collect::<Vec<_>>().join(", ");
        self.inner.listen_log.log(&format!("listen: E pkg={pii} uid={} events=[{event_text}] notifyNow={} subId={} myUserId={} callerUserId={user}",
            caller.calling_uid(), request.notify_now, request.sub_id, unsafe { getuid() } / 100_000))?;
        if events.is_empty() {
            let callback = request.callback.ok_or_else(|| exception(ExceptionCode::NULL_POINTER, "TelephonyRegistry callback is null"))?;
            self.inner.remove(object_identity(&callback)); return Ok(());
        }
        // These are the reached SensorPrivacy/Connectivity families. Other events require
        // registered; they require their original permission/state/notification paths first.
        if events.iter().any(|event| !matches!(event, 6 | 21 | 23 | 29 | 36)) {
            return Err(exception(ExceptionCode::UNSUPPORTED_OPERATION, "Native TelephonyRegistry event family is not implemented"));
        }
        let mut allowed = true;
        let mut enforce = false;
        if events.contains(&6) || events.contains(&36) {
            let _identity = BinderCallingIdentity::clear();
            enforce = native_framework::native_compat_changes_client::is_change_enabled_by_package(157_233_955, package, user)?;
        }
        if !enforce && events.contains(&23) {
            let _identity = BinderCallingIdentity::clear();
            enforce = native_framework::native_compat_changes_client::is_change_enabled_by_package(182_478_738, package, user)?;
        }
        if !enforce && events.contains(&21) {
            let _identity = BinderCallingIdentity::clear();
            enforce = !native_framework::native_compat_changes_client::is_change_enabled_by_package(
                183_164_979, package, user)?;
        }
        if enforce {
            allowed = native_framework::native_telephony_permissions::check_calling_or_self_read_phone_state(
                &self.inner.context, request.sub_id, package, request.feature, "listen")?;
        }
        // A soft READ_PHONE_STATE/AppOps denial does not skip later explicit permission checks.
        if events.contains(&29) { self.inner.context.enforce_calling_or_self_permission(
            "android.permission.READ_ACTIVE_EMERGENCY_SESSION", None)?; }
        if !allowed { return Ok(()); }
        let _monitor = self.inner.records_monitor.lock();
        let callback = request.callback.ok_or_else(|| exception(ExceptionCode::NULL_POINTER, "TelephonyRegistry callback is null"))?;
        let uid = caller.calling_uid();
        let limit_applies = uid != 1000 && uid != 1001 && uid != unsafe { getuid() };
        let Some(record) = self.inner.add_record(&callback, uid, caller.calling_pid(), limit_applies)? else { return Ok(()); };
        let sub_id = if request.sub_id < 0 { i32::MAX } else { request.sub_id };
        { let mut record = lock(&record);
            record.phone = Some(callback); record.package = package.to_owned(); record.feature = request.feature.map(str::to_owned);
            record.renounce_fine = request.renounce_fine; record.renounce_coarse = request.renounce_coarse;
            record.caller_uid = uid; record.caller_pid = caller.calling_pid(); record.sub_id = sub_id; }
        // Hold the original Record reference across the external query, not a table index.
        // Reentrant removal leaves this detached object alive, just as the Java local r does.
        let phone = self.phone_id_from_sub_id(sub_id)?;
        { let mut record = lock(&record); record.phone_id = phone; record.events = Some(events.clone()); }
        if request.notify_now && self.valid_phone(phone)? {
          if events.contains(&36) {
            // The original call-state read precedes getCallIncomingNumber and its permission
            // and AppOps queries. Do not hold a storage borrow across those external calls.
            let state = lock(&self.inner.state).slots.get(phone as usize).map(|slot| slot.call_state)
                .ok_or("TelephonyRegistry legacy call-state index disappeared")?;
            let (sub, pid, uid, package, feature) = {
                let record = lock(&record);
                (record.sub_id, record.caller_pid, record.caller_uid as i32,
                    record.package.clone(), record.feature.clone())
            };
            let can_read = match native_framework::native_telephony_permissions::check_read_call_log(
                &self.inner.context, sub, pid, uid, &package, feature.as_deref()) {
                Ok(allowed) => allowed,
                Err(error) if error.exception_code() == ExceptionCode::SECURITY => false,
                Err(error) => return Err(Box::new(error)),
            };
            let number = if can_read {
                lock(&self.inner.state).slots.get(phone as usize)
                    .ok_or("TelephonyRegistry incoming-number index disappeared")?.incoming_number.clone()
            } else { Some(Vec::new()) };
            let callback = lock(&record).phone.clone().expect("selected legacy phone listener");
            match native_framework::native_telephony_callback::notify_legacy_call_state(
                &callback, state, number.as_deref()) {
                Ok(()) => (),
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) =>
                    self.inner.remove(object_identity(&callback)),
                Err(error) => return Err(Box::new(error)),
            }
          }
          if events.contains(&6) {
            let state = lock(&self.inner.state).slots.get(phone as usize).map(|slot| slot.call_state)
                .ok_or("TelephonyRegistry call-state index disappeared (IndexOutOfBoundsException readout incomplete)")?;
            let callback = lock(&record).phone.clone().expect("selected phone listener");
            match native_framework::native_telephony_callback::notify_call_state(&callback, state) {
                Ok(()) => (),
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => self.inner.remove(object_identity(&callback)),
                Err(error) => return Err(Box::new(error)),
            }
          }
          if events.contains(&21) {
            let display_info = lock(&self.inner.state).slots.get(phone as usize)
                .ok_or("TelephonyRegistry DisplayInfo index disappeared (IndexOutOfBoundsException readout incomplete)")?
                .display_info;
            if let Some(info) = display_info {
                let callback = lock(&record).phone.clone().expect("selected phone listener");
                match notify_display_info(&callback, info) {
                    Ok(()) => (),
                    Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) =>
                        self.inner.remove(object_identity(&callback)),
                    Err(error) => return Err(Box::new(error)),
                }
            }
          }
          if events.contains(&23) {
            let callback = lock(&record).phone.clone().expect("selected phone listener");
            match native_framework::native_telephony_callback::notify_active_data(&callback,
                self.active_data_sub_id.load(Ordering::Relaxed)) {
                Ok(()) => (),
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) =>
                    self.inner.remove(object_identity(&callback)),
                Err(error) => return Err(Box::new(error)),
            }
          }
        }
        // EVENT_OUTGOING_EMERGENCY_CALL has no original notifyNow replay.
        Ok(())
    }
    fn phone_id_from_sub_id(&self, mut sub_id: i32) -> Result<i32> {
        let subscription = self.inner.context.subscription_manager()?;
        if sub_id == i32::MAX { sub_id = native_framework::native_context_impl::NativeContextSubscriptionManager::default_subscription_id()?; }
        Ok(subscription.active_subscription_sim_slot(sub_id)?.unwrap_or(-1))
    }
    fn active_modem_count(&self) -> Result<i32> {
        // Original getTelephonyManager performs the Context cached fetch on every invocation.
        Ok(self.inner.context.telephony_manager()?.ok_or_else(||
            exception(ExceptionCode::NULL_POINTER, "TelephonyRegistry TelephonyManager is null"))?.active_modem_count()?)
    }
    fn valid_phone(&self, phone: i32) -> Result<bool> {
        Ok(phone >= 0 && phone < self.active_modem_count()?)
    }
    fn on_multi_sim_config_changed(&self) -> Result<()> {
        let _monitor = self.inner.records_monitor.lock();
        let count = usize::try_from(self.active_modem_count()?)?;
        lock(&self.inner.state).slots.resize_with(count, SlotState::default); Ok(())
    }
    pub fn add_carrier(&self, phone: i32, callback: SpIBinder, package: String, feature: Option<String>) -> Result<()> {
        self.inner.enforce_carrier_registration(&package, "addCarrierPrivilegesCallback")?;
        self.on_multi_sim_config_changed()?;
        let _monitor = self.inner.records_monitor.lock();
        if !self.valid_phone(phone)? { return Err(exception(ExceptionCode::ILLEGAL_ARGUMENT, &format!("Invalid slot index: {phone}"))); }
        let caller = BinderTransactionContext::capture();
        let Some(record) = self.inner.add_record(&callback, caller.calling_uid(), caller.calling_pid(), false)? else { return Ok(()); };
        { let mut record = lock(&record);
            record.carrier = Some(callback.clone()); record.package = package; record.feature = feature;
            record.caller_uid = caller.calling_uid(); record.caller_pid = caller.calling_pid(); record.phone_id = phone; }
        let snapshot = lock(&self.inner.state).slots[phone as usize].clone();
        match notify_carrier_privileges(&callback, &snapshot.packages, &snapshot.uids)
            .and_then(|()| notify_carrier_service(&callback, snapshot.service.as_deref(), snapshot.service_uid)) {
            Ok(()) => Ok(()),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => { self.inner.remove(object_identity(&callback)); Ok(()) },
            Err(error) => Err(Box::new(error)),
        }
    }
    pub fn remove_carrier(&self, callback: &SpIBinder, package: &str) -> Result<()> {
        self.inner.enforce_carrier_registration(package, "removeCarrierPrivilegesCallback")?;
        self.inner.remove(object_identity(callback)); Ok(())
    }
    fn can_notify(&self) -> Result<bool> {
        Ok(self.inner.context.check_calling_or_self_permission("android.permission.MODIFY_PHONE_STATE")? == 0)
    }
    pub(in crate::telephony_registry_permission_policy) fn add_subscriptions_listener(&self, package: Option<&str>, tag: Option<&str>,
        callback: Option<SpIBinder>) -> Result<()> {
        let package = package.ok_or("Native AppOps null-package check is not implemented")?;
        self.inner.check_package(package)?;
        let _monitor = self.inner.records_monitor.lock();
        let callback = callback.ok_or_else(|| exception(ExceptionCode::NULL_POINTER,
            "TelephonyRegistry subscription callback is null"))?;
        let caller = BinderTransactionContext::capture();
        extern "C" { fn getuid() -> u32; }
        let uid = caller.calling_uid();
        let applies = uid != 1000 && uid != 1001 && uid != unsafe { getuid() };
        let Some(record) = self.inner.add_record(&callback, uid, caller.calling_pid(), applies)? else { return Ok(()); };
        {
            let mut record = lock(&record);
            record.subscriptions = Some(callback.clone());
            record.package = package.to_owned(); record.feature = tag.map(str::to_owned);
            record.caller_uid = uid; record.caller_pid = caller.calling_pid();
            record.events = Some(Vec::new());
        }
        let notified = lock(&self.inner.state).has_notified_subscription_info;
        if notified {
            match native_framework::native_telephony_registry_manager::notify_subscriptions_changed(&callback) {
                Ok(()) => (),
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) =>
                    self.inner.remove(object_identity(&callback)),
                Err(error) => return Err(Box::new(error)),
            }
        } else {
            native_framework::native_log_output::debug(1 /* RADIO */, "TelephonyRegistry",
                "listen oscl: mHasNotifySubscriptionInfoChangedOccurred==false no callback");
        }
        Ok(())
    }
    pub(in crate::telephony_registry_permission_policy) fn remove_subscriptions_listener(&self, callback: Option<SpIBinder>) -> Result<()> {
        let callback = callback.ok_or_else(|| exception(ExceptionCode::NULL_POINTER,
            "TelephonyRegistry subscription callback is null"))?;
        // Original pkgForDebug is not a permission check on removal.
        self.inner.remove(object_identity(&callback));
        Ok(())
    }
    pub(in crate::telephony_registry_permission_policy) fn notify_subscription_info_changed(&self) -> Result<()> {
        if !self.can_notify()? { return Ok(()); }
        let _monitor = self.inner.records_monitor.lock();
        let (first, count) = {
            let state = lock(&self.inner.state);
            (!state.has_notified_subscription_info, state.records.len())
        };
        if first {
            native_framework::native_log_output::debug(1 /* RADIO */, "TelephonyRegistry", &format!(
                "notifySubscriptionInfoChanged: first invocation mRecords.size={count}"));
        }
        let old = {
            let mut state = lock(&self.inner.state);
            state.has_notified_subscription_info = true;
            std::mem::take(&mut state.remove_list)
        };
        drop(old);
        let records = lock(&self.inner.state).records.clone();
        for record in records {
            let callback = lock(&record).subscriptions.clone();
            let Some(callback) = callback else { continue; };
            match native_framework::native_telephony_registry_manager::notify_subscriptions_changed(&callback) {
                Ok(()) => (),
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) =>
                    lock(&self.inner.state).remove_list.push(callback),
                Err(error) => return Err(Box::new(error)),
            }
        }
        let removals = lock(&self.inner.state).remove_list.clone();
        for callback in removals { self.inner.remove(object_identity(&callback)); }
        let removed = std::mem::take(&mut lock(&self.inner.state).remove_list);
        drop(removed);
        Ok(())
    }
    pub(in crate::telephony_registry_permission_policy) fn notify_active_data_sub_id_changed(&self, sub_id: i32) -> Result<()> {
        // Original DBG=false: denied notifications return silently, without changing state.
        if !self.can_notify()? { return Ok(()); }
        let message = format!("notifyActiveDataSubIdChanged: activeDataSubId={sub_id}");
        native_framework::native_log_output::debug(1 /* RADIO */, "TelephonyRegistry", &message);
        self.boot.local_log.log(&message)?;
        // AOSP assigns this field before entering mRecords, independently of modem slots.
        self.active_data_sub_id.store(sub_id, Ordering::Relaxed);
        let _monitor = self.inner.records_monitor.lock();
        let records = lock(&self.inner.state).records.clone();
        for record in records {
            let callback = {
                let record = lock(&record);
                record.events.as_ref().filter(|events| events.contains(&23))
                    .and(record.phone.clone())
            };
            let Some(callback) = callback else { continue; };
            match native_framework::native_telephony_callback::notify_active_data(&callback, sub_id) {
                Ok(()) => (),
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) =>
                    lock(&self.inner.state).remove_list.push(callback),
                Err(error) => return Err(Box::new(error)),
            }
        }
        let removals = lock(&self.inner.state).remove_list.clone();
        for callback in removals { self.inner.remove(object_identity(&callback)); }
        let removed = std::mem::take(&mut lock(&self.inner.state).remove_list);
        drop(removed);
        Ok(())
    }
    pub(in crate::telephony_registry_permission_policy) fn notify_display_info_changed(&self, phone: i32, sub_id: i32,
        info: DisplayInfo) -> Result<()> {
        if !self.can_notify()? { return Ok(()); }
        let message = format!("notifyDisplayInfoChanged: PhoneId={phone} subId={sub_id} \
            telephonyDisplayInfo={{network={}, override={}, roaming={}}}",
            info.network_type, info.override_network_type, info.is_roaming);
        self.boot.local_log.log(&message)?;
        let caller = BinderTransactionContext::capture();
        let user = caller.calling_uid() as i32 / 100_000;
        let _monitor = self.inner.records_monitor.lock();
        if self.valid_phone(phone)? {
            {
                let mut state = lock(&self.inner.state);
                let slot = state.slots.get_mut(phone as usize).ok_or(
                    "TelephonyRegistry DisplayInfo slot disappeared (IndexOutOfBoundsException readout incomplete)")?;
                slot.display_info = Some(info);
            }
            let records = lock(&self.inner.state).records.clone();
            for record in records {
                let matched = {
                    let record = lock(&record);
                    let matches = record.events.as_ref().map_or(false, |events| events.contains(&21))
                        && if sub_id < 0 { record.phone_id == phone }
                            else if record.sub_id == i32::MAX {
                                sub_id == self.boot.default_sub_id.load(Ordering::Relaxed)
                            } else { record.sub_id == sub_id };
                    matches.then(|| (record.phone.clone(), record.package.clone()))
                };
                let Some((Some(callback), package)) = matched else { continue; };
                let supported = {
                    let _identity = BinderCallingIdentity::clear();
                    native_framework::native_compat_changes_client::is_change_enabled_by_package(
                        181_658_987, &package, user)?
                };
                let mut delivered = info;
                if !supported {
                    if delivered.network_type == 20 { delivered.override_network_type = 0; }
                    else if delivered.network_type == 13 && delivered.override_network_type == 5 {
                        delivered.override_network_type = 4;
                    }
                }
                match notify_display_info(&callback, delivered) {
                    Ok(()) => (),
                    Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) =>
                        lock(&self.inner.state).remove_list.push(callback),
                    Err(error) => return Err(Box::new(error)),
                }
            }
        }
        let removals = lock(&self.inner.state).remove_list.clone();
        for callback in removals { self.inner.remove(object_identity(&callback)); }
        let removed = std::mem::take(&mut lock(&self.inner.state).remove_list);
        drop(removed);
        Ok(())
    }
    pub fn notify_carrier_privileges_changed(&self, phone: i32, packages: Vec<String>, uids: Vec<i32>) -> Result<()> {
        if !self.can_notify()? { return Ok(()); }
        self.on_multi_sim_config_changed()?;
        let _monitor = self.inner.records_monitor.lock();
        if !self.valid_phone(phone)? { return Err(exception(ExceptionCode::ILLEGAL_ARGUMENT, &format!("Invalid slot index: {phone}"))); }
        { let mut state = lock(&self.inner.state); let slot = &mut state.slots[phone as usize];
            slot.packages = packages.clone(); slot.uids = uids.clone(); }
        self.deliver(phone, |callback| notify_carrier_privileges(callback, &packages, &uids))
    }
    pub fn notify_carrier_service_changed(&self, phone: i32, package: Option<String>, uid: i32) -> Result<()> {
        if !self.can_notify()? || !self.valid_phone(phone)? { return Ok(()); }
        self.on_multi_sim_config_changed()?;
        let _monitor = self.inner.records_monitor.lock();
        { let mut state = lock(&self.inner.state);
            // This original IndexOutOfBoundsException readout still requires the shared runtime.
            let slot = state.slots.get_mut(phone as usize).ok_or("Carrier service slot disappeared during modem refresh (IndexOutOfBoundsException readout incomplete)")?;
            slot.service = package.clone(); slot.service_uid = uid; }
        self.deliver(phone, |callback| notify_carrier_service(callback, package.as_deref(), uid))
    }
    fn deliver(&self, phone: i32, invoke: impl Fn(&SpIBinder) -> binder::Result<()>) -> Result<()> {
        let callbacks = lock(&self.inner.state).records.iter().filter_map(|record| {
            let record = lock(record); (record.phone_id == phone).then(|| record.carrier.clone()).flatten()
        }).collect::<Vec<_>>();
        for callback in callbacks { match invoke(&callback) {
            Ok(()) => (), Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) =>
                lock(&self.inner.state).remove_list.push(callback),
            Err(error) => return Err(Box::new(error)),
        } }
        // An unchecked failure preserves mRemoveList, including failures from the prefix.
        let removals = lock(&self.inner.state).remove_list.clone();
        for callback in removals { self.inner.remove(object_identity(&callback)); }
        lock(&self.inner.state).remove_list.clear(); Ok(())
    }
}
