// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! VibratorManagerService's actual fields and weak HAL completion listener. Construction is
//! supplied through worker/start, hardware/reset, SCREEN_OFF and external publication.
//! Unimplemented request/phase paths fail explicitly; construction does not mark them ready.
#![allow(dead_code)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::vibrator_controller::{settings_exception, service_hardware::HardwareFields,
    vibration_thread::{VibrationThread, VibratorManagerHooks, VibrationStepConductor, Result as WorkerResult}};
use crate::native_battery_stats_device_idle::BatteryStatsServiceClient;
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAppOpsManager};
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_handler_runtime::{Handler, Looper};
use native_monitor_client::Monitor;
use native_framework::native_power_manager_client::PowerWakeLock;
use crate::native_vibration::{DebugInfo, EndInfo, Status, hal_vibration::HalVibration,
    framework_stats_logger::VibratorFrameworkStatsLogger};
use crate::native_vibration_settings::{VibrationSettings, VibrationScaler,
    input_device_delegate::InputDeviceDelegate,
    device_vibration_effect_adapter::DeviceVibrationEffectAdapter};
use crate::native_vibrator_manager_wrapper::{NativeWrapper, Listener as ManagerListener};
use crate::native_vibrator_controller_wrapper::Listener as ControllerListener;
use std::{collections::{BTreeMap, VecDeque}, ffi::c_void, sync::{Arc, Mutex, Weak}};
mod ids { include!(concat!(env!("OUT_DIR"), "/vibration_settings_resource_ids.rs")); }
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type Worker = VibrationThread<dyn VibrationStepConductor>;
#[path = "service_binder.rs"]
mod binder_service;
#[path = "external_service.rs"]
mod external_service;
#[path = "lifecycle.rs"]
pub mod lifecycle;

// Preserve each actual producer until the enclosing SystemServer catch can transfer it.
// In particular, Thread creation/start failures must not be formatted into new exceptions.
pub(super) enum ConstructionFailure {
    Prefix(Box<dyn std::error::Error + Send + Sync>),
    Thread(native_thread_client::ConstructionError),
    Start(native_thread_client::StartResult),
    Hardware(native_framework::native_handler_runtime::CallbackFailure),
    Receiver(native_framework::native_activity_thread_runtime::ContextReceiverError),
    Publication(native_framework::native_binder_death::BinderFailure),
}
impl std::fmt::Display for ConstructionFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Prefix(error) => write!(f, "{error}"),
            Self::Thread(error) => write!(f, "Thread construction: {error:?}"),
            Self::Start(error) => write!(f, "Thread start: {error:?}"),
            Self::Hardware(error) => write!(f, "{error}"),
            Self::Receiver(error) => write!(f, "{error}"),
            Self::Publication(error) => write!(f, "{error}"),
        }
    }
}

#[derive(Default)]
struct State {
    current: Option<Arc<dyn VibrationStepConductor>>,
    next: Option<Arc<dyn VibrationStepConductor>>,
    service_ready: bool,
}
// Original final reference fields are null before their constructor assignments. The short
// Rust lock protects reference access only; no external call or final release runs under it.
// This is not a readiness gate or a second service/state authority.
#[derive(Default)]
struct Fields {
    intent_receiver: Option<NativeBroadcastReceiverObject>,
    settings: Option<Arc<VibrationSettings>>,
    scaler: Option<Arc<VibrationScaler>>,
    input: Option<Arc<InputDeviceDelegate>>,
    adapter: Option<Arc<DeviceVibrationEffectAdapter>>,
    native: Option<Arc<NativeWrapper>>,
    records: Option<Arc<VibratorManagerRecords>>,
    battery: Option<Arc<BatteryStatsServiceClient>>,
    stats: Option<Arc<VibratorFrameworkStatsLogger>>,
    appops: Option<Arc<NativeContextAppOpsManager>>,
    wake_lock: Option<Arc<PowerWakeLock>>,
    worker: Option<Arc<Worker>>,
    hardware: Option<Arc<HardwareFields>>,
}
pub struct VibratorManagerService {
    lock: Monitor,
    state: Mutex<State>,
    context: NativeApplicationContext,
    handler: Handler,
    fields: Mutex<Fields>,
}
impl VibratorManagerService {
    // Original mIntentReceiver.onReceive body, registered by the real constructor.
    // Concrete conductor cancellation remains an unfinished request path.
    fn on_screen_off_broadcast(&self, action: Option<&str>) -> WorkerResult<()> {
        if action.ok_or_else(null_pointer)? != "android.intent.action.SCREEN_OFF" { return Ok(()); }
        let _guard = self.lock.enter();
        let next = self.state.lock().expect("service state").next.clone();
        if self.should_cancel_on_screen_off_locked(next.as_deref())? {
            self.clear_next_vibration_locked(&EndInfo::new(Status::CancelledByScreenOff))?;
        }
        // Re-read current only AFTER next's end/record/stat operations, including callbacks.
        let current = self.state.lock().expect("service state").current.clone();
        if self.should_cancel_on_screen_off_locked(current.as_deref())? {
            // Java evaluates the field again after shouldCancel, not the earlier snapshot.
            let current = self.state.lock().expect("service state").current.clone()
                .ok_or_else(null_pointer)?;
            current.notify_cancelled(EndInfo::new(Status::CancelledByScreenOff), false)?;
        }
        Ok(())
    }

    fn should_cancel_on_screen_off_locked(&self, conductor: Option<&dyn VibrationStepConductor>)
        -> WorkerResult<bool> {
        let Some(conductor) = conductor else { return Ok(false); };
        let vibration = conductor.vibration();
        let settings = self.fields.lock().expect("service fields").settings.clone();
        let caller = vibration.base().caller_info();
        let start = vibration.base().stats().create_uptime_millis();
        Ok(settings.ok_or_else(null_pointer)?.should_cancel_vibration_on_screen_off(caller, start)?)
    }

    // Original service query copies the raw manager-ID array, retaining its order/duplicates.
    fn vibrator_ids(&self) -> binder::Result<Vec<i32>> {
        let hardware = self.fields.lock().expect("service fields").hardware.clone()
            .ok_or_else(null_pointer)?;
        Ok(hardware.vibrator_ids())
    }
    fn vibrator_info(&self, id: i32) -> binder::Result<Option<Arc<native_framework::native_vibrator_info::VibratorInfo>>> {
        let hardware = self.fields.lock().expect("service fields").hardware.clone()
            .ok_or_else(null_pointer)?;
        // HardwareFields snapshots controller info before taking this original service lock.
        Ok(hardware.vibrator_info(id, || {
            let _lock = self.lock.enter();
            self.state.lock().expect("service state").service_ready
        }))
    }
    // Only the original Lifecycle may call this AFTER the constructor has fully returned.
    // It is not a publication entry or a way to bypass SCREEN_OFF/external service setup.
    fn binder_for_publication(self: &Arc<Self>) -> binder::SpIBinder {
        binder_service::new(self.clone())
    }
    /// Private, incomplete constructor continuation; cannot be called by the boot host.
    /// # Safety
    /// The original SystemServer entry has prepared this thread's Looper. settings_client
    /// retains this same system Context's resolver; it is not a replacement Settings cache.
    unsafe fn construct_before_worker(context: NativeApplicationContext,
        settings_client: NativeSettingsIntClient) -> Result<(Arc<Self>, Arc<VibrationCompleteListener>)> {
        let lock = Monitor::new();
        let state = Mutex::new(State::default());
        let queue = Looper::current_queue().expect("original SystemServer Looper");
        let handler = queue.create_handler(false, false);
        let service = Arc::new(Self { lock, state, context, handler,
            fields: Mutex::new(Fields::default()) });
        let settings = VibrationSettings::new(service.context.clone(), service.handler.clone(), settings_client)?;
        service.fields.lock().expect("service fields").settings = Some(settings.clone());
        let scaler = Arc::new(VibrationScaler::new(&service.context, settings.clone())?);
        service.fields.lock().expect("service fields").scaler = Some(scaler);
        let input = Arc::new(InputDeviceDelegate::new(service.context.clone(), service.handler.clone()));
        service.fields.lock().expect("service fields").input = Some(input);
        let adapter = Arc::new(DeviceVibrationEffectAdapter::new(&settings));
        service.fields.lock().expect("service fields").adapter = Some(adapter);

        // The Service already exists before native init; early callbacks can upgrade the
        // real weak reference and observe its original null current-vibration field.
        let listener = Arc::new(VibrationCompleteListener { service: Arc::downgrade(&service) });
        let native = Arc::new(NativeWrapper::new(listener.manager_reference()));
        service.fields.lock().expect("service fields").native = Some(native);
        let limit = service.context.context_resources()?
            .ok_or_else(native_framework::native_context_sdk::null_pointer_failure)?
            .integer(ids::CONFIG_PREVIOUSVIBRATIONSDUMPLIMIT)?;
        let records = Arc::new(VibratorManagerRecords::new(limit));
        service.fields.lock().expect("service fields").records = Some(records);

        // Injector.getBatteryStatsService is a DIRECT lookup/asInterface, not the separate
        // BatteryStatsService.getService process cache. Null stays null at this assignment.
        let battery = BatteryStatsServiceClient::as_interface(
            native_framework::native_framework_service_manager::get_service("batterystats")?)?;
        service.fields.lock().expect("service fields").battery = battery;
        let stats = Arc::new(VibratorFrameworkStatsLogger::new(&service.handler));
        service.fields.lock().expect("service fields").stats = Some(stats);
        let appops = service.context.appops_manager()?.map(Arc::new);
        service.fields.lock().expect("service fields").appops = appops;
        let power = service.context.power_manager()?.ok_or_else(||
            settings_exception::exception_optional_message("java.lang.NullPointerException",
                binder::ExceptionCode::NULL_POINTER, None))?;
        let wake_lock = Arc::new(power.new_wake_lock(1, "*vibrator*")?);
        service.fields.lock().expect("service fields").wake_lock = Some(wake_lock.clone());
        wake_lock.set_reference_counted(true);
        // Not a finished constructor. Original thread callbacks/start, hardware assignment,
        // reset, SCREEN_OFF registration and external_vibrator_service publication still follow here.
        Ok((service, listener))
    }
    /// Original worker construction/start and hardware assignment/reset.
    /// # Safety
    /// Prefix/Thread preconditions apply, including SystemServer's original uncaught handlers.
    /// Construction does not submit a conductor or execute the playback callbacks.
    unsafe fn construct_before_receiver(context: NativeApplicationContext,
        settings_client: NativeSettingsIntClient)
        -> std::result::Result<Arc<Self>, ConstructionFailure> {
        let (service, listener) = Self::construct_before_worker(context, settings_client)
            .map_err(ConstructionFailure::Prefix)?;
        let callbacks: Arc<dyn VibratorManagerHooks> = Arc::new(VibrationThreadCallbacks {
            service: service.clone(),
        });
        let wake_lock = service.fields.lock().expect("service fields").wake_lock.clone()
            .expect("successful constructor prefix assigned WakeLock");
        let worker = Arc::new(Worker::new(wake_lock, callbacks).map_err(ConstructionFailure::Thread)?);
        service.fields.lock().expect("service fields").worker = Some(worker.clone());
        if let Err(error) = worker.start() {
            // No child was started and this Service was never published. Break only the
            // Native construction cycle before returning the original failure. No ready,
            // idle, completion notification, HAL reset or continuation occurs on this path.
            let unstarted = service.fields.lock().expect("service fields").worker.take();
            drop(unstarted); // Last external releases must run outside the short data lock.
            return Err(ConstructionFailure::Start(error));
        }
        // After successful start, the real running worker/inner callbacks keep this Service
        // alive even if later construction fails. Do NOT apply the above unstarted cleanup,
        // detach the worker or pretend ART calls JDK Thread.exit to discard its fields.
        let native = service.fields.lock().expect("service fields").native.clone()
            .expect("successful constructor prefix initialized manager");
        let hardware = Arc::new(HardwareFields::load(&native, || listener.controller_reference()));
        service.fields.lock().expect("service fields").hardware = Some(hardware.clone());
        hardware.reset(&native).map_err(|error| ConstructionFailure::Hardware(
            native_framework::native_handler_runtime::CallbackFailure::from_uncaught(
                crate::vibrator_controller::vibration_thread::Failure::from(error).into_uncaught())))?;
        // Original SCREEN_OFF registration and external_vibrator_service publication must follow;
        // Lifecycle may publish vibrator_manager only after that whole constructor returns.
        Ok(service)
    }

    /// Original constructor tail through SCREEN_OFF and ExternalVibratorService publication.
    /// # Safety
    /// The thread and Context belong to this same SystemServer; prefix/worker preconditions
    /// apply. Construction does not imply completion of request operations or phase 500.
    unsafe fn construct(context: NativeApplicationContext,
        settings_client: NativeSettingsIntClient, thread: &NativeSystemActivityThread)
        -> std::result::Result<Arc<Self>, ConstructionFailure> {
        let service = Self::construct_before_receiver(context, settings_client)?;
        // Native representation of the anonymous BroadcastReceiver object's identity, not
        // an ART header or a new process-wide receiver registry. Retain it with the object.
        extern "C" { fn arc4random() -> u32; }
        let identity = (arc4random() & 0x7fff_ffff) as i32;
        let receiver = NativeBroadcastReceiverObject::new(Box::new(ScreenOffReceiver {
            service: service.clone(), _identity: identity,
        }));
        service.fields.lock().expect("service fields").intent_receiver = Some(receiver.clone());
        let mut filter = native_framework::native_intent::IntentFilter::default();
        filter.add_action("android.intent.action.SCREEN_OFF");
        // Context's default scheduler selects the existing ActivityThread H, not mHandler
        // created by the Vibrator injector, even though both share SystemServer's Looper.
        let dispatcher = thread.broadcast_receiver_in_context(&service.context, &receiver, None)
            .map_err(ConstructionFailure::Receiver)?;
        let _sticky = dispatcher.register_filter(ReceiverRegistrationSpec {
            filter, package_name: service.context.package_name(), feature_id: None,
            receiver_id: Some(native_framework::native_appops_framework_client::receiver_id_for_object(
                "com.android.server.vibrator.VibratorManagerService$1", identity)),
            required_permission: None, user_id: service.context.user_id() as i32,
            flags: 4, // Context.RECEIVER_NOT_EXPORTED
        }).map_err(ConstructionFailure::Receiver)?;
        // No unregister/worker stop on a later constructor failure. The original Context
        // and started thread retain the same Service independently of this local facade.
        native_framework::native_framework_service_manager::add_service("external_vibrator_service",
            external_service::new(service.clone())).map_err(ConstructionFailure::Publication)?;
        Ok(service)
    }
    fn on_synced_vibration_complete(&self, id: i64) -> WorkerResult<()> {
        let _guard = self.lock.enter();
        let current = self.state.lock().expect("service state").current.clone();
        if let Some(current) = current {
            if current.vibration().base().id() == id { current.notify_synced_vibration_complete()?; }
        }
        Ok(())
    }
    // Original finishAppOpModeLocked, with the caller info's uid/package projected as
    // arguments. The enclosing completion path must hold mLock and call this AFTER ending
    // and recording the vibration. This does not itself mark a request finished or release it.
    // Full CallerInfo/transaction string transport and reportFinished composition are pending.
    fn finish_app_op_mode_locked(&self, uid: i32, package: Option<&str>) -> Result<()> {
        let appops = self.fields.lock().expect("service fields").appops.clone()
            .ok_or_else(|| settings_exception::exception_optional_message(
                "java.lang.NullPointerException", binder::ExceptionCode::NULL_POINTER, None))?;
        appops.finish_op(3, uid, package, None)?;
        Ok(())
    }
    // Original endVibrationLocked. Caller holds the actual Service monitor. An exception in
    // record/post stops the same sequence; ending the HalVibration is not rolled back.
    fn end_vibration_locked(&self, vibration: &HalVibration, end: &EndInfo, write_stats: bool) -> Result<()> {
        vibration.end(end);
        let caller = vibration.base().caller_info();
        match end.status() {
            Status::IgnoredBackground => { native_framework::native_log_output::error_record(native_framework::native_log_output::SYSTEM,
                "VibratorManagerService", &format!("Ignoring incoming vibration as process with uid= {} is background, attrs= {}",
                    caller.uid(), caller.attributes())); },
            Status::IgnoredErrorAppOps => { native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                "VibratorManagerService", &format!("Would be an error: vibrate from uid {}", caller.uid())); },
            // Other status logs are guarded by the original compile-time DEBUG=false.
            _ => {},
        }
        let records = self.fields.lock().expect("service fields").records.clone()
            .ok_or_else(null_pointer)?;
        records.record_hal(vibration)?;
        if write_stats {
            // Select the original receiver BEFORE evaluating its argument. A null receiver
            // must not omit uptime/stat reads or their errors, nor cause a later relookup.
            let logger = self.fields.lock().expect("service fields").stats.clone();
            let metrics = Arc::new(vibration.stats_info(native_framework::native_handler_runtime::uptime_millis() as i64));
            logger.ok_or_else(null_pointer)?.write_vibration_reported_async(metrics)?;
        }
        Ok(())
    }
    // Not a finally: the original pending request survives a failed end/record/post.
    fn clear_next_vibration_locked(&self, end: &EndInfo) -> Result<()> {
        let next = self.state.lock().expect("service state").next.clone();
        if let Some(next) = next {
            self.end_vibration_locked(next.vibration(), end, true)?;
            let previous = self.state.lock().expect("service state").next.take();
            drop(previous);
        }
        Ok(())
    }
    fn on_vibration_complete(&self, vibrator_id: i32, id: i64) -> WorkerResult<()> {
        let _guard = self.lock.enter();
        let current = self.state.lock().expect("service state").current.clone();
        if let Some(current) = current {
            if current.vibration().base().id() == id { current.notify_vibrator_complete(vibrator_id)?; }
        }
        Ok(())
    }
}

struct ScreenOffReceiver { service: Arc<VibratorManagerService>, _identity: i32 }
impl NativeBroadcastReceiver for ScreenOffReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _pending: &mut BroadcastPendingResult)
        -> std::result::Result<(), ReceiverCallbackError> {
        self.service.on_screen_off_broadcast(delivery.intent.action.as_deref()).map_err(|error|
            unsafe { native_framework::native_handler_runtime::CallbackFailure::from_uncaught(error.into_uncaught()) }.into())
    }
}

// Original non-static inner callback object: unlike the HAL listener below, it keeps its
// enclosing Service strongly. The unfinished playback callbacks report a diagnostic if
// reached, never fake completion/idle. No playback is submitted by the constructor.
struct VibrationThreadCallbacks { service: Arc<VibratorManagerService> }
impl VibratorManagerHooks for VibrationThreadCallbacks {
    fn on_vibration_completed(&self, id: i64, _end: EndInfo) -> WorkerResult<()> {
        let _guard = self.service.lock.enter();
        let current = self.service.state.lock().expect("service state").current.clone();
        if current.as_ref().map_or(false, |current| current.vibration().base().id() == id) {
            return Err(crate::vibrator_controller::vibration_thread::Failure::Service(
                "Native VibratorManagerService.reportFinishedVibrationLocked not implemented".into()));
        }
        Ok(()) // Original callback ignores completion for a non-current vibration.
    }
    fn on_vibration_thread_released(&self, _id: i64) -> WorkerResult<()> {
        let _guard = self.service.lock.enter();
        let state = self.service.state.lock().expect("service state");
        if state.current.is_some() || state.next.is_some() {
            return Err(crate::vibrator_controller::vibration_thread::Failure::Service(
                "Native VibratorManagerService playback release not implemented".into()));
        }
        Ok(()) // No fake clearing, statistics or scheduling of a pending request.
    }
    fn prepare_synced_vibration(&self, required_capabilities: i64, ids: &[i32]) -> WorkerResult<bool> {
        // mCapabilities has Java's original zero default until hardware fields are assigned.
        // No Service monitor is taken by these three original callbacks; Rust locks only
        // protect field access and are released before calling the HAL wrapper.
        let capabilities = self.service.fields.lock().expect("service fields").hardware.as_ref()
            .map_or(0, |hardware| hardware.capabilities());
        if capabilities & required_capabilities != required_capabilities { return Ok(false); }
        let native = self.service.fields.lock().expect("service fields").native.clone()
            .ok_or_else(null_pointer)?;
        Ok(native.prepare_synced(ids))
    }
    fn trigger_synced_vibration(&self, id: i64) -> WorkerResult<bool> {
        let native = self.service.fields.lock().expect("service fields").native.clone()
            .ok_or_else(null_pointer)?;
        Ok(native.trigger_synced(id))
    }
    fn cancel_synced_vibration(&self) -> WorkerResult<()> {
        let native = self.service.fields.lock().expect("service fields").native.clone()
            .ok_or_else(null_pointer)?;
        native.cancel_synced();
        Ok(())
    }
    fn note_vibrator_on(&self, uid: i32, duration: i64) -> WorkerResult<()> {
        if duration <= 0 { return Ok(()); }
        let duration = if duration == i64::MAX { 5_000 } else { duration };
        let battery = self.service.fields.lock().expect("service fields").battery.clone()
            .ok_or_else(null_pointer)?;
        if let Err(error) = battery.note_vibrator_on(uid, duration) {
            return log_battery_remote_error(error, "Error logging VibratorStateChanged to ON");
        }
        // Resolve logger only AFTER the battery call; a checked RemoteException skips it.
        let logger = self.service.fields.lock().expect("service fields").stats.clone()
            .ok_or_else(null_pointer)?;
        logger.write_vibrator_state_on_async(uid, duration)
            .map_err(|error| crate::vibrator_controller::vibration_thread::Failure::Service(Box::new(error)))
    }
    fn note_vibrator_off(&self, uid: i32) -> WorkerResult<()> {
        let battery = self.service.fields.lock().expect("service fields").battery.clone()
            .ok_or_else(null_pointer)?;
        if let Err(error) = battery.note_vibrator_off(uid) {
            return log_battery_remote_error(error, "Error logging VibratorStateChanged to OFF");
        }
        let logger = self.service.fields.lock().expect("service fields").stats.clone()
            .ok_or_else(null_pointer)?;
        logger.write_vibrator_state_off_async(uid)
            .map_err(|error| crate::vibrator_controller::vibration_thread::Failure::Service(Box::new(error)))
    }
}

fn log_battery_remote_error(error: Box<dyn std::error::Error + Send + Sync>, message: &str)
    -> WorkerResult<()> {
    let error = match error.downcast::<binder::Status>() {
        Ok(error) => *error,
        Err(error) => return Err(error.into()),
    };
    if !native_framework::native_binder_death::is_remote_aidl_exception_status(&error) { return Err(error.into()); }
    let readout = error.local_exception().and_then(|original| unsafe {
        original.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref()
            .map(|operations| native_throwable_print_abi::BorrowedException {
                context: original.object(), operations: *operations })
    });
    // Missing original Throwable operations stay a diagnostic gap, not an empty stack.
    let Some(readout) = readout else { return Err(error.into()); };
    unsafe { native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM, 6,
        &"VibratorManagerService".to_utf16_vec(),
        &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(|error|
            crate::vibrator_controller::Failure::Output(crate::vibrator_controller::OutputFailure(Some(error))).into())
}

// One original listener implements BOTH callbacks, retaining only the same weak Service.
struct VibrationCompleteListener { service: Weak<VibratorManagerService> }
impl VibrationCompleteListener where Self: Send + Sync {
    fn manager_reference(self: &Arc<Self>) -> ManagerListener {
        ManagerListener { context: Arc::into_raw(self.clone()).cast_mut().cast(),
            complete: synced_complete, release: release_listener }
    }
    fn controller_reference(self: &Arc<Self>) -> ControllerListener {
        ControllerListener { context: Arc::into_raw(self.clone()).cast_mut().cast(),
            complete: vibrator_complete, release: release_listener }
    }
}
unsafe extern "C" fn release_listener(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<VibrationCompleteListener>()));
}
unsafe extern "C" fn synced_complete(context: *mut c_void, id: i64) {
    if let Some(service) = (*context.cast::<VibrationCompleteListener>()).service.upgrade() {
        if let Err(error) = service.on_synced_vibration_complete(id) {
            // Original CallVoidMethod leaves the original exception pending. The C++ helper
            // owns attachment; never detach or synthesize/recapture an exception here.
            native_thread_client::pend_uncaught(error.into_uncaught());
        }
    }
}
unsafe extern "C" fn vibrator_complete(context: *mut c_void, vibrator_id: i32, id: i64) {
    if let Some(service) = (*context.cast::<VibrationCompleteListener>()).service.upgrade() {
        if let Err(error) = service.on_vibration_complete(vibrator_id, id) {
            native_thread_client::pend_uncaught(error.into_uncaught());
        }
    }
}

fn null_pointer() -> binder::Status {
    settings_exception::exception_optional_message("java.lang.NullPointerException",
        binder::ExceptionCode::NULL_POINTER, None)
}

// Original record owner, retaining immutable debug snapshots rather than request resources.
// Date formatting/dumps are separate consumers and not a Java class-init dependency here.
type RecordList = Mutex<VecDeque<DebugInfo>>;
struct VibratorManagerRecords {
    lock: Monitor,
    previous: Mutex<BTreeMap<i32, Arc<RecordList>>>,
    external: RecordList,
    limit: i32,
}
impl VibratorManagerRecords {
    fn new(limit: i32) -> Self {
        Self { lock: Monitor::new(), previous: Mutex::new(BTreeMap::new()),
            external: Mutex::new(VecDeque::new()), limit }
    }
    fn record_hal(&self, vibration: &HalVibration) -> binder::Result<()> {
        let _guard = self.lock.enter();
        let usage = vibration.base().caller_info().attributes().usage();
        // Keep the selected original list alive across debug-info evaluation, without
        // holding a non-reentrant Rust map guard during that call.
        let records = self.previous.lock().expect("vibration records").entry(usage)
            .or_insert_with(|| Arc::new(Mutex::new(VecDeque::new()))).clone();
        let info = vibration.debug_info();
        self.append(&records, info)
    }
    fn append(&self, records: &RecordList, info: DebugInfo) -> binder::Result<()> {
        let _guard = self.lock.enter(); // Original nested synchronized method is reentrant.
        // Intentionally >, not >=: preserve the original limit+1 steady-state size.
        let trim = records.lock().expect("record list").len() as i32 > self.limit;
        if trim {
            let removed = records.lock().expect("record list").pop_front();
            // Negative limits can removeFirst on an empty list. Construct the original
            // message-less error and release old records outside the Rust data guard.
            let removed = removed.ok_or_else(settings_exception::no_such_element)?;
            drop(removed);
        }
        records.lock().expect("record list").push_back(info);
        Ok(())
    }
}
