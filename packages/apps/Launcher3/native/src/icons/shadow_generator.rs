// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original iconloader ShadowGenerator. Builder's hardware pill follows the
//! same Picture/BitmapRenderer path; Frame retains every actual graphics owner.
use native_bitmap_client::Bitmap;
use native_canvas_sdk::Canvas;
use native_graphics_paint_client::{Blur,BlurMaskFilter,Paint,PorterDuffMode,PorterDuffXfermode};
use native_graphics_path_sdk::Path;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use std::sync::Mutex;

pub const BLUR_FACTOR:f32=1.68/48.0;
pub const KEY_SHADOW_DISTANCE:f32=1.0/48.0;

struct Paints{blur:Paint,draw:Paint}
/// Original iconloader object. Its private paints and retained mask filter are
/// the real Frame objects; the APP does not copy pixels or run a blur engine.
pub struct ShadowGenerator{
    icon_size:i32,
    monitor:Monitor,
    paints:Mutex<Paints>,
    default_blur_mask_filter:BlurMaskFilter,
}
impl ShadowGenerator{
    pub fn new(icon_size:i32)->Result<Self,CallbackFailure>{
        // Preserve both Paint constructors before BlurMaskFilter construction.
        let blur=Paint::new(1|2)?;
        let draw=Paint::new(1|2)?;
        let default_blur_mask_filter=BlurMaskFilter::new(icon_size as f32*BLUR_FACTOR,
            Some(Blur::Normal))?;
        Ok(Self{icon_size,monitor:Monitor::new(),paints:Mutex::new(Paints{blur,draw}),
            default_blur_mask_filter})
    }
    /// Original synchronized drawShadow. The private Paint has no caller Shader
    /// or callback, and the selected Canvas is a resident graphics owner.
    pub unsafe fn draw_shadow(&self,icon:&Bitmap,out:&Canvas)->Result<(),CallbackFailure>{
        let _monitor=self.monitor.enter();
        let mut offsets=[0;2];
        let mut paints=self.paints.lock().unwrap_or_else(|error|error.into_inner());
        paints.blur.set_mask_filter(Some(self.default_blur_mask_filter.as_mask_filter()))?;
        let shadow = icon.extract_alpha(Some(&paints.blur), Some(&mut offsets))?;
        paints.draw.set_alpha(25)?;
        out.draw_bitmap(Some(&shadow),offsets[0] as f32,offsets[1] as f32,Some(&paints.draw))?;
        paints.draw.set_alpha(7)?;
        out.draw_bitmap(Some(&shadow),offsets[0] as f32,
            offsets[1] as f32+KEY_SHADOW_DISTANCE*self.icon_size as f32,Some(&paints.draw))?;
        Ok(())
    }
    /// Original package-private path overload. Native storage borrowing adds no
    /// finally: restore and clearing the mask filter remain normal-tail only.
    /// The caller preserves the original icon factory's graphics serialization.
    pub unsafe fn add_path_shadow(&self,path:&Path,out:&Canvas)->Result<(),CallbackFailure>{
        let mut paints=self.paints.lock().unwrap_or_else(|error|error.into_inner());
        paints.draw.set_mask_filter(Some(self.default_blur_mask_filter.as_mask_filter()))?;
        paints.draw.set_alpha(25)?;
        out.draw_path(Some(path),Some(&paints.draw))?;
        let save=out.save()?;
        paints.draw.set_alpha(7)?;
        out.translate(0.0,KEY_SHADOW_DISTANCE*self.icon_size as f32)?;
        out.draw_path(Some(path),Some(&paints.draw))?;
        out.restore_to_count(save)?;
        paints.draw.set_mask_filter(None)?;
        Ok(())
    }
    pub fn get_scale_for_bounds(bounds:[f32;4])->f32{get_scale_for_bounds(bounds)}
}

/// Original ShadowGenerator.Builder fields. The integer color and public
/// mutables remain this same APP object, not a Frame shadow/cache service.
pub struct Builder{
    pub bounds:[f32;4],
    pub color:u32,
    pub ambient_shadow_alpha:i32,
    pub shadow_blur:f32,
    pub key_shadow_distance:f32,
    pub key_shadow_alpha:i32,
    pub radius:f32,
}
impl Builder{
    pub fn new(color:u32)->Self{Self{bounds:[0.0;4],color,ambient_shadow_alpha:25,
        shadow_blur:0.0,key_shadow_distance:0.0,key_shadow_alpha:7,radius:0.0}}
    pub fn setup_blur_for_size(&mut self,height:i32)->&mut Self{
        self.shadow_blur=height as f32*1.0/24.0;
        self.key_shadow_distance=height as f32*1.0/16.0;
        self
    }
    /// Original radius assignment, rounded center/bounds, then hardware BitmapRenderer.
    pub unsafe fn create_pill(&mut self,width:i32,height:i32)->Result<Option<Bitmap>,CallbackFailure>{
        unsafe { self.create_pill_with_radius(width,height,height as f32/2.0) }
    }
    pub unsafe fn create_pill_with_radius(&mut self,width:i32,height:i32,radius:f32)
        ->Result<Option<Bitmap>,CallbackFailure>{
        self.radius=radius;
        let center_x=native_java_math_sdk::round_float(width as f32/2.0+self.shadow_blur);
        let center_y=native_java_math_sdk::round_float(radius+self.shadow_blur+self.key_shadow_distance);
        let center=center_x.max(center_y);
        let left=center as f32-width as f32/2.0;
        let top=center as f32-height as f32/2.0;
        self.bounds=[left,top,width as f32+left,height as f32+top];
        let size=center.wrapping_mul(2);
        super::bitmap_renderer::create_hardware_bitmap(size, size, |canvas| unsafe { self.draw_shadow(canvas) })
    }
    /// Original two shadows and transparent-fill CLEAR/SRC_OVER operations.
    /// There is no added finally endRecording/restoration on a thrown draw.
    pub unsafe fn draw_shadow(&self,canvas:&Canvas)->Result<(),CallbackFailure>{
        let mut paint=Paint::new(1|2)?;
        paint.set_color(self.color);
        paint.set_shadow_layer(self.shadow_blur,0.0,self.key_shadow_distance,
            set_color_alpha_bound(0xff00_0000,self.key_shadow_alpha))?;
        canvas.draw_round_rect(Some(self.bounds),self.radius,self.radius,Some(&paint))?;
        paint.set_shadow_layer(self.shadow_blur,0.0,0.0,
            set_color_alpha_bound(0xff00_0000,self.ambient_shadow_alpha))?;
        canvas.draw_round_rect(Some(self.bounds),self.radius,self.radius,Some(&paint))?;
        if self.color>>24<255{
            let mode=PorterDuffXfermode::new(Some(PorterDuffMode::Clear))?;
            paint.set_xfermode(Some(mode.as_xfermode()))?;
            paint.clear_shadow_layer()?;
            paint.set_color(0xff00_0000);
            canvas.draw_round_rect(Some(self.bounds),self.radius,self.radius,Some(&paint))?;
            paint.set_xfermode(None)?;
            paint.set_color(self.color);
            canvas.draw_round_rect(Some(self.bounds),self.radius,self.radius,Some(&paint))?;
        }
        Ok(())
    }
}
pub fn set_color_alpha_bound(color:u32,alpha:i32)->u32{
    color&0x00ff_ffff|((alpha.clamp(0,255) as u32)<<24)
}
/// Original geometric shadow fit; both minima use Android Math's NaN/zero semantics.
pub fn get_scale_for_bounds(bounds:[f32;4])->f32{
    let [left,top,right,bottom]=bounds;
    let mut scale=1.0;
    let min=native_java_math_sdk::min_float(native_java_math_sdk::min_float(left,right),top);
    if min<BLUR_FACTOR{scale=(0.5-BLUR_FACTOR)/(0.5-min);}
    let bottom_space=BLUR_FACTOR+KEY_SHADOW_DISTANCE;
    if bottom<bottom_space{
        scale=native_java_math_sdk::min_float(scale,(0.5-bottom_space)/(0.5-bottom));
    }
    scale
}
