// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/EdgeEffect.java
// Copyright (C) 2010 The Android Open Source Project

//! Original EdgeEffect state and rendering, sharing Canvas/Paint/RenderNode and animation owners.
#[cfg(native_framework_libcore)]
use crate::native_interpolator_owner;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_handler_runtime::CallbackFailure;
use crate::native_graphics_paint::{Paint,BlendMode};
use native_system_resources_client::Theme;
use std::sync::Mutex;
mod active;

struct Fields {
    state:i32,distance:f32,velocity:f32,
    glow_alpha:f32,glow_scale_y:f32,alpha_start:f32,alpha_finish:f32,scale_start:f32,scale_finish:f32,
    start_time:i64,duration:f32,pull_distance:f32,
    tmp_matrix:Option<crate::native_graphics_matrix_client::Matrix>,tmp_points:Option<Box<[[f32;2];6]>>,
    bounds:[i32;4],width:f32,height:f32,radius:f32,base_glow_scale:f32,
    displacement:f32,target_displacement:f32,edge_effect_type:i32,
    paint:Paint,
}
/// Same original mutable EdgeEffect allocation; it owns no View/Context root.
pub struct EdgeEffect {
    interpolator:native_interpolator_owner::SharedInterpolator,
    fields:Mutex<Fields>,
}
static TRIG:Mutex<Option<[f32;2]>>=Mutex::new(None);
fn trig()->[f32;2]{
    let mut values=TRIG.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    *values.get_or_insert_with(||{
        let angle=std::f64::consts::PI/6.0;
        [native_core_oj::native_java_math::native_java_math_sin(angle)as f32,
            native_core_oj::native_java_math::native_java_math_cos(angle)as f32]
    })
}
impl EdgeEffect {
    /// The real constructor order: static trigonometry, instance interpolator,
    /// Paint, obtainStyledAttributes, compatibility gate, recycle, Paint writes.
    /// The getter is this actual constructor Context's Theme virtual read.
    pub fn new(theme:&dyn Fn()->Result<Theme,CallbackFailure>)->Result<Self,CallbackFailure>{
        Self::new_with_styled_attributes(||theme()?.obtain_styled_attributes_null_classified(
            &native_system_resources_client::styleables::EDGEEFFECT,0,0))
    }
    /// Original nullable AttributeSet overload. The caller supplies the SAME
    /// Context/attributes obtain at its original point, after field initializers.
    pub fn new_with_styled_attributes(obtain:impl FnOnce()->Result<native_system_resources_client::ThemedTypedArray,CallbackFailure>)
        ->Result<Self,CallbackFailure>{
        let _=trig();
        let interpolator=crate::native_interpolator_owner::shared_decelerate(1.0);
        let mut paint=Paint::new(0)?;
        let mut attributes=obtain()?;
        let color=attributes.get_color(native_system_resources_client::styleables::EDGEEFFECT_COLOREDGEEFFECT,
            0xff666666u32 as i32)?;
        let kind=if native_compatibility_client::is_change_enabled(171228096){1}else{0};
        attributes.recycle_classified()?;
        unsafe {
            let handle = paint.as_native_handle();
            let flags = crate::native_graphics_paint::flags(handle);
            crate::native_graphics_paint::set_flags(handle, flags | 1);
        }
        paint.set_color((color as u32&0x00ff_ffff)|0x3300_0000);
        paint.set_style(0);paint.set_blend_mode(Some(BlendMode::SrcAtop));
        Ok(Self{interpolator,fields:Mutex::new(Fields{
            state:0,distance:0.,velocity:0.,glow_alpha:0.,glow_scale_y:0.,alpha_start:0.,alpha_finish:0.,
            scale_start:0.,scale_finish:0.,start_time:0,duration:0.,pull_distance:0.,tmp_matrix:None,tmp_points:None,bounds:[0;4],width:0.,height:0.,radius:0.,base_glow_scale:0.,
            displacement:0.5,target_displacement:0.5,edge_effect_type:kind,paint})})
    }
    /// Original state predicate; this does not consult animator enablement.
    pub fn is_finished(&self)->bool{self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state==0}
    /// Original finish writes only state, distance and velocity.
    pub fn finish(&self){let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.state=0;fields.distance=0.;fields.velocity=0.;}
    /// Same original getDistance field, including an unfinished zero-distance state.
    pub fn distance(&self)->f32{self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).distance}
    /// Original geometry calculation; no drawing, pull or animation is started.
    pub fn set_size(&self,width:i32,height:i32){
        let [sin,cos]=trig();let radius=width as f32*0.6/sin;
        let y=cos*radius;let h=radius-y;
        let other_radius=height as f32*0.6/sin;let other_y=cos*other_radius;let other_h=other_radius-other_y;
        let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.radius=radius;fields.base_glow_scale=if h>0.{native_core_oj::native_java_math::min_float(other_h/h,1.)}else{1.};
        fields.bounds[2]=width;fields.bounds[3]=native_core_oj::native_java_math::min_float(height as f32,h)as i32;
        fields.width=width as f32;fields.height=height as f32;
    }
}
