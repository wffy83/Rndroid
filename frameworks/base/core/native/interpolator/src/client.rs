// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Strong client references to the single original interpolator owner DSO.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use native_application_abi::{Reference, SharedReference};

extern "C" {
    fn native_interpolator_new_cubic(
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        out: *mut *const c_void,
    ) -> i32;
    fn native_interpolator_new_decelerate(factor: f32) -> *const c_void;
    fn native_interpolator_new_accelerate(factor:f32)->*const c_void;
    fn native_interpolator_new_linear()->*const c_void;
    fn native_interpolator_new_overshoot(tension: f32) -> *const c_void;
    fn native_interpolator_new_callback(object: SharedReference,
        interpolation: unsafe extern "C" fn(*const c_void, f32) -> f32) -> *const c_void;
    fn native_interpolator_new_accelerate_decelerate() -> *const c_void;
    fn native_interpolator_retain(value: *const c_void);
    fn native_interpolator_release(value: *const c_void);
    fn native_interpolator_get_interpolation(value: *const c_void, input: f32) -> f32;
    fn native_interpolator_set_changing_configurations(value: *const c_void, flags: u32);
    fn native_interpolator_changing_configurations(value: *const c_void) -> u32;
}

/// Original PathInterpolator constructor validation or allocation failure.
#[derive(Debug)]
pub struct PathInterpolatorError(pub i32);
impl std::fmt::Display for PathInterpolatorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            1 => "The Path must start at (0,0) and end at (1,1)",
            2 => "The Path cannot have discontinuity in the X axis.",
            3 => "The Path cannot loop back on itself.",
            _ => "PathInterpolator allocation failed",
        })
    }
}
impl std::error::Error for PathInterpolatorError {}

/// One original shared-owner Interpolator, including platform functional curves.
pub struct Interpolator(NonNull<c_void>);
unsafe impl Send for Interpolator {}
unsafe impl Sync for Interpolator {}
impl Interpolator {
    /// Original LinearInterpolator constructor on the shared owner.
    pub fn linear()->Self{unsafe{Self::from_owned_handle(native_interpolator_new_linear())}}
    /// Original AccelerateInterpolator constructor preserving its factor and float operations.
    pub fn accelerate(factor:f32)->Self{unsafe{Self::from_owned_handle(native_interpolator_new_accelerate(factor))}}
    /// Original OvershootInterpolator constructed with the supplied tension.
    pub fn overshoot(tension: f32) -> Self {
        unsafe { Self::from_owned_handle(native_interpolator_new_overshoot(tension)) }
    }
    /// Wraps the original stateless or thread-safe TimeInterpolator lambda.
    /// The callback is owned by the curve. Entered APP images keep their linker
    /// handle for the lifetime of the process, as do the resident SDK owners.
    pub fn functional<F>(callback: F) -> Self
    where F: Fn(f32) -> f32 + Send + Sync + 'static {
        let reference = unsafe { SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(Arc::new(callback)).cast(),
            retain_callback::<F>,
            release_callback::<F>,
        )) };
        unsafe { Self::from_owned_handle(native_interpolator_new_callback(reference, interpolate_callback::<F>)) }
    }
    /// Adopts the original shared owner's one strong reference without copying the object.
    /// # Safety
    /// value is non-null and transfers exactly one original Interpolator owner reference;
    /// the owner is retained/retired by the existing same-version resident operations.
    pub unsafe fn from_owned_handle(value: *const c_void) -> Self {
        Self(NonNull::new(value.cast_mut()).expect("owned original Interpolator"))
    }
    /// Borrows and retains the same original owner object for synchronous SDK calls.
    /// # Safety
    /// value is non-null and remains a valid same-version Interpolator owner object
    /// throughout this retain; no foreign opaque layout is accepted.
    pub unsafe fn from_borrowed_handle(value: *const c_void) -> Self {
        native_interpolator_retain(value);
        Self::from_owned_handle(value)
    }
    /// Borrowed original API handle, with no Rust object state or owner duplication.
    pub fn as_native_handle(&self) -> *const c_void { self.0.as_ptr() }
    /// Transfers this one original owner reference through an API return, without retaining
    /// or copying the interpolator. The receiving same-version SDK adopts it once.
    pub fn into_owned_handle(self) -> *const c_void {
        let value = self.0.as_ptr();
        std::mem::forget(self);
        value
    }
    /// Runs the exact cubic Path.initPath sequence, including SkPath sampling.
    pub fn cubic(x1: f32, y1: f32, x2: f32, y2: f32) -> Result<Self, PathInterpolatorError> {
        let mut value = std::ptr::null();
        let code = unsafe { native_interpolator_new_cubic(x1, y1, x2, y2, &mut value) };
        if code != 0 {
            return Err(PathInterpolatorError(code));
        }
        Ok(Self(
            NonNull::new(value.cast_mut()).expect("PathInterpolator allocation"),
        ))
    }

    /// Constructs a DecelerateInterpolator retaining the exact factor.
    pub fn decelerate(factor: f32) -> Self {
        let value = unsafe { native_interpolator_new_decelerate(factor) }.cast_mut();
        Self(NonNull::new(value).expect("DecelerateInterpolator allocation"))
    }

    /// Original AccelerateDecelerateInterpolator(), using the shared owner.
    pub fn accelerate_decelerate() -> Self {
        unsafe { Self::from_owned_handle(native_interpolator_new_accelerate_decelerate()) }
    }

    /// Original float-space interpolation method, not a client-side approximation.
    pub fn get_interpolation(&self, input: f32) -> f32 {
        unsafe { native_interpolator_get_interpolation(self.0.as_ptr(), input) }
    }

    /// Sets the BaseInterpolator configuration mask at the original XML constructor slot.
    pub fn set_changing_configurations(&self, flags: u32) {
        unsafe { native_interpolator_set_changing_configurations(self.0.as_ptr(), flags) }
    }

    /// Returns the same shared-owner BaseInterpolator configuration mask.
    pub fn changing_configurations(&self) -> u32 {
        unsafe { native_interpolator_changing_configurations(self.0.as_ptr()) }
    }
}

// API: M:android.animation.TimeInterpolator#getInterpolation(float)
unsafe extern "C" fn retain_callback<F>(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<F>());
}

// API: M:android.animation.TimeInterpolator#getInterpolation(float)
unsafe extern "C" fn release_callback<F>(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<F>()));
}

// API: M:android.animation.TimeInterpolator#getInterpolation(float)
unsafe extern "C" fn interpolate_callback<F: Fn(f32) -> f32>(data: *const c_void, input: f32) -> f32 {
    (*data.cast::<F>())(input)
}
impl Clone for Interpolator {
    fn clone(&self) -> Self {
        unsafe { native_interpolator_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for Interpolator {
    fn drop(&mut self) {
        unsafe { native_interpolator_release(self.0.as_ptr()) }
    }
}
