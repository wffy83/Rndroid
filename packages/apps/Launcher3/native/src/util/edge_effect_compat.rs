// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original EdgeEffectCompat API34 subclass. Its getDistance override delegates
//! to the same superclass object; API34 selects the original platform behavior.
use native_handler_runtime::CallbackFailure;
pub struct EdgeEffectCompat(native_edge_effect_client::EdgeEffect);
impl EdgeEffectCompat {
    pub fn new(context:&native_view_client::ConstructorContext)->Result<Self,CallbackFailure>{
        native_edge_effect_client::EdgeEffect::new(context).map(Self)
    }
    pub fn is_finished(&self)->Result<bool,CallbackFailure>{self.0.is_finished()}
    pub fn finish(&self)->Result<(),CallbackFailure>{self.0.finish()}
    pub fn distance(&self)->Result<f32,CallbackFailure>{self.0.distance()}
    pub fn set_size(&self,width:i32,height:i32)->Result<(),CallbackFailure>{self.0.set_size(width,height)}
}

impl EdgeEffectCompat{
    pub fn on_pull_distance(&self,delta:f32,displacement:f32)->Result<f32,CallbackFailure>{self.0.on_pull_distance(delta,displacement)}
    pub fn on_release(&self)->Result<(),CallbackFailure>{self.0.on_release()}
    pub fn on_absorb(&self,velocity:i32)->Result<(),CallbackFailure>{self.0.on_absorb(velocity)}
    pub unsafe fn draw(&self,canvas:&native_canvas_sdk::Canvas)->Result<bool,CallbackFailure>{unsafe { self.0.draw(Some(canvas)) }}
}
