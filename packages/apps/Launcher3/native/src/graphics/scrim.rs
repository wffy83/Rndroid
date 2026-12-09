// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Scrim fields and draw/progress on its SAME enclosing View.
//! The root is inward; an outward caller/callback keeps that original View.
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewResult,ViewWeak};
use std::cell::Cell;

pub struct Scrim{root:ViewWeak,progress:Cell<f32>,color:Cell<u32>,alpha:Cell<i32>}
impl Scrim{
    pub fn new(view:&ViewResult)->Result<Self,CallbackFailure>{
        let root=view.weak_binding()?;
        // Context.getColor evaluates the SAME Context's getResources, then
        // getTheme, before invoking getColor on the original Resources result.
        let context=view.view().context()?;
        let resources=context.resources()?;let theme=context.theme()?;
        let color=resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .color_with_theme(crate::r::WALLPAPER_POPUP_SCRIM,theme.as_ref())
            .map_err(|error|error.into_callback_failure())?;
        Ok(Self{root,progress:Cell::new(0.0),color:Cell::new(color),alpha:Cell::new(0)})
    }
    pub fn progress(&self)->f32{self.progress.get()}
    /// Original caller keeps the same complete enclosing View/code.
    pub fn set_progress(&self,value:f32)->Result<(),CallbackFailure>{
        if self.progress.get()!=value{
            self.progress.set(value);
            self.alpha.set(native_java_math_sdk::round_float(255.0*self.progress.get()));
            self.root.rooted()?.view().invalidate()?;
        }Ok(())
    }
    /// # Safety
    /// Actual drawing owner and original Canvas/root alive through RETURN.
    pub unsafe fn draw(&self,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        let alpha=self.alpha.get().clamp(0,255)as u32;
        canvas.draw_color((self.color.get()&0x00ff_ffff)|(alpha<<24))
    }
}
