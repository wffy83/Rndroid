// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TranslateEdgeEffect constructor. Its RenderNode is distinct from
//! either View's RenderNode and retains the same HWUI allocation until release.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
pub struct TranslateEdgeEffect {
    pub(super) edge: super::edge_effect_compat::EdgeEffectCompat,
    node: native_render_node_client::RenderNode,
}
impl TranslateEdgeEffect {
    pub fn new(context: &ConstructorContext) -> Result<Self, CallbackFailure> {
        let edge = super::edge_effect_compat::EdgeEffectCompat::new(context)?;
        let node = native_render_node_client::RenderNode::new(Some(
            &"TranslateEdgeEffect".to_utf16_vec(),
        ))?;
        Ok(Self { edge, node })
    }
    pub fn is_finished(&self) -> Result<bool, CallbackFailure> {
        self.edge.is_finished()
    }
    pub fn finish(&self) -> Result<(), CallbackFailure> {
        self.edge.finish()
    }
    pub fn distance(&self) -> Result<f32, CallbackFailure> {
        self.edge.distance()
    }
    pub fn set_size(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        self.edge.set_size(width, height)
    }
}

impl TranslateEdgeEffect{
    pub fn on_pull_distance(&self,delta:f32,displacement:f32)->Result<f32,CallbackFailure>{self.edge.on_pull_distance(delta,displacement)}
    pub fn on_release(&self)->Result<(),CallbackFailure>{self.edge.on_release()}
    pub fn on_absorb(&self,velocity:i32)->Result<(),CallbackFailure>{self.edge.on_absorb(velocity)}
    /// Original override intentionally draws nothing; getTranslationShift runs its superclass.
    pub fn draw(&self,_canvas:&native_canvas_sdk::Canvas)->Result<bool,CallbackFailure>{Ok(false)}
    /// Original 1x1 recording/draw/end/getDistance order; failure does not silently end recording.
    pub unsafe fn translation_shift(&self)->Result<(bool,f32),CallbackFailure>{
        let canvas=self.node.begin_recording(1,1)?;
        let active=unsafe { self.edge.draw(&canvas) }?;
        self.node.end_recording()?;
        Ok((active,self.distance()?))
    }
}
