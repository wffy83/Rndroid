// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same BatteryStatsService Binder as its LocalService; selected original IBatteryStats wire.
//! Remaining native sensor/media transactions and statistics queries are NOT implemented.
use crate::native_battery_stats_device_idle::{BatteryStatsResult, Inner};
use binder::binder_impl::{AssociateClass, Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, SpIBinder, Status, StatusCode};
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_binder_death::proxy;
use std::{ffi::c_void, sync::{Arc, Mutex, Once}};

const NOTE_INTERACTIVE: u32 = 44; // API-34 IBatteryStats.aidl declaration order.
const NOTE_EVENT: u32 = 22;
const NOTE_JOB_START: u32 = 25;
const NOTE_JOB_FINISH: u32 = 26;
const NOTE_SYNC_START: u32 = 23;
const NOTE_SYNC_FINISH: u32 = 24;
const NOTE_START_WAKELOCK: u32 = 27;
const NOTE_STOP_WAKELOCK: u32 = 28;
const NOTE_START_WAKELOCK_FROM_SOURCE: u32 = 29;
const NOTE_CHANGE_WAKELOCK_FROM_SOURCE: u32 = 30;
const NOTE_STOP_WAKELOCK_FROM_SOURCE: u32 = 31;
const NOTE_NETWORK_STATS_ENABLED: u32 = 74; // Original generated IBatteryStats.Stub transaction.
const NOTE_USER_ACTIVITY: u32 = 42;
const NOTE_SCREEN_BRIGHTNESS: u32 = 41;
const NOTE_SCREEN_STATE: u32 = 40;
const NOTE_VIBRATOR_ON: u32 = 36;
const NOTE_VIBRATOR_OFF: u32 = 37;
const IS_CHARGING: u32 = 17;
struct BatteryStatsBinder(Arc<Inner>);
static CHARGING_TABLE: native_framework::native_battery_manager_client::BatteryStatsIsChargingTable =
    native_framework::native_battery_manager_client::BatteryStatsIsChargingTable { is_charging };
unsafe extern "C" fn is_charging(context: *mut c_void) -> bool {
    (*context.cast::<Arc<Inner>>()).is_charging()
}
unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<Inner>>()));
}
pub(in crate::native_battery_stats_device_idle) fn new(inner: Arc<Inner>) -> Result<SpIBinder, String> {
    // Inner retains no Binder, so this local interface reference cannot form a Binder cycle.
    let binder = Binder::new(BatteryStatsBinder(inner.clone())).as_binder();
    if unsafe { native_framework::native_framework_binder_client::attach_interface(&binder,
        native_framework::native_battery_manager_client::BATTERY_STATS_DESCRIPTOR,
        Box::into_raw(Box::new(inner)).cast(),
        (&CHARGING_TABLE as *const native_framework::native_battery_manager_client::BatteryStatsIsChargingTable).cast(),
        release_local) } {
        Ok(binder)
    } else { Err("BatteryStats local interface rejected its actual local Binder".to_owned()) }
}
fn endpoint(code: u32) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        NOTE_EVENT => ("noteEvent", "AIDL::java::IBatteryStats::noteEvent::server"),
        IS_CHARGING => ("isCharging", "AIDL::java::IBatteryStats::isCharging::server"),
        NOTE_VIBRATOR_ON => ("noteVibratorOn", "AIDL::java::IBatteryStats::noteVibratorOn::server"),
        NOTE_JOB_START => ("noteJobStart", "AIDL::java::IBatteryStats::noteJobStart::server"),
        NOTE_JOB_FINISH => ("noteJobFinish", "AIDL::java::IBatteryStats::noteJobFinish::server"),
        NOTE_SYNC_START => ("noteSyncStart", "AIDL::java::IBatteryStats::noteSyncStart::server"),
        NOTE_SYNC_FINISH => ("noteSyncFinish", "AIDL::java::IBatteryStats::noteSyncFinish::server"),
        NOTE_START_WAKELOCK => ("noteStartWakelock", "AIDL::java::IBatteryStats::noteStartWakelock::server"),
        NOTE_STOP_WAKELOCK => ("noteStopWakelock", "AIDL::java::IBatteryStats::noteStopWakelock::server"),
        NOTE_START_WAKELOCK_FROM_SOURCE => ("noteStartWakelockFromSource", "AIDL::java::IBatteryStats::noteStartWakelockFromSource::server"),
        NOTE_CHANGE_WAKELOCK_FROM_SOURCE => ("noteChangeWakelockFromSource", "AIDL::java::IBatteryStats::noteChangeWakelockFromSource::server"),
        NOTE_STOP_WAKELOCK_FROM_SOURCE => ("noteStopWakelockFromSource", "AIDL::java::IBatteryStats::noteStopWakelockFromSource::server"),
        NOTE_NETWORK_STATS_ENABLED => ("noteNetworkStatsEnabled", "AIDL::java::IBatteryStats::noteNetworkStatsEnabled::server"),
        NOTE_VIBRATOR_OFF => ("noteVibratorOff", "AIDL::java::IBatteryStats::noteVibratorOff::server"),
        NOTE_SCREEN_STATE => ("noteScreenState", "AIDL::java::IBatteryStats::noteScreenState::server"),
        NOTE_SCREEN_BRIGHTNESS => ("noteScreenBrightness", "AIDL::java::IBatteryStats::noteScreenBrightness::server"),
        NOTE_INTERACTIVE => ("noteInteractive", "AIDL::java::IBatteryStats::noteInteractive::server"),
        NOTE_USER_ACTIVITY => ("noteUserActivity", "AIDL::java::IBatteryStats::noteUserActivity::server"),
        _ => return None,
    };
    Some(Endpoint {
        binder_class: "com.android.server.am.BatteryStatsService", method_name,
        transaction_code: code as i32,
        trace_name: Some(trace_name),
    })
}
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void, flags: u32,
    _: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}
impl Remotable for BatteryStatsBinder {
    fn get_descriptor() -> &'static str { "com.android.internal.app.IBatteryStats" }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("BatteryStats Binder class initialized") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut dispatch = Transaction::enter(entry)?;
        let result = (|| {
            if code == IS_CHARGING {
                // Original no-argument Stub case has no enforceNoDataAvail call.
                reply.write(&Status::ok())?;
                return reply.write(&i32::from(self.0.is_charging()));
            }
            enum Request { NoteEvent(i32, Option<String>, i32),
                VibratorOn(i32, i64), VibratorOff(i32), Sync(String, i32, bool), JobStart(String, i32),
                JobFinish(String, i32, i32), Interactive(bool), UserActivity(i32, i32),
                ScreenBrightness(i32), ScreenState(i32), NetworkStatsEnabled,
                StartWakelock(i32, i32, String, Option<String>, i32, bool),
                StopWakelock(i32, i32, String, Option<String>, i32),
                StartWakelockFromSource(Option<native_framework::native_power_manager_interface::WorkSource>,
                    i32, String, Option<String>, i32, bool),
                ChangeWakelockFromSource(Option<native_framework::native_power_manager_interface::WorkSource>,
                    i32, String, Option<String>, i32,
                    Option<native_framework::native_power_manager_interface::WorkSource>, i32, String,
                    Option<String>, i32, bool),
                StopWakelockFromSource(Option<native_framework::native_power_manager_interface::WorkSource>,
                    i32, String, Option<String>, i32) }
            let decoded = (|| {
                let request = match code {
                    NOTE_EVENT => Request::NoteEvent(data.read()?, data.read()?, data.read()?),
                    NOTE_VIBRATOR_ON => Request::VibratorOn(data.read()?, data.read()?),
                    NOTE_JOB_START => Request::JobStart(data.read()?, data.read()?),
                    NOTE_JOB_FINISH => Request::JobFinish(data.read()?, data.read()?, data.read()?),
                    NOTE_SYNC_START => Request::Sync(data.read()?, data.read()?, true),
                    NOTE_SYNC_FINISH => Request::Sync(data.read()?, data.read()?, false),
                    NOTE_START_WAKELOCK => Request::StartWakelock(data.read()?, data.read()?,
                        data.read()?, data.read()?, data.read()?, data.read()?),
                    NOTE_STOP_WAKELOCK => Request::StopWakelock(data.read()?, data.read()?,
                        data.read()?, data.read()?, data.read()?),
                    NOTE_START_WAKELOCK_FROM_SOURCE => Request::StartWakelockFromSource(
                        native_framework::native_power_manager_interface::read_work_source(data)?, data.read()?,
                        data.read()?, data.read()?, data.read()?, data.read()?),
                    NOTE_CHANGE_WAKELOCK_FROM_SOURCE => Request::ChangeWakelockFromSource(
                        native_framework::native_power_manager_interface::read_work_source(data)?, data.read()?,
                        data.read()?, data.read()?, data.read()?,
                        native_framework::native_power_manager_interface::read_work_source(data)?, data.read()?,
                        data.read()?, data.read()?, data.read()?, data.read()?),
                    NOTE_STOP_WAKELOCK_FROM_SOURCE => Request::StopWakelockFromSource(
                        native_framework::native_power_manager_interface::read_work_source(data)?, data.read()?,
                        data.read()?, data.read()?, data.read()?),
                    NOTE_NETWORK_STATS_ENABLED => Request::NetworkStatsEnabled,
                    NOTE_VIBRATOR_OFF => Request::VibratorOff(data.read()?),
                    NOTE_SCREEN_STATE => Request::ScreenState(data.read()?),
                    NOTE_SCREEN_BRIGHTNESS => Request::ScreenBrightness(data.read()?),
                    NOTE_INTERACTIVE => Request::Interactive(data.read()?),
                    NOTE_USER_ACTIVITY => Request::UserActivity(data.read()?, data.read()?),
                    _ => unreachable!("selected BatteryStats transaction"),
                };
                // The generated no-argument Stub case does not call enforceNoDataAvail,
                // just like isCharging's existing no-argument branch above.
                if code != NOTE_NETWORK_STATS_ENABLED
                    && data.get_data_position() != data.get_data_size() {
                    return Err(StatusCode::BAD_VALUE);
                }
                Ok(request)
            })();
            let request = match decoded {
                Ok(value) => value,
                Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
            };
            let result = match request {
                Request::NoteEvent(code, name, uid) => self.0.note_event(code, name.as_deref(), uid),
                Request::VibratorOn(uid, duration) => self.0.note_vibrator_on(uid, duration),
                Request::JobStart(name, uid) => self.0.note_job(&name, uid, None),
                Request::JobFinish(name, uid, reason) => self.0.note_job(&name, uid, Some(reason)),
                Request::Sync(name, uid, start) => self.0.note_sync(&name, uid, start),
                Request::StartWakelock(uid, pid, name, history, kind, unimportant) =>
                    self.0.note_wakelock(uid, pid, &name, history.as_deref(), kind,
                        Some(unimportant)),
                Request::StopWakelock(uid, pid, name, history, kind) =>
                    self.0.note_wakelock(uid, pid, &name, history.as_deref(), kind, None),
                Request::StartWakelockFromSource(source, pid, name, history, kind, unimportant) =>
                    self.0.note_wakelock_from_source(source.as_ref(), pid, &name,
                        history.as_deref(), kind, Some(unimportant)),
                Request::ChangeWakelockFromSource(source, pid, name, history, kind,
                    new_source, new_pid, new_name, new_history, new_kind, new_unimportant) =>
                    self.0.note_change_wakelock_from_source(source.as_ref(), pid, &name,
                        history.as_deref(), kind, new_source.as_ref(), new_pid, &new_name,
                        new_history.as_deref(), new_kind, new_unimportant),
                Request::StopWakelockFromSource(source, pid, name, history, kind) =>
                    self.0.note_wakelock_from_source(source.as_ref(), pid, &name,
                        history.as_deref(), kind, None),
                Request::NetworkStatsEnabled => self.0.note_network_stats_enabled(),
                Request::VibratorOff(uid) => self.0.note_vibrator_off(uid),
                Request::ScreenState(state) => self.0.note_screen_state(state),
                Request::ScreenBrightness(brightness) => self.0.note_screen_brightness(brightness),
                Request::Interactive(value) => self.0.note_interactive(value),
                Request::UserActivity(uid, event) => self.0.note_user_activity(uid, event),
            };
            match result {
                Ok(()) => reply.write(&Status::ok()),
                Err(error) => match error.downcast::<Status>() {
                    Ok(status) => dispatch.recover_service_failure(&status, reply),
                    Err(error) => match error.downcast::<native_framework::native_handler_runtime::CallbackFailure>() {
                        Ok(failure) => dispatch.recover_service_failure(
                            &native_framework::native_binder_death::failure::callback_failure_to_status(*failure), reply),
                        Err(error) => {
                        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "BatteryStatsService",
                            &format!("Unclassified Native BatteryStats transaction {code} failure: {error}"));
                        Err(StatusCode::UNKNOWN_ERROR)
                        }
                    },
                },
            }
        })();
        dispatch.finish(data, reply);
        result
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}

/// BatteryStatsService.getService's process cache, not a second statistics authority.
pub struct BatteryStatsServiceClient {
    binder: SpIBinder,
    local: Option<Binder<BatteryStatsBinder>>,
}
impl BatteryStatsServiceClient {
    /// Injector's original retained IBatteryStats.noteEvent, not a new service lookup.
    pub fn note_event(&self, code: i32, name: Option<&str>, uid: i32) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local { return local.0.note_event(code, name, uid); }
        let name = name.map(str::to_owned);
        let reply = proxy::transact(&self.binder, NOTE_EVENT, 0, true,
            |mut data| { data.write(&code)?; data.write(&name)?; data.write(&uid) })?
            .parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    /// The exact retained IBatteryStats interface. Checked RemoteException handling belongs
    /// to SyncManager, not to the statistics producer; other original exceptions escape.
    pub fn note_sync_start(&self, name: &str, uid: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.note_sync(name, uid, true).map_err(crate::native_battery_stats_device_idle::alarm_failure_into_callback)
    }

    pub fn note_sync_finish(&self, name: &str, uid: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.note_sync(name, uid, false).map_err(crate::native_battery_stats_device_idle::alarm_failure_into_callback)
    }

    fn note_sync(&self, name: &str, uid: i32, start: bool) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local { return local.0.note_sync(name, uid, start); }
        let reply = proxy::transact(&self.binder,
            if start { NOTE_SYNC_START } else { NOTE_SYNC_FINISH }, 0, true,
            |mut data| { data.write(&name)?; data.write(&uid) })?
            .parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }

    /// The original no-WorkSource synchronous IBatteryStats call. The local interface
    /// remains the same service object, while remote calls use the generated wire order.
    pub fn note_start_wakelock(&self, uid: i32, pid: i32, name: &str,
        history_name: Option<&str>, kind: i32, unimportant: bool) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local {
            return local.0.note_wakelock(uid, pid, name, history_name, kind, Some(unimportant));
        }
        let history_name = history_name.map(str::to_owned);
        let reply = proxy::transact(&self.binder, NOTE_START_WAKELOCK, 0, true,
            |mut data| { data.write(&uid)?; data.write(&pid)?; data.write(&name)?;
                data.write(&history_name)?; data.write(&kind)?; data.write(&unimportant) })?
            .parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    /// Original no-WorkSource release with the same exception and local-interface behavior.
    pub fn note_stop_wakelock(&self, uid: i32, pid: i32, name: &str,
        history_name: Option<&str>, kind: i32) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local {
            return local.0.note_wakelock(uid, pid, name, history_name, kind, None);
        }
        let history_name = history_name.map(str::to_owned);
        let reply = proxy::transact(&self.binder, NOTE_STOP_WAKELOCK, 0, true,
            |mut data| { data.write(&uid)?; data.write(&pid)?; data.write(&name)?;
                data.write(&history_name)?; data.write(&kind) })?
            .parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    /// Notifier's original WorkSource acquire. Same Binder, generated typed-object wire and
    /// Service copy-before-mLock path; the reached Alarm attribution is always non-null.
    pub fn note_start_wakelock_from_source(&self,
        source: &native_framework::native_power_manager_interface::WorkSource, pid: i32, name: &str,
        history_name: Option<&str>, kind: i32, unimportant: bool) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local {
            return local.0.note_wakelock_from_source(Some(source), pid, name, history_name,
                kind, Some(unimportant));
        }
        let history_name = history_name.map(str::to_owned);
        let reply = proxy::transact(&self.binder, NOTE_START_WAKELOCK_FROM_SOURCE, 0, true,
            |mut data| {
                native_framework::native_power_manager_interface::write_work_source(&mut data, Some(source))?;
                data.write(&pid)?; data.write(&name)?; data.write(&history_name)?;
                data.write(&kind)?; data.write(&unimportant)
            })?.parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    /// Notifier's original WorkSource release, preserving the same source object contents.
    pub fn note_stop_wakelock_from_source(&self,
        source: &native_framework::native_power_manager_interface::WorkSource, pid: i32, name: &str,
        history_name: Option<&str>, kind: i32) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local {
            return local.0.note_wakelock_from_source(Some(source), pid, name, history_name,
                kind, None);
        }
        let history_name = history_name.map(str::to_owned);
        let reply = proxy::transact(&self.binder, NOTE_STOP_WAKELOCK_FROM_SOURCE, 0, true,
            |mut data| {
                native_framework::native_power_manager_interface::write_work_source(&mut data, Some(source))?;
                data.write(&pid)?; data.write(&name)?; data.write(&history_name)?;
                data.write(&kind)
            })?.parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    /// Both non-null WorkSources from Notifier.onWakeLockChanging use one original transaction.
    #[allow(clippy::too_many_arguments)]
    pub fn note_change_wakelock_from_source(&self,
        source: &native_framework::native_power_manager_interface::WorkSource, pid: i32, name: &str,
        history_name: Option<&str>, kind: i32,
        new_source: &native_framework::native_power_manager_interface::WorkSource, new_pid: i32,
        new_name: &str, new_history_name: Option<&str>, new_kind: i32,
        new_unimportant: bool) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local {
            return local.0.note_change_wakelock_from_source(Some(source), pid, name,
                history_name, kind, Some(new_source), new_pid, new_name, new_history_name,
                new_kind, new_unimportant);
        }
        let history_name = history_name.map(str::to_owned);
        let new_history_name = new_history_name.map(str::to_owned);
        let reply = proxy::transact(&self.binder, NOTE_CHANGE_WAKELOCK_FROM_SOURCE, 0, true,
            |mut data| {
                native_framework::native_power_manager_interface::write_work_source(&mut data, Some(source))?;
                data.write(&pid)?; data.write(&name)?; data.write(&history_name)?;
                data.write(&kind)?;
                native_framework::native_power_manager_interface::write_work_source(&mut data, Some(new_source))?;
                data.write(&new_pid)?; data.write(&new_name)?; data.write(&new_history_name)?;
                data.write(&new_kind)?; data.write(&new_unimportant)
            })?.parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    /// Original no-argument IBatteryStats method, including the local-interface fast path.
    pub fn note_network_stats_enabled(&self) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local { return local.0.note_network_stats_enabled(); }
        let reply = proxy::transact(&self.binder, NOTE_NETWORK_STATS_ENABLED, 0, true,
            |_data| Ok(()))?.parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    pub fn note_job_start(&self, name: &str, uid: i32) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local { return local.0.note_job(name, uid, None); }
        let reply = proxy::transact(&self.binder, NOTE_JOB_START, 0, true,
            |mut data| { data.write(&name)?; data.write(&uid) })?
            .parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    pub fn note_job_finish(&self, name: &str, uid: i32, stop_reason: i32)
        -> BatteryStatsResult<()> {
        if let Some(local) = &self.local { return local.0.note_job(name, uid, Some(stop_reason)); }
        let reply = proxy::transact(&self.binder, NOTE_JOB_FINISH, 0, true,
            |mut data| { data.write(&name)?; data.write(&uid)?; data.write(&stop_reason) })?
            .parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    pub fn note_vibrator_on(&self, uid: i32, duration: i64) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local { return local.0.note_vibrator_on(uid, duration); }
        let reply = proxy::transact(&self.binder, NOTE_VIBRATOR_ON, 0, true,
            |mut data| { data.write(&uid)?; data.write(&duration) })?.parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    pub fn note_vibrator_off(&self, uid: i32) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local { return local.0.note_vibrator_off(uid); }
        let reply = proxy::transact(&self.binder, NOTE_VIBRATOR_OFF, 0, true,
            |mut data| data.write(&uid))?.parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    /// Selected IBatteryStats.Stub.asInterface over an already-looked-up service. This does
    /// not read or populate BatteryStatsService.getService's separate process cache.
    pub fn as_interface(binder: Option<SpIBinder>) -> BatteryStatsResult<Option<Arc<Self>>> {
        let Some(mut binder) = binder else { return Ok(None); };
        let local = Binder::<BatteryStatsBinder>::try_from(binder.clone()).ok();
        if local.is_none() && !binder.associate_class(BatteryStatsBinder::get_class()) {
            return Err(StatusCode::BAD_TYPE.into());
        }
        Ok(Some(Arc::new(Self { binder, local })))
    }
    pub fn note_screen_state(&self, state: i32) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local { return local.0.note_screen_state(state); }
        let reply = proxy::transact(&self.binder, NOTE_SCREEN_STATE, 0, true,
            |mut data| data.write(&state))?.parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    pub fn note_screen_brightness(&self, brightness: i32) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local { return local.0.note_screen_brightness(brightness); }
        let reply = proxy::transact(&self.binder, NOTE_SCREEN_BRIGHTNESS, 0, true,
            |mut data| data.write(&brightness))?.parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    /// Same local/remote identity and exception behavior as the original synchronous AIDL call.
    pub fn note_user_activity(&self, uid: i32, event: i32) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local { return local.0.note_user_activity(uid, event); }
        let reply = proxy::transact(&self.binder, NOTE_USER_ACTIVITY, 0, true,
            |mut data| { data.write(&uid)?; data.write(&event) })?.parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
    pub fn get_service() -> BatteryStatsResult<Option<Arc<Self>>> {
        static SERVICE: Mutex<Option<Arc<BatteryStatsServiceClient>>> = Mutex::new(None);
        if let Some(service) = crate::native_battery_stats_device_idle::lock(&SERVICE).clone() { return Ok(Some(service)); }
        let Some(service) = Self::as_interface(
            native_framework::native_framework_service_manager::get_service("batterystats")?)?
            else { return Ok(None); };
        *crate::native_battery_stats_device_idle::lock(&SERVICE) = Some(service.clone());
        Ok(Some(service))
    }
    /// Local asInterface calls retain caller identity and original errors, with no transport
    /// or Framework dispatch hook. Remote callers use the shared Framework proxy machinery.
    pub fn note_interactive(&self, interactive: bool) -> BatteryStatsResult<()> {
        if let Some(local) = &self.local { return local.0.note_interactive(interactive); }
        let reply = proxy::transact(&self.binder, NOTE_INTERACTIVE, 0, true,
            |mut data| data.write(&interactive))?.parcel.expect("synchronous BatteryStats reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(())
    }
}
