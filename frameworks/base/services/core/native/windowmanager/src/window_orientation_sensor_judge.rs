// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! OrientationSensorJudge's same DeviceConfig, touch/proposal and memorization fields.
//! WOL owns its original monitor, delayed evaluator and real DisplayRotation callback.
//! A genuinely registered RotationResolver positive request remains separately unpaired.

#[cfg(native_services_image)]
use crate::native_activity_task_manager::ActivityTaskManagerLocalServiceLease as ActivityTaskManagerInternal;
#[cfg(not(native_services_image))]
use crate::native_activity_task_manager_internal_client::ActivityTaskManagerInternal;
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigProperties,
    NativeDeviceConfigListenerRegistration};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor};
use std::sync::{Arc, Mutex};

const NAMESPACE: &str = "window_manager";
const RESOLVER_TIMEOUT: &str = "rotation_resolver_timeout_millis";
const MEMORIZATION_TIMEOUT: &str = "rotation_memorization_timeout_millis";
const DEFAULT_RESOLVER_TIMEOUT: i64 = 700;
const DEFAULT_MEMORIZATION_TIMEOUT: i64 = 3_000;

type Listener = dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync;

struct Parameters {
    resolver_timeout: i64,
    memorization_timeout: i64,
}

struct State {
    config: SystemServerDeviceConfig,
    parameters: Mutex<Parameters>,
    touch: Mutex<TouchState>,
}

#[allow(dead_code)] // Sensor-event proposals read these original fields after screen-on enable.
pub(super) struct TouchState {
    pub(super) touching: bool,
    pub(super) touch_ended_timestamp_nanos: i64,
    pub(super) proposed_rotation: i32,
    pub(super) desired_rotation: i32,
    pub(super) evaluation_scheduled: bool,
    pub(super) last_resolution: i32,
    pub(super) last_resolution_uptime: i64,
}
impl State {
    fn read_parameters(&self) -> binder::Result<()> {
        // Original Java assignments are sequential. A failed second read must
        // not roll back the first value or impersonate an absent property.
        let resolver_timeout = self.config.get_long(NAMESPACE, RESOLVER_TIMEOUT,
            DEFAULT_RESOLVER_TIMEOUT)?;
        self.parameters.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .resolver_timeout = resolver_timeout;
        let memorization_timeout = self.config.get_long(NAMESPACE, MEMORIZATION_TIMEOUT,
            DEFAULT_MEMORIZATION_TIMEOUT)?;
        self.parameters.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .memorization_timeout = memorization_timeout;
        Ok(())
    }

    fn on_properties_changed(&self, properties: NativeDeviceConfigProperties)
        -> Result<(), CallbackFailure> {
        if properties.properties.contains_key(RESOLVER_TIMEOUT)
            || properties.properties.contains_key(MEMORIZATION_TIMEOUT) {
            self.read_parameters().map_err(CallbackFailure::new)?;
        }
        Ok(())
    }
}

#[allow(dead_code)]
pub(in crate::window_manager) struct OrientationSensorJudge {
    state: Arc<State>,
    _listener: Arc<Listener>,
    _registration: NativeDeviceConfigListenerRegistration,
    activity_task_manager_internal: Option<ActivityTaskManagerInternal>,
}

#[allow(dead_code)]
impl OrientationSensorJudge {
    pub(in crate::window_manager) fn proposed_rotation(&self) -> i32 {
        self.state.touch.lock().unwrap_or_else(std::sync::PoisonError::into_inner).proposed_rotation
    }
    /// `application_main_handler` is ActivityThread.currentApplication()
    /// .getMainExecutor(), not the sensor event UiThread Handler.
    pub(in crate::window_manager) fn new(config: SystemServerDeviceConfig,
        application_main_handler: &Handler) -> binder::Result<Self> {
        let state = Arc::new(State { config, parameters: Mutex::new(Parameters {
            resolver_timeout: 0, memorization_timeout: 0,
        }), touch: Mutex::new(TouchState {
            touching: false, touch_ended_timestamp_nanos: i64::MIN,
            proposed_rotation: -1, desired_rotation: -1,
            evaluation_scheduled: false, last_resolution: -1, last_resolution_uptime: 0,
        }) });
        let callback_state = Arc::clone(&state);
        let listener: Arc<Listener> = Arc::new(move |properties| {
            callback_state.on_properties_changed(properties)
        });
        // DeviceConfig registration happens first, then two live reads, then
        // LocalServices.getService(ActivityTaskManagerInternal.class).
        let registration = state.config.register_handler_namespace_listener(
            NAMESPACE, HandlerExecutor::new(application_main_handler),
            Arc::clone(&listener))?;
        state.read_parameters()?;
        let activity_task_manager_internal = ActivityTaskManagerInternal::get();
        Ok(Self { state, _listener: listener, _registration: registration,
            activity_task_manager_internal })
    }

    pub(in crate::window_manager) fn timeouts(&self) -> (i64, i64) {
        let parameters = self.state.parameters.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (parameters.resolver_timeout, parameters.memorization_timeout)
    }

    pub(in crate::window_manager) fn on_touch_start(&self) {
        self.state.touch.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .touching = true;
    }

    pub(in crate::window_manager) fn on_touch_end(&self, elapsed_nanos: i64) -> bool {
        let mut touch = self.state.touch.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        touch.touching = false;
        touch.touch_ended_timestamp_nanos = elapsed_nanos;
        touch.desired_rotation != touch.proposed_rotation
    }

    /// Only short original judge field accesses. The enclosing WOL monitor is
    /// held by callers; no Handler, sensor registration or consumer runs here.
    pub(super) fn with_touch<R>(&self, call: impl FnOnce(&mut TouchState) -> R) -> R {
        call(&mut self.state.touch.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

impl OrientationSensorJudge{
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16])->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::line_prefix_str;
        line_prefix_str(writer,prefix,"OrientationSensorJudge")?;let mut prefix=prefix.to_vec();prefix.extend([32,32]);
        macro_rules! read{($field:ident)=>{{self.state.touch.lock().unwrap_or_else(std::sync::PoisonError::into_inner).$field}};}
        line_prefix_str(writer,&prefix,&format!("mDesiredRotation={}",native_framework::native_surface::Surface::rotation_to_string(read!(desired_rotation))))?;
        line_prefix_str(writer,&prefix,&format!("mProposedRotation={}",native_framework::native_surface::Surface::rotation_to_string(read!(proposed_rotation))))?;
        line_prefix_str(writer,&prefix,&format!("mTouching={}",read!(touching)))?;
        line_prefix_str(writer,&prefix,&format!("mTouchEndedTimestampNanos={}",read!(touch_ended_timestamp_nanos)))?;
        line_prefix_str(writer,&prefix,&format!("mLastRotationResolution={}",read!(last_resolution)))
    }
}
