// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared Android 14 interpolator instances and their original HWUI peers.

#[cfg(not(native_framework_libcore))]
extern crate self as native_interpolator_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_path;

use crate::native_graphics_path::Path;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

extern "C" {
    fn native_hwui_interpolator_accelerate_decelerate() -> *mut c_void;
    fn native_hwui_interpolator_decelerate(factor: f32) -> *mut c_void;
    fn native_hwui_interpolator_accelerate(factor:f32)->*mut c_void;
    fn native_hwui_interpolator_anticipate(tension: f32) -> *mut c_void;
    fn native_hwui_interpolator_overshoot(tension: f32) -> *mut c_void;
    fn native_hwui_interpolator_anticipate_overshoot(tension: f32) -> *mut c_void;
    fn native_hwui_interpolator_cycle(cycles: f32) -> *mut c_void;
    fn native_hwui_interpolator_bounce() -> *mut c_void;
    fn native_hwui_interpolator_linear() -> *mut c_void;
    fn native_hwui_interpolator_path(x: *const f32, y: *const f32, count: usize) -> *mut c_void;
}

enum Interpolator {
    Path { x: Vec<f32>, y: Vec<f32>, changing_configurations: AtomicU32 },
    Decelerate { factor: f32, changing_configurations: AtomicU32 },
    Accelerate{factor:f32,changing_configurations:AtomicU32},
    Anticipate { tension: f32, changing_configurations: AtomicU32 },
    Overshoot { tension: f32, changing_configurations: AtomicU32 },
    AnticipateOvershoot { tension: f32, changing_configurations: AtomicU32 },
    Cycle { cycles: f32, changing_configurations: AtomicU32 },
    Bounce { changing_configurations: AtomicU32 },
    AccelerateDecelerate { changing_configurations: AtomicU32 },
    Linear { changing_configurations: AtomicU32 },
    Functional { interpolation: Arc<dyn Fn(f32) -> f32 + Send + Sync>,
        changing_configurations: AtomicU32 },
}

/// Platform Rust strong reference to the same immutable original interpolator.
/// The API wrapper transfers its existing Arc, not an algorithm/state copy.
#[derive(Clone)]
pub struct SharedInterpolator(Arc<Interpolator>);
impl SharedInterpolator {
    /// Adopt one same-owner API return without an internal retain/release C hop.
    pub fn from_api_owned(value: native_interpolator_client::Interpolator) -> Self {
        Self(unsafe { Arc::from_raw(value.into_owned_handle().cast::<Interpolator>()) })
    }
    /// Original interpolation on that same owner allocation.
    pub fn get_interpolation(&self, input: f32) -> f32 { interpolate(&self.0, input) }
    /// Original NativeInterpolatorFactory. The caller transfers the returned HWUI
    /// Interpolator once to its native PropertyAnimator.
    pub fn create_native(&self) -> Result<*mut c_void, std::io::Error> {
        unsafe {
            Ok(match self.0.as_ref() {
                Interpolator::Linear { .. } => native_hwui_interpolator_linear(),
                Interpolator::AccelerateDecelerate { .. } => native_hwui_interpolator_accelerate_decelerate(),
                Interpolator::Decelerate { factor, .. } => native_hwui_interpolator_decelerate(*factor),
                Interpolator::Accelerate { factor, .. } => native_hwui_interpolator_accelerate(*factor),
                Interpolator::Anticipate { tension, .. } => native_hwui_interpolator_anticipate(*tension),
                Interpolator::Overshoot { tension, .. } => native_hwui_interpolator_overshoot(*tension),
                Interpolator::AnticipateOvershoot { tension, .. } => native_hwui_interpolator_anticipate_overshoot(*tension),
                Interpolator::Cycle { cycles, .. } => native_hwui_interpolator_cycle(*cycles),
                Interpolator::Bounce { .. } => native_hwui_interpolator_bounce(),
                Interpolator::Path { x, y, .. } => native_hwui_interpolator_path(x.as_ptr(), y.as_ptr(), x.len()),
                Interpolator::Functional { .. } => return Err(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "original functional interpolator FallbackLUT consumer is not paired")),
            })
        }
    }
    /// Transfer this same Arc to the existing API-shaped return, without retain.
    pub fn into_api_owned(self) -> native_interpolator_client::Interpolator {
        unsafe { native_interpolator_client::Interpolator::from_owned_handle(
            Arc::into_raw(self.0).cast()) }
    }
    /// Same BaseInterpolator field, with no API callback or duplicate state.
    pub fn set_changing_configurations(&self, flags: u32) {
        configurations(&self.0).store(flags, Ordering::Relaxed);
    }
    /// Original BaseInterpolator configuration mask.
    pub fn changing_configurations(&self) -> u32 {
        configurations(&self.0).load(Ordering::Relaxed)
    }
}

/// Original default constructor for a platform Animation, retaining its own object.
pub fn shared_accelerate_decelerate() -> SharedInterpolator {
    SharedInterpolator(Arc::new(Interpolator::AccelerateDecelerate {
        changing_configurations: AtomicU32::new(0) }))
}

/// Same PathInterpolator constructor, without passing through its API C entry.
pub fn shared_cubic(x1: f32, y1: f32, x2: f32, y2: f32)
    -> Result<SharedInterpolator, native_interpolator_client::PathInterpolatorError> {
    let value = cubic(x1, y1, x2, y2).map_err(native_interpolator_client::PathInterpolatorError)?;
    Ok(SharedInterpolator(Arc::new(value)))
}

/// Same DecelerateInterpolator owner constructor for platform XML consumers.
pub fn shared_decelerate(factor: f32) -> SharedInterpolator {
    SharedInterpolator(Arc::new(Interpolator::Decelerate { factor,
        changing_configurations: AtomicU32::new(0) }))
}

/// Same AccelerateInterpolator owner, including the float-rounded double factor.
pub fn shared_accelerate(factor: f32) -> SharedInterpolator {
    SharedInterpolator(Arc::new(Interpolator::Accelerate { factor,
        changing_configurations: AtomicU32::new(0) }))
}

/// Original AnticipateInterpolator constructor.
pub fn shared_anticipate(tension: f32) -> SharedInterpolator {
    SharedInterpolator(Arc::new(Interpolator::Anticipate { tension,
        changing_configurations: AtomicU32::new(0) }))
}

/// Original OvershootInterpolator constructor.
pub fn shared_overshoot(tension: f32) -> SharedInterpolator {
    SharedInterpolator(Arc::new(Interpolator::Overshoot { tension,
        changing_configurations: AtomicU32::new(0) }))
}

/// Original AnticipateOvershootInterpolator with its two constructor arguments.
pub fn shared_anticipate_overshoot(tension: f32, extra_tension: f32) -> SharedInterpolator {
    SharedInterpolator(Arc::new(Interpolator::AnticipateOvershoot { tension: tension * extra_tension,
        changing_configurations: AtomicU32::new(0) }))
}

/// Original CycleInterpolator constructor.
pub fn shared_cycle(cycles: f32) -> SharedInterpolator {
    SharedInterpolator(Arc::new(Interpolator::Cycle { cycles,
        changing_configurations: AtomicU32::new(0) }))
}

/// Original stateless BounceInterpolator constructor.
pub fn shared_bounce() -> SharedInterpolator {
    SharedInterpolator(Arc::new(Interpolator::Bounce { changing_configurations: AtomicU32::new(0) }))
}

/// Original quadratic PathInterpolator, sampled by the same Path owner.
pub fn shared_quadratic(x: f32, y: f32)
    -> Result<SharedInterpolator, native_interpolator_client::PathInterpolatorError> {
    let mut path = Path::new().map_err(|_| native_interpolator_client::PathInterpolatorError(4))?;
    path.move_to(0.0, 0.0);
    path.quad_to(x, y, 1.0, 1.0);
    shared_path(&path)
}

/// Same LinearInterpolator constructor for platform XML consumers.
pub fn shared_linear() -> SharedInterpolator {
    SharedInterpolator(Arc::new(Interpolator::Linear { changing_configurations: AtomicU32::new(0) }))
}

/// Same Path sampling/validation algorithm used by the original API constructor.
pub fn shared_path(path: &Path) -> Result<SharedInterpolator,
    native_interpolator_client::PathInterpolatorError> {
    from_path(path).map(|value| SharedInterpolator(Arc::new(value)))
        .map_err(native_interpolator_client::PathInterpolatorError)
}

fn configurations(value: &Interpolator) -> &AtomicU32 {
    match value {
        Interpolator::Path { changing_configurations, .. }
        | Interpolator::Decelerate { changing_configurations, .. }
        | Interpolator::Accelerate{changing_configurations,..}
        | Interpolator::Anticipate { changing_configurations, .. }
        | Interpolator::Overshoot { changing_configurations, .. }
        | Interpolator::AnticipateOvershoot { changing_configurations, .. }
        | Interpolator::Cycle { changing_configurations, .. }
        | Interpolator::Bounce { changing_configurations }
        | Interpolator::AccelerateDecelerate { changing_configurations }
        | Interpolator::Linear { changing_configurations }
        | Interpolator::Functional { changing_configurations, .. } => changing_configurations,
    }
}

/// Original platform lambda implementing the same Interpolator interface.
/// InsetsController's immutable curves remain objects retained by animations;
/// evaluation is not moved into the caller or replaced by a different curve.
/// This typed constructor is internal to the original Framework product.
pub fn functional(interpolation: impl Fn(f32) -> f32 + Send + Sync + 'static)
    -> native_interpolator_client::Interpolator {
    let value = Arc::new(Interpolator::Functional { interpolation: Arc::new(interpolation),
        changing_configurations: AtomicU32::new(0) });
    unsafe { native_interpolator_client::Interpolator::from_owned_handle(Arc::into_raw(value).cast()) }
}

/// Original AccelerateDecelerateInterpolator() platform construction. Its immutable
/// sharing/default lifetime is decided by ValueAnimator, not a second static in this owner.
pub fn accelerate_decelerate() -> native_interpolator_client::Interpolator {
    shared_accelerate_decelerate().into_api_owned()
}

/// # Safety
/// Transfers one real original interpolator allocation to its same-cohort SDK.
// API: C:android.view.animation.AccelerateDecelerateInterpolator#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_interpolator_new_accelerate_decelerate() -> *const c_void {
    accelerate_decelerate().into_owned_handle()
}

/// Original LinearInterpolator() used by ValueAnimator.setInterpolator(null).
pub fn linear() -> native_interpolator_client::Interpolator {
    shared_linear().into_api_owned()
}

/// Original LinearInterpolator constructor, returning that same shared-owner object.
// API: C:android.view.animation.LinearInterpolator#<init>()
#[no_mangle]
pub extern "C" fn native_interpolator_new_linear()->*const c_void{linear().into_owned_handle()}
/// Original float-factor AccelerateInterpolator construction.
// API: C:android.view.animation.AccelerateInterpolator#<init>(float)
#[no_mangle]
pub extern "C" fn native_interpolator_new_accelerate(factor:f32)->*const c_void{
    shared_accelerate(factor).into_api_owned().into_owned_handle()
}

/// Original float-tension OvershootInterpolator construction.
// API: C:android.view.animation.OvershootInterpolator#<init>(float)
#[no_mangle]
pub extern "C" fn native_interpolator_new_overshoot(tension: f32) -> *const c_void {
    shared_overshoot(tension).into_api_owned().into_owned_handle()
}

/// Retains the application's original TimeInterpolator implementation as a
/// callable on the shared Frame owner.
// API: M:android.animation.TimeInterpolator#getInterpolation(float)
#[no_mangle]
pub extern "C" fn native_interpolator_new_callback(
    object: native_application_abi::SharedReference,
    interpolation: unsafe extern "C" fn(*const c_void, f32) -> f32,
) -> *const c_void {
    functional(move |input| {
        let object = &object;
        unsafe { interpolation(object.as_reference().as_ptr(), input) }
    }).into_owned_handle()
}

fn cubic(x1: f32, y1: f32, x2: f32, y2: f32) -> Result<Interpolator, i32> {
    let mut path = Path::new().map_err(|_| 4)?;
    path.move_to(0.0, 0.0);
    path.cubic_to(x1, y1, x2, y2, 1.0, 1.0);
    from_path(&path)
}

fn from_path(path: &Path) -> Result<Interpolator, i32> {
    let points = path.approximate(0.002);
    if points.len() < 6 || points.len() % 3 != 0 {
        return Err(1);
    }
    if points[1] != 0.0
        || points[2] != 0.0
        || points[points.len() - 2] != 1.0
        || points[points.len() - 1] != 1.0
    {
        return Err(1);
    }
    let count = points.len() / 3;
    let mut x = Vec::with_capacity(count);
    let mut y = Vec::with_capacity(count);
    let mut previous_x = 0.0_f32;
    let mut previous_fraction = 0.0_f32;
    for point in points.chunks_exact(3) {
        let fraction = point[0];
        let next_x = point[1];
        let next_y = point[2];
        if fraction == previous_fraction && next_x != previous_x {
            return Err(2);
        }
        if next_x < previous_x {
            return Err(3);
        }
        x.push(next_x);
        y.push(next_y);
        previous_x = next_x;
        previous_fraction = fraction;
    }
    Ok(Interpolator::Path { x, y, changing_configurations: AtomicU32::new(0) })
}

/// Original PathInterpolator(Path) platform constructor. The caller retains the original
/// Path through the synchronous sampling; no Path or interpolation engine is copied.
pub fn path(path: &Path) -> Result<native_interpolator_client::Interpolator,
    native_interpolator_client::PathInterpolatorError> {
    let value = from_path(path).map_err(native_interpolator_client::PathInterpolatorError)?;
    Ok(unsafe { native_interpolator_client::Interpolator::from_owned_handle(
        Arc::into_raw(Arc::new(value)).cast()) })
}

/// Constructs a cubic PathInterpolator via the original SkPath approximation.
/// Returns the Java validation boundary as status 1/2/3, or 4 on allocation.
///
/// # Safety
/// `out` must be writable; a successful result owns one reference.
#[no_mangle]
pub unsafe extern "C" fn native_interpolator_new_cubic(
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    out: *mut *const c_void,
) -> i32 {
    match cubic(x1, y1, x2, y2) {
        Ok(value) => {
            *out = Arc::into_raw(Arc::new(value)).cast();
            0
        }
        Err(code) => code,
    }
}

/// Constructs the original DecelerateInterpolator with its supplied factor.
#[no_mangle]
pub extern "C" fn native_interpolator_new_decelerate(factor: f32) -> *const c_void {
    Arc::into_raw(Arc::new(Interpolator::Decelerate {
        factor, changing_configurations: AtomicU32::new(0),
    })).cast()
}

/// Original BaseInterpolator.setChangingConfiguration after XML attributes.
/// # Safety
/// `value` borrows a live shared-owner interpolator.
#[no_mangle]
pub unsafe extern "C" fn native_interpolator_set_changing_configurations(
    value: *const c_void, flags: u32,
) {
    configurations(&*value.cast::<Interpolator>()).store(flags, Ordering::Relaxed);
}

/// Original BaseInterpolator.getChangingConfiguration value.
/// # Safety
/// `value` borrows a live shared-owner interpolator.
#[no_mangle]
pub unsafe extern "C" fn native_interpolator_changing_configurations(
    value: *const c_void,
) -> u32 {
    configurations(&*value.cast::<Interpolator>()).load(Ordering::Relaxed)
}

/// # Safety
/// `value` is a live reference from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_interpolator_retain(value: *const c_void) {
    Arc::<Interpolator>::increment_strong_count(value.cast());
}

/// # Safety
/// Consumes one live reference from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_interpolator_release(value: *const c_void) {
    drop(Arc::<Interpolator>::from_raw(value.cast()));
}

/// Executes the original Java getInterpolation float operations.
///
/// # Safety
/// `value` is a live reference from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_interpolator_get_interpolation(
    value: *const c_void,
    input: f32,
) -> f32 {
    interpolate(&*value.cast::<Interpolator>(), input)
}

fn interpolate(value: &Interpolator, input: f32) -> f32 {
    match value {
        Interpolator::Path { x, y, .. } => {
            if input <= 0.0 {
                return 0.0;
            }
            if input >= 1.0 {
                return 1.0;
            }
            let mut start = 0_usize;
            let mut end = x.len() - 1;
            while end - start > 1 {
                let middle = (start + end) / 2;
                if input < x[middle] {
                    end = middle;
                } else {
                    start = middle;
                }
            }
            let range = x[end] - x[start];
            if range == 0.0 {
                return y[start];
            }
            let fraction = (input - x[start]) / range;
            y[start] + fraction * (y[end] - y[start])
        }
        Interpolator::Decelerate { factor, .. } => {
            if *factor == 1.0 {
                1.0 - (1.0 - input) * (1.0 - input)
            } else {
                let base = 1.0_f32 - input;
                let exponent = 2.0_f32 * factor;
                (1.0_f64 - f64::from(base).powf(f64::from(exponent))) as f32
            }
        }
        Interpolator::Accelerate{factor,..}=>{
            if *factor==1.0{input*input}else{f64::from(input).powf(f64::from(2.0_f32*factor)) as f32}
        }
        Interpolator::Anticipate { tension, .. } => anticipate(input, *tension),
        Interpolator::Overshoot { tension, .. } => overshoot(input - 1.0, *tension) + 1.0,
        Interpolator::AnticipateOvershoot { tension, .. } => {
            if input < 0.5 { 0.5 * anticipate(input * 2.0, *tension) }
            else { 0.5 * (overshoot(input * 2.0 - 2.0, *tension) + 2.0) }
        }
        Interpolator::Cycle { cycles, .. } =>
            (f64::from(2.0_f32 * cycles) * std::f64::consts::PI * f64::from(input)).sin() as f32,
        Interpolator::Bounce { .. } => {
            let t = input * 1.1226;
            if t < 0.3535 { bounce(t) }
            else if t < 0.7408 { bounce(t - 0.54719) + 0.7 }
            else if t < 0.9644 { bounce(t - 0.8526) + 0.9 }
            else { bounce(t - 1.0435) + 0.95 }
        }
        Interpolator::AccelerateDecelerate { .. } => {
            // Java adds in float space, promotes for Math.cos, casts before adding 0.5f.
            ((f64::from(input + 1.0) * std::f64::consts::PI).cos() / 2.0) as f32 + 0.5
        }
        Interpolator::Linear { .. } => input,
        Interpolator::Functional { interpolation, .. } => interpolation(input),
    }
}

fn anticipate(t: f32, tension: f32) -> f32 { t * t * ((tension + 1.0) * t - tension) }
fn overshoot(t: f32, tension: f32) -> f32 { t * t * ((tension + 1.0) * t + tension) }
fn bounce(t: f32) -> f32 { t * t * 8.0 }
