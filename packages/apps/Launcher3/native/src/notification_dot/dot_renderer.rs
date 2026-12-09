// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original iconloader DotRenderer. Shared graphics APIs own the bitmap,
//! Picture, paths, measure and Paint; no pixels or renderer are copied into APP.
use native_bitmap_client::Bitmap;
use native_canvas_sdk::Canvas;
use native_graphics_paint_client::Paint;
use native_graphics_path_sdk::{Path,Op};
use native_graphics_path_measure_sdk::PathMeasure;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::sync::Mutex;

pub struct DotRenderer{
    dot_size:i32,
    circle_paint:Mutex<Paint>,
    shadow:OnceCell<DotShadow>,
    right_dot_position:[f32;2],
    left_dot_position:[f32;2],
}
struct DotShadow {
    bitmap: Bitmap,
    offset: f32,
    radius: f32,
}
impl DotShadow {
    fn new(size: i32) -> Result<Self, CallbackFailure> {
        let mut builder = crate::icons::shadow_generator::Builder::new(0);
        builder.ambient_shadow_alpha = 88;
        builder.setup_blur_for_size(size);
        let bitmap = unsafe { builder.create_pill(size, size) }?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let offset = -(bitmap.height()? as f32) * 0.5;
        Ok(Self { bitmap, offset, radius: builder.radius })
    }
}
pub struct DrawParams{
    pub dot_color:u32,
    pub app_color:u32,
    pub icon_bounds:[i32;4],
    pub scale:f32,
    pub left_align:bool,
}
impl Default for DrawParams{
    fn default()->Self{Self{dot_color:0,app_color:0,icon_bounds:[0;4],scale:0.0,left_align:false}}
}
impl DotRenderer{
    pub unsafe fn new(icon_size_px:i32,icon_shape_path:&Path,path_size:i32)->Result<Self,CallbackFailure>{
        let circle_paint=Paint::new(1|2)?;
        let dot_size=native_java_math_sdk::round_float(0.228*icon_size_px as f32).max(1);
        let left_dot_position=unsafe { path_point(icon_shape_path,path_size as f32,-1.0) }?;
        let right_dot_position=unsafe { path_point(icon_shape_path,path_size as f32,1.0) }?;
        Ok(Self{dot_size,circle_paint:Mutex::new(circle_paint),shadow:OnceCell::new(),
            right_dot_position,left_dot_position})
    }
    pub fn left_dot_position(&self)->[f32;2]{self.left_dot_position}
    pub fn right_dot_position(&self)->[f32;2]{self.right_dot_position}
    pub unsafe fn draw(&self,canvas:&Canvas,params:Option<&DrawParams>)->Result<(),CallbackFailure>{
        let Some(params)=params else{
            native_log_output::error(native_log_output::MAIN,"DotRenderer",
                "Invalid null argument(s) passed in call to draw.");return Ok(());
        };
        // A profile may never draw a dot. Keep its GPU bitmap on the shared renderer
        // once a view actually needs it, and retry initialization after a failure.
        let shadow = self.shadow.get_or_try_init(|| DotShadow::new(self.dot_size))?;
        canvas.save()?;
        let b=params.icon_bounds;
        let position=if params.left_align{self.left_dot_position}else{self.right_dot_position};
        let center_x=b[0] as f32+b[2].wrapping_sub(b[0]) as f32*position[0];
        let center_y=b[1] as f32+b[3].wrapping_sub(b[1]) as f32*position[1];
        let bounds=canvas.clip_bounds()?;
        let offset_x=if params.left_align{
            native_java_math_sdk::max_float(0.0,bounds[0] as f32-(center_x+shadow.offset))
        }else{native_java_math_sdk::min_float(0.0,bounds[2] as f32-(center_x-shadow.offset))};
        let offset_y=native_java_math_sdk::max_float(0.0,bounds[1] as f32-(center_y+shadow.offset));
        canvas.translate(center_x+offset_x,center_y+offset_y)?;
        canvas.scale(params.scale,params.scale)?;
        // This private Paint never holds Shader/callbacks. The selected SDK
        // Canvas kinds are resident raster/Picture/Recording, not APP overrides.
        let mut paint=self.circle_paint.lock().unwrap();
        paint.set_color(0xff00_0000);
        canvas.draw_bitmap(Some(&shadow.bitmap),shadow.offset,shadow.offset,Some(&paint))?;
        paint.set_color(params.dot_color);
        canvas.draw_circle(0.0,0.0,shadow.radius,Some(&paint))?;
        drop(paint);
        canvas.restore()
    }
}
unsafe fn path_point(path:&Path,size:f32,direction:f32)->Result<[f32;2],CallbackFailure>{
    let half=size/2.0;let delta=1.0;let x=half+direction*half;
    let triangle=Path::new()?;
    triangle.move_to(half,half)?;
    triangle.line_to(x+delta*direction,0.0)?;
    triangle.line_to(x,-delta)?;
    triangle.close()?;
    triangle.op(Some(path),Some(Op::Intersect))?;
    let mut position=[0.0;2];
    unsafe { PathMeasure::new(Some(&triangle),false)?.position_tangent(0.0,Some(&mut position),None) }?;
    position[0]/=size;position[1]/=size;
    Ok(position)
}
