// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! A Quickstep swipe region and its coordinate space at the start of a gesture.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use std::{ffi::c_void,sync::Arc};
#[repr(C)]
pub struct OrientationRectF {
    declaring_class:&'static str,
    pub rect:native_geometry_client::RectF,
    rotation:i32,
    height:f32,
    width:f32,
}
impl OrientationRectF {
    pub fn new(left:f32,top:f32,right:f32,bottom:f32,rotation:i32)->Result<Arc<Self>,CallbackFailure>{
        let rect=native_geometry_client::RectF::from_bounds(left,top,right,bottom)?;
        Ok(Arc::new(Self{declaring_class:CLASS,rect,rotation,height:bottom,width:right}))
    }
    pub fn rotation(&self)->i32{self.rotation}

    pub(super) fn contains(&self, x: f32, y: f32) -> Result<bool, CallbackFailure> {
        let [left, top, right, bottom] = self.rect.fields()?;
        // OrientationRectF includes its bottom and right edges.
        Ok(left < right && top < bottom && x >= left && x <= right && y >= top && y <= bottom)
    }

    pub(super) fn apply_from_rotation(&self, event: BorrowedMotionEvent<'_>,
        from: i32, force: bool) -> Result<bool, CallbackFailure> {
        let delta = self.rotation - from;
        let delta = if delta < 0 { delta + 4 } else { delta };
        // RecentsOrientedState.postDisplayRotation receives the region's original
        // height as screenWidth and width as screenHeight.
        let matrix = match delta {
            1 => Some([0.0, 1.0, 0.0, -1.0, 0.0, self.height, 0.0, 0.0, 1.0]),
            2 => Some([-1.0, 0.0, self.width, 0.0, -1.0, self.height, 0.0, 0.0, 1.0]),
            3 => Some([0.0, -1.0, self.width, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]),
            _ => None,
        };
        if !force {
            let x = event.x(0)?;
            let y = event.y(0)?;
            let [x, y] = matrix.map_or([x, y], |m| [
                m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5],
            ]);
            if !self.contains(x, y)? { return Ok(false); }
        }
        if let Some(matrix) = matrix { event.apply_transform(&matrix)?; }
        Ok(true)
    }

    pub fn reference(self:&Arc<Self>)->Reference{unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(),retain,release, REFERENCE_CLASS.identity()) }}
    /// Private Core map accepts only this constructor-issued concrete family.
    pub unsafe fn from_reference(value:&Reference)->Result<Arc<Self>,CallbackFailure>{
        if !value.has_class(REFERENCE_CLASS.identity()){
            return Err(crate::boundary("same OrientationRectF map value required"));}
        if unsafe { *value.as_ptr().cast::<&'static str>() }!=CLASS{return Err(crate::boundary("OrientationRectF declaring class differs"));}
        unsafe { Arc::increment_strong_count(value.as_ptr().cast::<Self>()) };Ok(unsafe { Arc::from_raw(value.as_ptr().cast::<Self>()) })
    }
}
const CLASS:&str="com.android.quickstep.OrientationRectF";
// API: M:java.util.Map#put(K,V)
unsafe extern "C" fn retain(data:*const c_void){unsafe { Arc::increment_strong_count(data.cast::<OrientationRectF>()) };}
// API: M:java.util.Map#put(K,V)
unsafe extern "C" fn release(data:*const c_void){drop(unsafe { Arc::from_raw(data.cast::<OrientationRectF>()) });}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
