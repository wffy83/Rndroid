// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Ordinary Rust dispatch for PagedView's actual virtual initEdgeEffect result.
//! Each variant holds its original APP superclass/subclass, not a second effect.
use crate::util::{
    edge_effect_compat::EdgeEffectCompat, translate_edge_effect::TranslateEdgeEffect,
};
use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
pub enum EdgeEffect {
    Compat(EdgeEffectCompat),
    Translate(TranslateEdgeEffect),
}
impl EdgeEffect {
    pub fn compat(context: &ConstructorContext) -> Result<Self, CallbackFailure> {
        EdgeEffectCompat::new(context).map(Self::Compat)
    }
    pub fn translate(context: &ConstructorContext) -> Result<Self, CallbackFailure> {
        TranslateEdgeEffect::new(context).map(Self::Translate)
    }
    pub fn is_finished(&self) -> Result<bool, CallbackFailure> {
        match self {
            Self::Compat(v) => v.is_finished(),
            Self::Translate(v) => v.is_finished(),
        }
    }
    pub fn finish(&self) -> Result<(), CallbackFailure> {
        match self {
            Self::Compat(v) => v.finish(),
            Self::Translate(v) => v.finish(),
        }
    }
    pub fn distance(&self) -> Result<f32, CallbackFailure> {
        match self {
            Self::Compat(v) => v.distance(),
            Self::Translate(v) => v.distance(),
        }
    }
    pub fn set_size(&self, w: i32, h: i32) -> Result<(), CallbackFailure> {
        match self {
            Self::Compat(v) => v.set_size(w, h),
            Self::Translate(v) => v.set_size(w, h),
        }
    }
}

impl EdgeEffect{
    pub fn on_pull_distance(&self,delta:f32,displacement:f32)->Result<f32,CallbackFailure>{match self{
        Self::Compat(v)=>v.on_pull_distance(delta,displacement),Self::Translate(v)=>v.on_pull_distance(delta,displacement)}}
    pub fn on_release(&self)->Result<(),CallbackFailure>{match self{Self::Compat(v)=>v.on_release(),Self::Translate(v)=>v.on_release()}}
    pub fn on_absorb(&self,velocity:i32)->Result<(),CallbackFailure>{match self{Self::Compat(v)=>v.on_absorb(velocity),Self::Translate(v)=>v.on_absorb(velocity)}}
    pub unsafe fn draw(&self,canvas:&native_canvas_sdk::Canvas)->Result<bool,CallbackFailure>{match self{
        Self::Compat(v)=>unsafe { v.draw(canvas) },Self::Translate(v)=>v.draw(canvas)}}
}
