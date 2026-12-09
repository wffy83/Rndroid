// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Same WindowOrientationListener, SensorManager identity, UiThread sensor callbacks and
//! original monitor. Resident inner callbacks are weak; accepted registrations/messages
//! separately retain the complete enclosing DisplayRotation/DisplayContent/WMS graph.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::{
    display_rotation::{DisplayRotation, OrientationEnclosing, OrientationSource},
    window_orientation_accel_judge::AccelSensorJudge,
    window_orientation_sensor_judge::OrientationSensorJudge,
};
use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{
    CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler, uptime_millis,
};
use native_framework::native_sensor_manager_reference::{ListenerReference, SensorChanged, SensorReference};
use native_framework::native_system_sensor_manager::ContextSensorManager;
use native_monitor_client::Monitor;
use once_cell::sync::OnceCell;
use std::{error::Error, io, sync::{Arc, Mutex, Weak}};

type AnyError = Box<dyn Error + Send + Sync>;
const TYPE_ACCELEROMETER: i32 = 1;
const TYPE_DEVICE_ORIENTATION: i32 = 27;
const TOUCH_DELAY: i64 = 500_000_000;
static LOG: OnceCell<Result<bool, String>> = OnceCell::new();

enum Judge {
    OrientationSensor(Arc<OrientationSensorJudge>),
    Accelerometer(Box<AccelSensorJudge>),
}
struct State {
    judge: Option<Judge>,
    current_rotation: i32,
    enabled: bool,
    resolver: Option<Arc<native_framework::native_local_services::LocalService>>,
}
struct SensorCallback(Weak<WindowOrientationListener>);
impl SensorChanged for SensorCallback {
    fn owner_name(&self) -> &'static str {
        "com.android.server.wm.WindowOrientationListener"
    }
    fn source_root(&self) -> Result<Option<native_framework::native_application_abi::SourceLease>, CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Some(native_framework::native_application_abi::SourceLease::Rust(owner.source()?)))
    }
    fn changed(&self, values: &[f32], timestamp: i64) -> Result<(), CallbackFailure> {
        let owner = self.0.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _source = owner.source()?;
        owner.sensor_changed(values, timestamp)
    }
}
trait EvaluationTarget: Send + Sync {
    fn run(&self) -> Result<(), CallbackFailure>;
}
struct RunEvaluation(Arc<OrientationSource>);
impl EvaluationTarget for RunEvaluation {
    fn run(&self) -> Result<(), CallbackFailure> {
        self.0.rotation.evaluate_orientation_sensor()
    }
}
struct Evaluation(Arc<dyn EvaluationTarget>);
struct EvaluationDispatch;
impl TypedEventDispatcher<Evaluation> for EvaluationDispatch {
    fn dispatch(&self, event: Evaluation) {
        self.try_dispatch(event).expect("orientation evaluation Runnable failed");
    }
    fn try_dispatch(&self, event: Evaluation) -> Result<(), CallbackFailure> {
        event.0.run()
    }
}

/// One listener per original DisplayRotation. No private sensor queue, engine or thread.
pub(in crate::window_manager) struct WindowOrientationListener {
    context: NativeApplicationContext,
    handler: Handler,
    evaluation_handler: TypedHandler<Evaluation>,
    evaluation_token: CallbackToken,
    manager: ContextSensorManager,
    sensor: Option<SensorReference>,
    listener: ListenerReference,
    parent: OnceCell<Weak<dyn OrientationEnclosing>>,
    default_rotation: i32,
    rate:i32,
    sensor_type_name:Option<Vec<u16>>,
    monitor: Monitor,
    state: Mutex<State>,
}
impl WindowOrientationListener {
    pub(in crate::window_manager) fn new(context: NativeApplicationContext, handler: Handler, default_rotation: i32,
        config: SystemServerDeviceConfig) -> Result<Arc<Self>, AnyError> {
        LOG.get_or_init(|| native_framework::native_system_properties::get_boolean(
            "debug.orientation.log", false).map_err(|error| error.to_string()))
            .as_ref().map_err(|error| io::Error::new(io::ErrorKind::Other, error.clone()))?;
        let manager = ContextSensorManager::get(&context)?;
        let mut wake = None;
        let mut non_wake = None;
        for sensor in manager.all_sensors() {
            if sensor.sensor_type == TYPE_DEVICE_ORIENTATION {
                if sensor.is_wake_up_sensor() { wake = Some(sensor); }
                else { non_wake = Some(sensor); }
            }
        }
        let (sensor, judge) = if let Some(sensor) = wake.or(non_wake) {
            let judge = OrientationSensorJudge::new(config, &context.main_thread_handler()?)?;
            (Some(sensor), Some(Judge::OrientationSensor(Arc::new(judge))))
        } else {
            let sensor = manager.default_sensor(TYPE_ACCELEROMETER);
            let judge = if sensor.is_some() {
                let tilt = context.context_int_array(
                    crate::window_manager::wms_instance::resources::CONFIG_AUTOROTATIONTILTTOLERANCE)?;
                let (judge, valid) = AccelSensorJudge::new(&tilt);
                if !valid {
                    native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM,
                        "WindowOrientationListener",
                        "config_autoRotationTiltTolerance contains an invalid range or length", None);
                }
                Some(Judge::Accelerometer(Box::new(judge)))
            } else { None };
            (sensor, judge)
        };
        Ok(Arc::new_cyclic(|weak| Self {
            listener: manager.listener(Arc::new(SensorCallback(weak.clone()))),
            evaluation_handler: handler.typed(Arc::new(EvaluationDispatch)),
            evaluation_token: CallbackToken::new(),
            context, handler, manager, sensor, default_rotation, rate:2, sensor_type_name:None, parent: OnceCell::new(),
            monitor: Monitor::new(),
            state: Mutex::new(State { judge, current_rotation: -1, enabled: false, resolver: None }),
        }))
    }
    pub(super) fn bind_rotation(&self, owner: &Arc<DisplayRotation>) {
        let same_owner: Arc<dyn OrientationEnclosing> = owner.clone();
        assert!(self.parent.set(Arc::downgrade(&same_owner)).is_ok(),
            "constructor publishes one enclosing DisplayRotation");
    }
    fn source(&self) -> Result<Arc<OrientationSource>, CallbackFailure> {
        self.parent.get().and_then(Weak::upgrade)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.orientation_source()
    }
    pub(in crate::window_manager) fn set_current_rotation(&self, rotation: i32) {
        let _monitor = self.monitor.enter();
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_rotation = rotation;
    }
    pub(in crate::window_manager) fn can_detect_orientation(&self) -> bool {
        let _monitor = self.monitor.enter();
        self.sensor.is_some()
    }
    pub(in crate::window_manager) fn proposed_rotation(&self) -> i32 {
        let _monitor = self.monitor.enter();
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.enabled { return -1; }
        match state.judge.as_ref() {
            Some(Judge::OrientationSensor(judge)) => judge.proposed_rotation(),
            Some(Judge::Accelerometer(judge)) => judge.proposed_rotation(),
            None => -1,
        }
    }
    pub(in crate::window_manager) fn should_stay_enabled_while_dreaming(&self) -> Result<bool, CallbackFailure> {
        let enabled = self.context.context_boolean_classified(
            crate::window_manager::wms_instance::resources::CONFIG_FORCEORIENTATIONLISTENERENABLEDWHILEDREAMING)
            .map_err(|mut error| match error.original.take() {
                Some(original) => native_framework::native_binder_death::failure::status_to_callback_failure(
                    binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
                None => CallbackFailure::new(error),
            })?;
        if enabled { return Ok(true); }
        let sensor = self.sensor.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(sensor.sensor_type == TYPE_DEVICE_ORIENTATION && sensor.is_wake_up_sensor())
    }
    pub(in crate::window_manager) fn enable(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let Some(sensor) = self.sensor.as_ref() else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "WindowOrientationListener", "Cannot detect sensors. Not enabled");
            return Ok(());
        };
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enabled {
            return Ok(());
        }
        if LOG.get().and_then(|value| value.as_ref().ok()).copied().unwrap_or(false) {
            native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
                "WindowOrientationListener", "WindowOrientationListener enabled clearCurrentRotation=true");
        }
        self.reset_judge(true);
        // Native manager preserves original sampling/UI rate, accel batching/fallback,
        // same listener identity and UiThread handler. Java ignores registerListener's bool.
        let _accepted = self.manager.register(&self.listener, Some(sensor), self.rate, Some(&self.handler),
            if sensor.sensor_type == TYPE_ACCELEROMETER { 100_000 } else { 0 })?;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enabled = true;
        Ok(())
    }
    pub(in crate::window_manager) fn disable(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        if self.sensor.is_none() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "WindowOrientationListener", "Cannot detect sensors. Invalid disable");
            return Ok(());
        }
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enabled {
            if LOG.get().and_then(|value| value.as_ref().ok()).copied().unwrap_or(false) {
                native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
                    "WindowOrientationListener", "WindowOrientationListener disabled");
            }
            self.manager.unregister(&self.listener)?;
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enabled = false;
        }
        Ok(())
    }
    fn orientation_judge(&self) -> Option<Arc<OrientationSensorJudge>> {
        match self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).judge.as_ref() {
            Some(Judge::OrientationSensor(judge)) => Some(judge.clone()),
            _ => None,
        }
    }
    fn reset_judge(&self, clear: bool) {
        if let Some(judge) = self.orientation_judge() {
            let remove = judge.with_touch(|touch| {
                if clear { touch.proposed_rotation = -1; touch.desired_rotation = -1; }
                touch.touching = false;
                touch.touch_ended_timestamp_nanos = i64::MIN;
                let scheduled = touch.evaluation_scheduled;
                touch.evaluation_scheduled = false;
                scheduled
            });
            if remove { self.handler.remove_callbacks(self.evaluation_token, None); }
        } else {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(Judge::Accelerometer(judge)) = state.judge.as_mut() { judge.reset(clear); }
        }
    }
    pub(in crate::window_manager) fn on_touch_start(&self) {
        let _monitor = self.monitor.enter();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match state.judge.as_mut() {
            Some(Judge::OrientationSensor(judge)) => judge.on_touch_start(),
            Some(Judge::Accelerometer(judge)) => judge.on_touch_start(),
            None => {},
        }
    }
    pub(in crate::window_manager) fn on_touch_end(&self) -> Result<(), CallbackFailure> {
        let when = elapsed_nanos()?;
        let _monitor = self.monitor.enter();
        if let Some(judge) = self.orientation_judge() {
            if judge.on_touch_end(when) { self.schedule_evaluation(&judge, elapsed_nanos()?)?; }
        } else {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(Judge::Accelerometer(judge)) = state.judge.as_mut() { judge.on_touch_end(when); }
        }
        Ok(())
    }
    fn schedule_evaluation(&self, judge: &OrientationSensorJudge, now: i64)
        -> Result<(), CallbackFailure> {
        let delay = judge.with_touch(|touch| {
            if touch.evaluation_scheduled || touch.desired_rotation == touch.proposed_rotation
                || touch.touching { return None; }
            let next = touch.touch_ended_timestamp_nanos.wrapping_add(TOUCH_DELAY);
            if now >= next { return None; }
            // Original long difference -> float MILLIS_PER_NANO multiplication -> Math.ceil.
            Some(((next.wrapping_sub(now) as f32 * 0.000001).ceil() as i64).max(0) as u64)
        });
        let Some(delay) = delay else { return Ok(()); };
        let source = self.source()?;
        let result = self.evaluation_handler.send_delayed(Evaluation(Arc::new(RunEvaluation(source.clone()))), delay,
            MessageOptions { callback_token: Some(self.evaluation_token), ..MessageOptions::default() });
        match result {
            Ok(()) | Err(HandlerError::QueueClosed) => {},
            Err(HandlerError::CallbackFailed(error)) =>
                return Err(error),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        judge.with_touch(|touch| touch.evaluation_scheduled = true);
        Ok(())
    }
    fn evaluate_locked(&self, judge: &OrientationSensorJudge) -> Result<Option<i32>, CallbackFailure> {
        let remove = judge.with_touch(|touch| {
            let old = touch.evaluation_scheduled; touch.evaluation_scheduled = false; old
        });
        if remove { self.handler.remove_callbacks(self.evaluation_token, None); }
        if judge.with_touch(|touch| touch.desired_rotation == touch.proposed_rotation) { return Ok(None); }
        let now = elapsed_nanos()?;
        let rotation = judge.with_touch(|touch| {
            if touch.touching || now < touch.touch_ended_timestamp_nanos.wrapping_add(TOUCH_DELAY) {
                None
            } else {
                touch.proposed_rotation = touch.desired_rotation;
                Some(touch.proposed_rotation)
            }
        });
        if rotation.is_none() { self.schedule_evaluation(judge, now)?; }
        Ok(rotation.filter(|rotation| *rotation >= 0))
    }
    pub(super) fn evaluate_orientation_sensor(&self) -> Result<(), CallbackFailure> {
        let rotation = {
            let _monitor = self.monitor.enter();
            let judge = self.orientation_judge().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            judge.with_touch(|touch| touch.evaluation_scheduled = false);
            self.evaluate_locked(&judge)?
        };
        if let Some(rotation) = rotation { self.source()?.rotation.on_proposed_rotation_changed(rotation)?; }
        Ok(())
    }
    fn finalize_rotation(&self, judge: &OrientationSensorJudge, rotation: i32)
        -> Result<(), CallbackFailure> {
        let proposed = {
            let _monitor = self.monitor.enter();
            judge.with_touch(|touch| touch.desired_rotation = rotation);
            self.evaluate_locked(judge)?
        };
        if let Some(proposed) = proposed {
            let now = uptime_millis() as i64;
            judge.with_touch(|touch| {
                touch.last_resolution = proposed; touch.last_resolution_uptime = now;
            });
            self.source()?.rotation.on_proposed_rotation_changed(proposed)?;
        }
        Ok(())
    }
    fn sensor_changed(&self, values: &[f32], timestamp: i64) -> Result<(), CallbackFailure> {
        if let Some(judge) = self.orientation_judge() {
            let value = *values.first().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(
                Some(&"length=0; index=0".to_utf16_vec())))?;
            let reported = value as i32;
            if !(0..=3).contains(&reported) { return Ok(()); }
            native_framework::native_framework_stats_log_activity::device_rotated(timestamp, reported);
            let source = self.source()?;
            if source.rotation.is_rotation_resolver_enabled()? {
                if source.rotation.is_keyguard_showing_and_not_occluded()? {
                    let last = judge.with_touch(|touch| touch.last_resolution);
                    let reuse = if last != -1 {
                        let now = uptime_millis() as i64;
                        let then = judge.with_touch(|touch| touch.last_resolution_uptime);
                        let (_, timeout) = judge.timeouts();
                        now.wrapping_sub(then) < timeout
                    } else { false };
                    let rotation = if reuse {
                        let last = judge.with_touch(|touch| touch.last_resolution);
                        native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
                            "WindowOrientationListener", &format!("Reusing the last rotation resolution: {last}"));
                        last
                    } else { self.default_rotation };
                    return self.finalize_rotation(&judge, rotation);
                }
                let current = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .resolver.clone();
                let resolver = current.or_else(|| native_framework::native_local_services::LocalService::get(
                    "android.rotationresolver.RotationResolverInternal").map(Arc::new));
                if let Some(resolver) = resolver {
                    self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).resolver = Some(resolver);
                    return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                        "registered RotationResolverInternal request/cancellation receiver is not paired")));
                }
                // A real absent LocalService takes the original sensor-only fallback.
            }
            return self.finalize_rotation(&judge, reported);
        }
        let proposed = {
            let _monitor = self.monitor.enter();
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let current = state.current_rotation;
            match state.judge.as_mut() {
                Some(Judge::Accelerometer(judge)) => judge.on_sensor_changed(values, timestamp, current)
                    .map_err(|error| CallbackFailure::new(io::Error::new(io::ErrorKind::InvalidData, error)))?,
                _ => None,
            }
        };
        if let Some(rotation) = proposed { self.source()?.rotation.on_proposed_rotation_changed(rotation)?; }
        Ok(())
    }
}
fn elapsed_nanos() -> Result<i64, CallbackFailure> {
    let mut time = std::mem::MaybeUninit::<libc::timespec>::uninit();
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, time.as_mut_ptr()) } != 0 {
        return Err(CallbackFailure::new(io::Error::last_os_error()));
    }
    let time = unsafe { time.assume_init() };
    #[cfg(target_pointer_width = "32")]
    let nanos = i64::from(time.tv_sec).wrapping_mul(1_000_000_000).wrapping_add(i64::from(time.tv_nsec));
    #[cfg(target_pointer_width = "64")]
    let nanos = time.tv_sec.wrapping_mul(1_000_000_000).wrapping_add(time.tv_nsec);
    Ok(nanos)
}

impl WindowOrientationListener {
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::line_prefix_str;
        let _monitor=self.monitor.enter();
        line_prefix_str(writer,prefix,"WindowOrientationListener")?;
        let mut prefix=prefix.to_vec();prefix.extend([32,32]);
        let enabled=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enabled;
        line_prefix_str(writer,&prefix,&format!("mEnabled={enabled}"))?;
        let rotation=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_rotation;
        line_prefix_str(writer,&prefix,&format!("mCurrentRotation={}",native_framework::native_surface::Surface::rotation_to_string(rotation)))?;
        let mut text=prefix.clone();text.extend("mSensorType=".encode_utf16());text.extend(self.sensor_type_name.as_ref().map_or("null".to_utf16_vec(),Clone::clone));
        crate::window_manager::wms_instance::anr_diagnostics::line(writer,&text)?;
        let mut text=prefix.clone();text.extend("mSensor=".encode_utf16());
        if let Some(sensor)=self.sensor.as_ref(){
            // SAFETY: the final SensorReference is issued by this same Context's
            // SystemSensorManager and both remain retained through RETURN.
            text.extend(unsafe{native_framework::native_system_sensor_manager::sensor_reference_diagnostic_text(sensor)});
        }else{text.extend("null".encode_utf16());}
        crate::window_manager::wms_instance::anr_diagnostics::line(writer,&text)?;
        line_prefix_str(writer,&prefix,&format!("mRate={}",self.rate))?;
        let (orientation,accel)={let state=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match state.judge.as_ref(){Some(Judge::OrientationSensor(judge))=>(Some(judge.clone()),None),
                Some(Judge::Accelerometer(judge))=>(None,Some(judge.anr_dump_fields())),None=>(None,None)}};
        if let Some(judge)=orientation{judge.dump_anr(writer,&prefix)?;}
        if let Some(fields)=accel{fields.dump_anr(writer,&prefix)?;}
        Ok(())
    }
}
