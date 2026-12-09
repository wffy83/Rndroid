// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Framework SystemSensorManager construction on the existing shared libsensor owner.
//! Continuous and trigger event queues retain their original per-listener Looper.
//! Virtual-device policy and high-rate permission/Compat branches are not yet connected.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod events;
mod reference_owner;
mod trigger;
pub use events::{SensorEvent, SensorEventListener, SensorListener, SensorResult};
pub use trigger::{SensorTrigger, SensorTriggerEvent, SensorTriggerListener};

use crate::native_context_impl::NativeApplicationContext;
use native_handler_runtime::MessageQueue;
use native_monitor_client::Monitor;
use std::collections::BTreeMap;
use std::ffi::{c_char, c_void, CString};
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::Mutex;

#[repr(C)]
struct Bytes { data: *const u8, size: usize,
}
impl Bytes {
    // Same shared NewStringUTF platform codec, without JNI/VM or a second decoder/cache.
    unsafe fn copy(&self) -> Vec<u16> {
        let bytes = std::slice::from_raw_parts(self.data, self.size);
        let input = CString::new(bytes).expect("Sensor bridge truncates at first NUL");
        let length = native_string_utf_length(input.as_ptr());
        let mut result = vec![0; length];
        native_platform_string_decode(input.as_ptr(), result.as_mut_ptr());
        result
    }
}

#[repr(C)]
struct SensorFields {
    name: Bytes, vendor: Bytes, required_permission: Bytes, string_type: Bytes,
    version: i32, handle: i32, sensor_type: i32,
    max_range: f32, resolution: f32, power: f32,
    min_delay: i32, fifo_reserved_event_count: u32, fifo_max_event_count: u32,
    max_delay: i32, flags: u32, id: i32, uuid: [u8; 16],
}

extern "C" {
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
    fn native_system_sensor_manager_create(package: *const c_char) -> *mut c_void;
    fn native_system_sensor_manager_at(manager: *mut c_void, index: i32, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const SensorFields),
    ) -> bool;
}

/// Sensor value populated by the original translation, retaining Java UTF16 string values.
pub struct Sensor {
    pub name: Vec<u16>, pub vendor: Vec<u16>,
    pub required_permission: Vec<u16>, pub string_type: Vec<u16>,
    pub version: i32, pub handle: i32, pub sensor_type: i32,
    pub max_range: f32, pub resolution: f32, pub power: f32,
    pub min_delay: i32, pub fifo_reserved_event_count: i32, pub fifo_max_event_count: i32,
    pub max_delay: i32, pub flags: i32, pub id: i32,
    pub uuid_msb: i64, pub uuid_lsb: i64,
}

impl Sensor {
    /// Original Sensor.toString over its retained immutable sensor fields.
    pub fn diagnostic_text(&self)->Vec<u16>{
        let mut text="{Sensor name=\"".to_utf16_vec();text.extend_from_slice(&self.name);
        text.extend("\", vendor=\"".encode_utf16());text.extend_from_slice(&self.vendor);
        text.extend(format!("\", version={}, type={}, maxRange={}, resolution={}, power={}, minDelay={}}}",
            self.version,self.sensor_type,native_float_client::to_string(self.max_range),
            native_float_client::to_string(self.resolution),native_float_client::to_string(self.power),self.min_delay).encode_utf16());text
    }
    pub fn is_wake_up_sensor(&self) -> bool { self.flags & 1 != 0 }
    pub fn reporting_mode(&self) -> i32 { (self.flags & 14) >> 1 }
    fn event_value_count(&self, sdk: i32) -> SensorResult<usize> {
        if self.sensor_type == 11 && sdk <= 17 { return Ok(3); }
        const COUNTS: [usize; 43] = [0,3,3,3,3,1,1,1,1,3,3,5,1,1,6,4,6,1,1,1,5,1,
            1,1,1,1,1,1,16,1,1,1,2,16,1,6,1,6,6,6,9,9,2,
        ];
        let index = usize::try_from(self.sensor_type).map_err(|_| "negative sensor type")?;
        Ok(COUNTS.get(index).copied().unwrap_or(16))
    }
}

// Exactly Sensor.setType's cases, not every hardware sensor type. For example wrist tilt,
// pose 6DOF and heart beat retain the native string instead of introducing a new mapping.
fn framework_string_type(sensor_type: i32) -> Option<&'static str> {
    Some(match sensor_type {
        1 => "android.sensor.accelerometer", 2 => "android.sensor.magnetic_field",
        3 => "android.sensor.orientation", 4 => "android.sensor.gyroscope",
        5 => "android.sensor.light", 6 => "android.sensor.pressure",
        7 => "android.sensor.temperature", 8 => "android.sensor.proximity",
        9 => "android.sensor.gravity", 10 => "android.sensor.linear_acceleration",
        11 => "android.sensor.rotation_vector", 12 => "android.sensor.relative_humidity",
        13 => "android.sensor.ambient_temperature", 14 => "android.sensor.magnetic_field_uncalibrated",
        15 => "android.sensor.game_rotation_vector", 16 => "android.sensor.gyroscope_uncalibrated",
        17 => "android.sensor.significant_motion", 18 => "android.sensor.step_detector",
        19 => "android.sensor.step_counter", 20 => "android.sensor.geomagnetic_rotation_vector",
        21 => "android.sensor.heart_rate", 22 => "android.sensor.tilt_detector",
        23 => "android.sensor.wake_gesture", 24 => "android.sensor.glance_gesture",
        25 => "android.sensor.pick_up_gesture", 27 => "android.sensor.device_orientation",
        32 => "android.sensor.dynamic_sensor_meta", 34 => "android.sensor.low_latency_offbody_detect",
        35 => "android.sensor.accelerometer_uncalibrated", 36 => "android.sensor.hinge_angle",
        37 => "android.sensor.head_tracker", 38 => "android.sensor.accelerometer_limited_axes",
        39 => "android.sensor.gyroscope_limited_axes",
        40 => "android.sensor.accelerometer_limited_axes_uncalibrated",
        41 => "android.sensor.gyroscope_limited_axes_uncalibrated", 42 => "android.sensor.heading",
        _ => return None,
    })
}

unsafe extern "C" fn receive_sensor(context: *mut c_void, fields: *const SensorFields) {
    let f = &*fields;
    let sensor = Sensor {
        name: f.name.copy(), vendor: f.vendor.copy(),
        required_permission: f.required_permission.copy(),
        string_type: framework_string_type(f.sensor_type)
            .map_or_else(|| f.string_type.copy(), |s| s.to_utf16_vec()),
        version: f.version, handle: f.handle, sensor_type: f.sensor_type,
        max_range: f.max_range, resolution: f.resolution, power: f.power,
        min_delay: f.min_delay, fifo_reserved_event_count: f.fifo_reserved_event_count as i32,
        fifo_max_event_count: f.fifo_max_event_count as i32,
        max_delay: f.max_delay, flags: f.flags as i32, id: f.id,
        // JNI applies htonll to both native i64 words before UUID(long, long).
        uuid_msb: i64::from_be_bytes(f.uuid[..8].try_into().unwrap()),
        uuid_lsb: i64::from_be_bytes(f.uuid[8..].try_into().unwrap()),
    };
    *context.cast::<Option<Sensor>>() = Some(sensor);
}

/// One Framework instance. Only libsensor owns its package-shared native manager; clones of
/// this Arc share this instance's list and handle map, rather than reconstructing a manager.
pub struct SystemSensorManager {
    _context: native_application_abi::Reference,
    outer_context_source: Option<crate::native_sensor_manager_reference::OuterContextSource>,
    pub target_sdk: i32,
    pub package_debuggable: bool,
    // mMainLooper: retain the same shared queue, without allocating a Handler or thread.
    pub main_queue: MessageQueue,
    native: NonNull<c_void>,
    full_sensors: Vec<Arc<Sensor>>,
    handle_to_sensor: BTreeMap<i32, Arc<Sensor>>,
    listener_monitor: Monitor,
    listeners: Mutex<BTreeMap<usize, Arc<events::EventQueue>>>,
    trigger_monitor: Monitor,
    trigger_listeners: Mutex<BTreeMap<usize, Arc<trigger::TriggerEventQueue>>>,
}
// The native pointer belongs to libsensor's process cache, whose methods use its own mLock.
// There is deliberately no removeInstanceForPackage call on Framework instance destruction.
unsafe impl Send for SystemSensorManager {}
unsafe impl Sync for SystemSensorManager {}

impl SystemSensorManager {
    /// Export the SAME local instance supplied by PMS; DMS must not construct another one.
    pub fn reference(self: &Arc<Self>) -> crate::native_sensor_manager_reference::SensorManagerReference {
        unsafe extern "C" fn retain(context: *const c_void) {
            Arc::increment_strong_count(context.cast::<SystemSensorManager>());
        }
        unsafe extern "C" fn release(context: *const c_void) {
            Arc::decrement_strong_count(context.cast::<SystemSensorManager>());
        }
        unsafe { crate::native_sensor_manager_reference::SensorManagerReference::from_owned_reference(
            native_application_abi::Reference::from_raw_parts( Arc::into_raw(self.clone()).cast(), retain, release,
                ),
            &reference_owner::TABLE,
            )
            .with_outer_context_source(self.outer_context_source.clone()) }
    }
    pub fn new(context: NativeApplicationContext, main_queue: MessageQueue,
    )
        -> binder::Result<Arc<Self>> {
        let retained = context.shared_native_reference().into_reference();
        Self::construct(&context, main_queue, retained, None)
    }
    /// Same SystemSensorManager(Context,Looper) body selected by the original
    /// Context service-cache MISS. `context` is the live ContextImpl API view;
    /// `retained` preserves its shared fields/weak cache without an outer ring.
    /// # Safety
    /// `context` borrows the original ContextImpl SDK reference for this call;
    /// `retained` owns that same constructor-selected Context's shared field lease.
    /// The queue is its original main Looper queue, but construction need not run
    /// on that queue's thread. Any supplied outer source names the same captured
    /// Activity/Application; its root and retain/release operations keep the actual
    /// object, fields and independent code live through construction, failure
    /// readout and final foreign release RETURN. The returned manager owns the
    /// transferred queue/retained/source leases; no MAIN component borrow is added.
    pub unsafe fn construct_for_context(
        context: &native_application_abi::Reference,
        main_queue: MessageQueue,
        retained: native_application_abi::Reference,
        source: Option<crate::native_sensor_manager_reference::OuterContextSource>,
    ) -> Result<
        crate::native_sensor_manager_reference::SensorManagerReference,
        native_handler_runtime::CallbackFailure,
    > {
        let original = NativeApplicationContext::retain_api_reference(context)?;
        let _outer = source
            .as_ref()
            .map(crate::native_sensor_manager_reference::OuterContextSource::rooted)
            .transpose()?;
        let result = Self::construct(&original, main_queue, retained, source)
            .map(|manager| manager.reference())
            .map_err(native_binder_failure_sdk::status_to_callback_failure);
        result
    }
    fn construct(context: &NativeApplicationContext, main_queue: MessageQueue,
        retained: native_application_abi::Reference,
        outer_context_source: Option<crate::native_sensor_manager_reference::OuterContextSource>,
    ) -> binder::Result<Arc<Self>> {
        let (target_sdk, package_debuggable) = context.application_info().map_err(|error| {
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&error))
        })?;
        let package = CString::new(context.op_package_name()?).map_err(|_| {
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some("operation package contains NUL"),
            )
        })?;
        // getInstanceForPackage waits for the real sensorservice before taking its cache lock.
        let native = NonNull::new(unsafe { native_system_sensor_manager_create(package.as_ptr()) })
            .expect("libsensor getInstanceForPackage returned a null reference");
        let mut manager = Self { _context: retained,
            outer_context_source, target_sdk, package_debuggable, main_queue, native,
            full_sensors: Vec::new(), handle_to_sensor: BTreeMap::new(),
            listener_monitor: Monitor::new(), listeners: Mutex::new(BTreeMap::new()),
            trigger_monitor: Monitor::new(), trigger_listeners: Mutex::new(BTreeMap::new()),
        };
        for index in 0..=i32::MAX {
            let mut sensor: Option<Sensor> = None;
            if !unsafe { native_system_sensor_manager_at(manager.native.as_ptr(), index,
                (&mut sensor as *mut Option<Sensor>).cast(), receive_sensor,
                ) } { break; }
            let sensor = Arc::new(sensor.expect("sensor bridge omitted synchronous result"));
            manager.full_sensors.push(sensor.clone());
            manager.handle_to_sensor.insert(sensor.handle, sensor);
        }
        Ok(Arc::new(manager))
    }

    pub fn full_sensors(&self) -> &[Arc<Sensor>] { &self.full_sensors }
    pub fn sensor_for_handle(&self, handle: i32) -> Option<Arc<Sensor>> {
        self.handle_to_sensor.get(&handle).cloned()
    }
    /// Native Contexts currently denote the default device; virtual-device Context/policy is
    /// not implemented. Preserve native ordering and the original retained Sensor identities.
    pub fn default_sensor(&self, sensor_type: i32) -> Option<Arc<Sensor>> {
        self.default_sensor_with_wake_up(sensor_type,
            matches!(sensor_type, 8 | 17 | 22 | 23 | 24 | 25 | 26 | 32 | 34 | 36),
        )
    }
    pub fn default_sensor_with_wake_up(&self, sensor_type: i32, wake_up: bool,
    ) -> Option<Arc<Sensor>> {
        self.full_sensors.iter().find(|sensor| {
                sensor.sensor_type == sensor_type && sensor.is_wake_up_sensor() == wake_up
            }).cloned()
    }
}

/// Same Context service constructor, passed directly through its existing
/// dependency-inverted getter. No new exported C symbol or manager is added.
pub fn construct_context_manager(
    context: &native_application_abi::Reference,
    queue: MessageQueue,
    retained: native_application_abi::Reference,
    source: Option<crate::native_sensor_manager_reference::OuterContextSource>,
) -> Result<
    crate::native_sensor_manager_reference::SensorManagerReference,
    native_handler_runtime::CallbackFailure,
> {
    unsafe { SystemSensorManager::construct_for_context(context, queue, retained, source)
    }
}

/// Context.getSystemService(SENSOR_SERVICE), distinct from Power's explicit new instance.
#[derive(Clone)]
pub struct ContextSensorManager {
    manager: crate::native_sensor_manager_reference::SensorManagerReference,
    _context: NativeApplicationContext,
    // Last: first constructor-selected outer survives all foreign release RETURN.
    _outer: Option<native_application_abi::SharedReference>,
}
impl std::ops::Deref for ContextSensorManager {
    type Target = crate::native_sensor_manager_reference::SensorManagerReference;
    fn deref(&self) -> &Self::Target { &self.manager }
}
impl ContextSensorManager {
    pub fn get(context: &NativeApplicationContext) -> binder::Result<Self> {
        let manager = context.sensor_manager_from_factory(&construct_context_manager)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?
            .ok_or_else(|| {
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, None::<&str>)
            })?;
        let outer = manager
            .outer_context_source()
                .map(|source| source.rooted())
            .transpose()
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        Ok(Self {
            manager,
            _context: context.clone(),
            _outer: outer.map(|reference| unsafe {
                native_application_abi::SharedReference::from_owned(reference)
            }),
        })
    }
}

/// Original Sensor.toString on the same constructor-issued reference.
/// # Safety
/// `sensor` must come from this same SystemSensorManager owner. Its reference
/// and enclosing context/source remain retained through this call's RETURN.
pub unsafe fn sensor_reference_diagnostic_text(sensor:&crate::native_sensor_manager_reference::SensorReference)->Vec<u16>{
    reference_owner::sensor_diagnostic_text(sensor)
}
