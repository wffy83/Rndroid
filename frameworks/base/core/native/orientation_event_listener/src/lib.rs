// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/OrientationEventListener.java
// Copyright (C) 2008 The Android Open Source Project

//! Original OrientationEventListener on its Context-cached SensorManager.
//! Sensor queues and their Looper remain in the original SystemSensorManager.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{Reference, SharedReference, SourceLease};
use native_handler_runtime::CallbackFailure;
use crate::native_sensor_manager_reference::{
    ListenerReference, SensorChanged, SensorManagerReference, SensorReference,
};
use crate::native_view::View;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, Weak},
};

struct Callback {
    instance: SharedReference,
    invoke: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    _image: SharedReference,
}
// A View listener retains its enclosing View per dispatch. A callback without
// a View retains its instance and image across accepted sensor deliveries.
enum Enclosing {
    View(Weak<View>),
    Resident,
}
struct State {
    orientation: i32,
    enabled: bool,
}
/// Original orientation listener, retaining its sensor/rate and same Context-cached manager.
pub struct OrientationEventListener {
    state: Mutex<State>,
    manager: SensorManagerReference,
    sensor: Option<SensorReference>,
    sensor_listener: once_cell::sync::OnceCell<ListenerReference>,
    rate: i32,
    callback: Arc<Callback>,
    enclosing: Enclosing,
}
impl OrientationEventListener {
    // The original Context cache must already own this SensorManager.
    unsafe fn new(
        manager: SensorManagerReference,
        rate: i32,
        callback: Callback,
        enclosing: Enclosing,
    ) -> Result<Arc<Self>, CallbackFailure> {
        // Original getDefaultSensor dereference precedes construction of the
        // inner SensorEventListenerImpl; no listener exists without a sensor.
        let sensor = manager.default_sensor(1);
        let this = Arc::new(Self {
            state: Mutex::new(State {
                orientation: -1,
                enabled: false,
            }),
            manager: unsafe { manager.into_inward() },
            sensor,
            sensor_listener: once_cell::sync::OnceCell::new(),
            rate,
            callback: Arc::new(callback),
            enclosing,
        });
        if this.sensor.is_some() {
            let listener = this
                .manager
                .listener(Arc::new(SensorCallback(Arc::downgrade(&this))));
            this.sensor_listener
                .set(listener)
                .unwrap_or_else(|_| unreachable!("original final sensor listener"));
        }
        Ok(this)
    }
    fn enclosing_source(&self) -> Result<SourceLease, CallbackFailure> {
        match &self.enclosing {
            Enclosing::View(view) => view.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,"Orientation listener escaped its original enclosing View")))
                .and_then(|view| view.reference())
                .map(|view| unsafe { SourceLease::from_reference(view.as_reference()) }),
            Enclosing::Resident => Ok(SourceLease::Rust(self.callback.clone())),
        }
    }
    /// Original canDetectOrientation: construction found a default accelerometer.
    pub fn can_detect_orientation(&self) -> bool {
        self.sensor.is_some()
    }
    /// Original enable registers the same sensor listener at its saved rate while disabled.
    /// Its Boolean result is ignored; only normal return commits enabled. A missing
    /// default sensor keeps the original warning and no-operation branch.
    pub fn enable(&self) -> Result<(), CallbackFailure> {
        if self.sensor.is_none() {
            crate::native_log_output::warning(
                0,
                "OrientationEventListener",
                "Cannot detect sensors. Not enabled",
            );
            return Ok(());
        }
        let enabled = self.state.lock().unwrap().enabled;
        if !enabled {
            // No original field guard spans registerListener or source callbacks.
            let _accepted = self.manager.register(
                self.sensor_listener.get().unwrap(),
                self.sensor.as_ref(),
                self.rate,
                None,
                0,
            )?;
            self.state.lock().unwrap().enabled = true;
        }
        Ok(())
    }
    /// Original disable unregisters when enabled, clearing the state only on normal return.
    /// A missing default sensor retains the original warning and unchanged state.
    pub fn disable(&self) -> Result<(), CallbackFailure> {
        if self.sensor.is_none() {
            crate::native_log_output::warning(
                0,
                "OrientationEventListener",
                "Cannot detect sensors. Invalid disable",
            );
            return Ok(());
        }
        let enabled = self.state.lock().unwrap().enabled;
        if enabled {
            self.manager
                .unregister(self.sensor_listener.get().unwrap())?;
            self.state.lock().unwrap().enabled = false;
        }
        Ok(())
    }
    unsafe fn changed(&self, values: &[f32]) -> Result<(), CallbackFailure> {
        let get = |index: usize| {
            values.get(index).copied().ok_or_else(|| {
                native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("length={}; index={index}", values.len())
                        .to_utf16_vec(),
                ))
            })
        };
        let x = -get(0)?;
        let y = -get(1)?;
        let z = -get(2)?;
        let magnitude = x * x + y * y;
        let mut orientation = -1;
        if magnitude * 4.0 >= z * z {
            let angle = (f64::from(-y).atan2(f64::from(x)) as f32) * 57.295_78_f32;
            orientation = 90i32.wrapping_sub(crate::native_java_math_sdk::round_float(angle));
            while orientation >= 360 {
                orientation -= 360;
            }
            while orientation < 0 {
                orientation += 360;
            }
        }
        // mOldListener is null in the actual constructed instance; no hidden
        // registerListener call is made by this consumer.
        let changed = {
            let mut state = self.state.lock().unwrap();
            if state.orientation == orientation {
                false
            } else {
                state.orientation = orientation;
                true
            }
        };
        if changed {
            // A View backedge needs its physical owner through dispatch.
            // Resident callback data is already owned by self.callback; its
            // separate source operation remains for actual sensor admission.
            let _source = match &self.enclosing {
                Enclosing::View(_) => Some(self.enclosing_source()?),
                Enclosing::Resident => None,
            };
            let failure = (self.callback.invoke)(self.callback.instance.as_ptr(), orientation);
            if !failure.is_null() {
                return Err(
                    CallbackFailure::from_owned_handle(failure)
                );
            }
        }
        Ok(())
    }
}
struct SensorCallback(Weak<OrientationEventListener>);
impl SensorChanged for SensorCallback {
    fn owner_name(&self) -> &'static str {
        "android.view.OrientationEventListener$SensorEventListenerImpl"
    }
    fn changed(&self, values: &[f32], _timestamp: i64) -> Result<(), CallbackFailure> {
        let this = self.0.upgrade().ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "registered original orientation listener lost its allocation",
            ))
        })?;
        unsafe { this.changed(values) }
    }
    fn source_root(&self) -> Result<Option<SourceLease>, CallbackFailure> {
        let this = self
            .0
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        this.enclosing_source().map(Some)
    }
}
// API: C:android.view.OrientationEventListener#<init>(android.content.Context)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<OrientationEventListener>());
}
// API: C:android.view.OrientationEventListener#<init>(android.content.Context)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<OrientationEventListener>()));
}
unsafe fn receiver(
    input: *const Reference,
) -> Result<Arc<OrientationEventListener>, CallbackFailure> {
    let input = input
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !input.has_class(REFERENCE_CLASS.identity())
    {
        return Err(native_throwable_sdk::class_cast_message(Some(
            &"Object cannot be cast to android.view.OrientationEventListener"
                .to_utf16_vec(),
        )));
    }
    Arc::increment_strong_count(input.as_ptr().cast::<OrientationEventListener>());
    Ok(Arc::from_raw(input.as_ptr().cast::<OrientationEventListener>()))
}
/// Constructs the original listener with this same Context and owner callback.
/// # Safety
/// Inputs borrow same-cohort constructor, callback and code metadata through return.
/// The optional View is the original callback's enclosing View. The callback's
/// actual object is shareable and the code loan outlives its last release.
/// Success initializes one owned listener in `output`.
// API: C:android.view.OrientationEventListener#<init>(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_orientation_event_listener_sdk_new(
    context: *const crate::native_view::object_abi::ConstructorContext,
    enclosing: *const crate::native_view::object_abi::Weak,
    instance: *const SharedReference,
    invoke: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    image: *const SharedReference,
    output: *mut SharedReference,
) -> *mut c_void {
    let result = (|| {
        let argument = context
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let active = crate::native_view::constructor_context::arguments(argument)?;
        let manager = active
            .context
            .sensor_manager(&crate::native_system_sensor_manager::construct_context_manager)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .rooted()?;
        // Hold the FIRST manager's outer through construction.
        let _outer = manager
            .outer_context_source()
            .map(|source| source.rooted())
            .transpose()?;
        let enclosing = match enclosing.as_ref() {
            Some(view) => Enclosing::View(crate::native_view::object_owner::weak_view(view.object.as_reference())?),
            None => Enclosing::Resident,
        };
        let callback = Callback {
            instance: instance
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .clone(),
            invoke,
            _image: image.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone(),
        };
        let this = OrientationEventListener::new(manager, 3, callback, enclosing)?;
        let reference = Reference::from_class_parts(
            Arc::into_raw(this).cast(),
            retain,
            release, REFERENCE_CLASS.identity());
        output.write(SharedReference::from_owned(reference));
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Return this same listener's actual default-sensor detection result.
/// # Safety
/// A supplied receiver is this issuer's live outward or inward member, borrowed
/// with its original source through return; output is exclusively writable.
// API: M:android.view.OrientationEventListener#canDetectOrientation()
#[no_mangle]
pub unsafe extern "C" fn native_orientation_event_listener_sdk_can_detect(
    input: *const Reference,
    output: *mut bool,
) -> *mut c_void {
    let result = (|| {
        output.write(receiver(input)?.can_detect_orientation());
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original enable or disable on the same listener and existing SensorManager queue.
/// # Safety
/// Borrow the original receiver/source through synchronous registration or removal.
/// Preserve the declaring callback's owner contract and independent source/code
/// through retained sensor delivery, failure and final foreign release RETURN.
// API: M:android.view.OrientationEventListener#enable(), M:android.view.OrientationEventListener#disable()
#[no_mangle]
pub unsafe extern "C" fn native_orientation_event_listener_sdk_enable(
    input: *const Reference,
    enabled: bool,
) -> *mut c_void {
    let result = (|| {
        let this = receiver(input)?;
        if enabled {
            this.enable()
        } else {
            this.disable()
        }
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
