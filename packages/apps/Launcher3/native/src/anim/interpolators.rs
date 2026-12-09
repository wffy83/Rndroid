// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Interpolators class's selected shared DEACCEL_2_5 field.
//! Other curves and their consumers are not made startup prerequisites here.
use native_interpolator_client::Interpolator;
use std::sync::{Arc, Mutex};
pub struct InterpolatorsClassFields{linear:Mutex<Option<Interpolator>>,accel:Mutex<Option<Interpolator>>,deaccel_2_5:Mutex<Option<Interpolator>>,deaccel_1_5:Mutex<Option<Interpolator>>,deaccel_3:Mutex<Option<Interpolator>>,emphasized_decelerate:Mutex<Option<Interpolator>>,accel_0_75:Mutex<Option<Interpolator>>,accel_deaccel:Mutex<Option<Interpolator>>,fast_out_slow_in:Mutex<Option<Interpolator>>,scroll:Mutex<Option<Arc<Scroll>>>}
impl InterpolatorsClassFields{
    pub fn linear(&self)->Interpolator{self.linear.lock().unwrap().get_or_insert_with(Interpolator::linear).clone()}
    pub fn accel(&self)->Interpolator{
        self.accel.lock().unwrap().get_or_insert_with(||Interpolator::accelerate(1.0)).clone()
    }
    pub fn new()->Self{Self{linear:Mutex::new(None),accel:Mutex::new(None),deaccel_2_5:Mutex::new(None),deaccel_1_5:Mutex::new(None),deaccel_3:Mutex::new(None),emphasized_decelerate:Mutex::new(None),accel_0_75:Mutex::new(None),accel_deaccel:Mutex::new(None),fast_out_slow_in:Mutex::new(None),scroll:Mutex::new(None)}}
    pub fn accelerate_decelerate(&self) -> Interpolator {
        self.accel_deaccel.lock().unwrap().get_or_insert_with(Interpolator::accelerate_decelerate).clone()
    }
    pub fn fast_out_slow_in(&self) -> Result<Interpolator, native_handler_runtime::CallbackFailure> {
        let mut field = self.fast_out_slow_in.lock().unwrap();
        if let Some(value) = field.as_ref() {
            return Ok(value.clone());
        }
        let curve = Interpolator::cubic(0.4, 0.0, 0.2, 1.0)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        *field = Some(curve.clone());
        Ok(curve)
    }
    pub fn accel_0_75(&self)->Interpolator{
        self.accel_0_75.lock().unwrap().get_or_insert_with(||Interpolator::accelerate(0.75)).clone()
    }
    /// Original shared EMPHASIZED_DECELERATE, not a per-BorderAnimator curve.
    pub fn emphasized_decelerate(&self)->Result<Interpolator,native_handler_runtime::CallbackFailure>{
        let mut field=self.emphasized_decelerate.lock().unwrap();
        if let Some(value)=field.as_ref(){return Ok(value.clone());}
        // These original fixed control points satisfy PathInterpolator's
        // validation; its remaining construction failure is allocation.
        let value=Interpolator::cubic(0.05,0.7,0.1,1.0)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        *field=Some(value.clone());Ok(value)
    }
    pub fn deaccel_3(&self)->Interpolator{
        self.deaccel_3.lock().unwrap().get_or_insert_with(||Interpolator::decelerate(3.0)).clone()
    }
    /// Original two valid clampToProgress calls in Workspace's constructor.
    /// This does not offer an invalid-bound String.format replacement.
    pub fn workspace_clamp(&self, fade: bool) -> Interpolator {
        let curve = self.accelerate_decelerate();
        let (lower, upper) = if fade { (0.0, 0.5) } else { (0.5, 1.0) };
        Interpolator::functional(move |progress| {
            if progress < lower { return 0.0; }
            if progress > upper { return 1.0; }
            curve.get_interpolation((progress - lower) / (upper - lower))
        })
    }
    pub fn deaccel_1_5(&self)->Interpolator{
        let mut field=self.deaccel_1_5.lock().unwrap();
        field.get_or_insert_with(||Interpolator::decelerate(1.5)).clone()
    }
    pub fn deaccel_2_5(&self)->Interpolator{
        let mut field=self.deaccel_2_5.lock().unwrap();
        field.get_or_insert_with(||Interpolator::decelerate(2.5)).clone()
    }
    pub fn scroll(&self)->native_over_scroller_client::Interpolator{
        let mut field=self.scroll.lock().unwrap();
        let curve=field.get_or_insert_with(||Arc::new(Scroll)).clone();
        native_over_scroller_client::Interpolator::new(curve)
    }
}
struct Scroll;
impl native_over_scroller_client::Interpolation for Scroll {
    fn interpolate(&self, input: f32) -> Result<f32, native_handler_runtime::CallbackFailure> {
        let input = input - 1.0;
        Ok(input * input * input * input * input + 1.0)
    }
}
