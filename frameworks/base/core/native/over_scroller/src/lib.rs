// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/OverScroller.java
// Copyright (C) 2010 The Android Open Source Project

//! Original OverScroller/SplineOverScroller, shared by SystemGestures and View/APP scrolling.
//! Axis state and spline tables live only in Framework; APP interpolation runs outside its storage lock.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use crate::native_context_impl::NativeApplicationContext;
use crate::native_view::ViewContext;
use native_core_oj::native_java_math as math;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use std::sync::Arc;
pub mod sdk;

enum Interpolator {
    Viscous(ViscousFluidInterpolator),
    Linear,
    Supplied(Arc<sdk::abi::Interpolator>),
}

struct SplineTables { position: [f32; 101], time: [f32; 101] }
static SPLINES: Lazy<SplineTables> = Lazy::new(|| {
    let mut result = SplineTables { position: [0.0; 101], time: [0.0; 101] };
    let mut x_min = 0.0_f32;
    let mut y_min = 0.0_f32;
    let p1 = 0.5_f32 * 0.35_f32;
    let p2 = 1.0_f32 - (1.0_f32 - 0.35_f32);
    for i in 0..100 {
        let alpha = i as f32 / 100.0;
        let mut x_max = 1.0;
        let (x, coef) = loop {
            let x = x_min + (x_max - x_min) / 2.0;
            let coef = 3.0 * x * (1.0 - x);
            let tx = coef * ((1.0 - x) * p1 + x * p2) + x * x * x;
            if (tx - alpha).abs() < 1e-5 { break (x, coef); }
            if tx > alpha { x_max = x; } else { x_min = x; }
        };
        result.position[i] = coef * ((1.0 - x) * 0.5 + x) + x * x * x;
        let mut y_max = 1.0;
        let (y, coef) = loop {
            let y = y_min + (y_max - y_min) / 2.0;
            let coef = 3.0 * y * (1.0 - y);
            let dy = coef * ((1.0 - y) * 0.5 + y) + y * y * y;
            if (dy - alpha).abs() < 1e-5 { break (y, coef); }
            if dy > alpha { y_max = y; } else { y_min = y; }
        };
        result.time[i] = coef * ((1.0 - y) * p1 + y * p2) + y * y * y;
    }
    result.position[100] = 1.0;
    result.time[100] = 1.0;
    result
});
static DECELERATION_RATE: Lazy<f32> =
    Lazy::new(|| (0.78_f64.ln() / 0.9_f64.ln()) as f32);

struct ViscousFluidInterpolator;
static VISCOUS: Lazy<(f32, f32)> = Lazy::new(|| {
    let normalize = 1.0_f32 / viscous_fluid(1.0);
    (normalize, 1.0_f32 - normalize * viscous_fluid(1.0))
});
fn viscous_fluid(mut value: f32) -> f32 {
    value *= 8.0;
    if value < 1.0 { value -= 1.0 - (-(value as f64)).exp() as f32; }
    else {
        let start = 0.367_879_45_f32;
        value = 1.0 - ((1.0 - value) as f64).exp() as f32;
        value = start + value * (1.0 - start);
    }
    value
}
impl ViscousFluidInterpolator {
    fn new() -> Self { Lazy::force(&VISCOUS); Self }
    fn interpolate(&self, input: f32) -> f32 {
        viscous_fluid_interpolation(input)
    }
}

pub(crate) fn viscous_fluid_interpolation(input: f32) -> f32 {
    let value = VISCOUS.0 * viscous_fluid(input);
    if value > 0.0 { value + VISCOUS.1 } else { value }
}

// Original constructor defaults remain per-axis, including untouched fields.
struct SplineOverScroller {
    start: i32, current_position: i32, final_position: i32, velocity: i32,
    current_velocity: f32, deceleration: f32, start_time: i64, duration: i32,
    spline_duration: i32, spline_distance: i32, finished: bool, over: i32,
    friction: f32, state: i32, physical_coefficient: f32,
}
mod axis;

/// Original OverScroller instance. It has no process-global motion state.
pub struct OverScroller {
    x: SplineOverScroller, y: SplineOverScroller, flywheel: bool,
    mode: i32, interpolator: Interpolator,
}
pub(in crate::native_over_scroller) enum ScrollStep {
    Finished,
    Updated,
    Interpolate(Arc<sdk::abi::Interpolator>, f32),
}

fn java_signum(value: f32) -> f32 {
    if value == 0.0 || value.is_nan() { value } else { value.signum() }
}
impl OverScroller {
    /// Original constructor used by WMS with its actual display Context.
    pub fn new_for_system_context(context: &NativeApplicationContext) -> Result<Self, CallbackFailure> {
        Self::with_density(|| context.context_density().map_err(|error| error.into_callback_failure()), None)
    }

    /// Original null interpolator/flywheel-enabled constructor. Each axis
    /// evaluates the same Context getter at its own original constructor point.
    /// # Safety
    /// The actual Context is rooted on its owner through both resource reads.
    pub(crate) unsafe fn new(context: &dyn ViewContext) -> Result<Self, CallbackFailure> {
        unsafe { Self::with_interpolator(context, None) }
    }
    /// Original two-argument constructor. A non-null supplied interpolator does
    /// not initialize the unrelated default ViscousFluidInterpolator class.
    /// # Safety
    /// The actual Context is rooted on its owner through both resource reads.
    unsafe fn with_interpolator(context: &dyn ViewContext,
        interpolator: Option<Arc<sdk::abi::Interpolator>>) -> Result<Self, CallbackFailure> {
        Self::with_density(|| {
            let resources = unsafe { context.view_resources()? }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            crate::native_system_resources::density_for_resources(&resources)
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
        }, interpolator)
    }

    fn with_density(mut read_density: impl FnMut() -> Result<f32, CallbackFailure>,
        interpolator: Option<Arc<sdk::abi::Interpolator>>) -> Result<Self, CallbackFailure> {
        let interpolator = match interpolator { Some(value) => Interpolator::Supplied(value),
            None => Interpolator::Viscous(ViscousFluidInterpolator::new()) };
        Ok(Self { interpolator, mode: 0, flywheel: true,
            x: SplineOverScroller::new(&mut read_density)?,
            y: SplineOverScroller::new(&mut read_density)? })
    }
    /// Original finished predicate.
    pub fn is_finished(&self) -> bool { self.x.finished && self.y.finished }
    /// Original assignment, without moving either current position.
    pub fn force_finished(&mut self, finished: bool) {
        self.x.finished = finished; self.y.finished = finished;
    }
    /// Original getDuration: maximum of both independent axis durations.
    pub fn duration(&self) -> i32 { self.x.duration.max(self.y.duration) }
    /// Original setFinalX updates the same spline's distance and running state.
    pub fn set_final_x(&mut self, position: i32) { self.x.set_final_position(position); }
    /// Original extendDuration bases each axis on its own elapsed animation time.
    pub fn extend_duration(&mut self, extension: i32) {
        self.x.extend_duration(extension);
        self.y.extend_duration(extension);
    }
    /// Original independent x/y current positions.
    pub fn current(&self) -> [i32; 2] { [self.x.current_position, self.y.current_position] }
    /// Original independent axis final positions.
    pub fn final_position(&self) -> [i32; 2] { [self.x.final_position, self.y.final_position] }
    /// Original startScroll; each axis reads AnimationUtils at its own call.
    pub fn start_scroll(&mut self, start_x:i32,start_y:i32,dx:i32,dy:i32,duration:i32) {
        self.mode=0;self.x.start_scroll(start_x,dx,duration);self.y.start_scroll(start_y,dy,duration);
    }
    /// Sets both original spline coefficients, including an in-flight spline.
    pub fn set_friction(&mut self, friction: f32) {
        self.x.friction = friction;
        self.y.friction = friction;
    }
    /// AbsListView selects the original linear curve or the viscous default.
    pub(crate) fn set_linear_interpolation(&mut self, linear: bool) {
        self.interpolator = if linear {
            Interpolator::Linear
        } else {
            Interpolator::Viscous(ViscousFluidInterpolator::new())
        };
    }
    /// Original abortAnimation moves both axes before marking them finished.
    pub fn abort_animation(&mut self) { self.x.finish(); self.y.finish(); }
    /// Original current speed is the hypot of the two independent axis velocities.
    pub fn current_velocity(&self) -> f32 { math::hypot(self.x.current_velocity as f64, self.y.current_velocity as f64) as f32 }
    /// Original direction of this running OverScroller, relative to each original start.
    pub(crate) fn is_scrolling_in_direction(&self, vx: f32, vy: f32) -> bool {
        !self.is_finished()
            && java_signum(vx) == java_signum(self.x.final_position.wrapping_sub(self.x.start) as f32)
            && java_signum(vy) == java_signum(self.y.final_position.wrapping_sub(self.y.start) as f32)
    }
    /// Distance of an unbounded vertical fling before reaching an edge.
    pub(crate) fn spline_fling_distance(&self, velocity: i32) -> f64 {
        self.y.spline_distance_for(velocity)
    }
    /// Original vertical edge notification on the running Y spline only.
    pub(crate) fn notify_vertical_edge_reached(&mut self, start: i32, end: i32, over: i32) -> Result<(), CallbackFailure> {
        self.y.notify_edge_reached(start, end, over)
    }
    /// Original springBack always invokes both axis operations, even if X starts a spring.
    pub fn spring_back(&mut self,x:i32,y:i32,min_x:i32,max_x:i32,min_y:i32,max_y:i32)->bool {
        self.mode=1;
        let x=self.x.springback(x,min_x,max_x);let y=self.y.springback(y,min_y,max_y);x||y
    }
    /// Original bounded fling and flywheel. The axis error preserves the already-written prefix.
    #[allow(clippy::too_many_arguments)] // Original two-axis bounds and overscroll arguments.
    pub fn fling(&mut self,x:i32,y:i32,mut vx:i32,mut vy:i32,min_x:i32,max_x:i32,min_y:i32,max_y:i32,
        over_x:i32,over_y:i32)->Result<(),CallbackFailure> {
        if self.flywheel && !self.is_finished() &&
            java_signum(vx as f32)==java_signum(self.x.current_velocity) &&
            java_signum(vy as f32)==java_signum(self.y.current_velocity) {
            vx=(vx as f32+self.x.current_velocity) as i32;vy=(vy as f32+self.y.current_velocity) as i32;
        }
        self.mode=1;self.x.fling(x,vx,min_x,max_x,over_x)?;self.y.fling(y,vy,min_y,max_y,over_y)
    }
    /// Same SystemGestures consumer, now using the original common bounded implementation.
    pub fn fling_from_origin(&mut self,vx:i32,vy:i32)->Result<(),CallbackFailure> {
        self.fling(0,0,vx,vy,i32::MIN,i32::MAX,i32::MIN,i32::MAX,0,0)
    }
    /// Original scroll interpolation or spline/ballistic/cubic transition, on the same instance.
    pub fn compute_scroll_offset(&mut self) -> Result<bool, CallbackFailure> {
        match self.prepare_scroll_offset()? {
            ScrollStep::Finished => Ok(false), ScrollStep::Updated => Ok(true),
            ScrollStep::Interpolate(interpolator,input) => {
                let q=interpolator.get_interpolation(input)?;self.update_scroll(q);Ok(true)
            },
        }
    }
    // The SDK snapshots only Java's already-evaluated receiver/input locals.
    // It drops the state guard before the actual foreign Interpolator call,
    // then reads current axis fields at the original updateScroll point.
    pub(in crate::native_over_scroller) fn prepare_scroll_offset(&mut self)->Result<ScrollStep,CallbackFailure> {
        if self.is_finished() { return Ok(ScrollStep::Finished); }
        if self.mode == 0 {
            #[cfg(native_framework_libcore)]
            let now = crate::native_animation_utils::current_animation_time_millis();
            #[cfg(not(native_framework_libcore))]
            let now = crate::native_animation_utils::native_animation_utils_current_animation_time_millis();
            let elapsed = now.wrapping_sub(self.x.start_time);
            if elapsed < self.x.duration as i64 {
                let input = elapsed as f32 / self.x.duration as f32;
                let progress = match &self.interpolator {
                    Interpolator::Viscous(curve) => curve.interpolate(input),
                    Interpolator::Linear => input,
                    Interpolator::Supplied(curve) => {
                        return Ok(ScrollStep::Interpolate(curve.clone(), input));
                    }
                };
                self.update_scroll(progress);
            } else { self.x.finish(); self.y.finish(); }
            return Ok(ScrollStep::Updated);
        }
        if !self.x.finished && !self.x.update()? && !self.x.continue_when_finished()? { self.x.finish(); }
        if !self.y.finished && !self.y.update()? && !self.y.continue_when_finished()? { self.y.finish(); }
        Ok(ScrollStep::Updated)
    }
    pub(in crate::native_over_scroller) fn update_scroll(&mut self,q:f32) {
        self.x.current_position = self.x.start.wrapping_add(
            math::round_float(q * self.x.final_position.wrapping_sub(self.x.start) as f32));
        self.y.current_position = self.y.start.wrapping_add(
            math::round_float(q * self.y.final_position.wrapping_sub(self.y.start) as f32));
    }
}
