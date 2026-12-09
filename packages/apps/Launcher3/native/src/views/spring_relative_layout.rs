// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SpringRelativeLayout superclass fields, on the same RelativeLayout.
//! No extra View or effect owner lives in the APP.
use native_handler_runtime::CallbackFailure;
use native_edge_effect_client::EdgeEffect;
use native_view_client::{ConstructorContext, View, ViewWeak};
use native_system_resources_client::XmlParserSdkView;
use native_androidx_recyclerview::edge_effect_factory::EdgeEffectFactory;
use std::rc::Rc;
pub struct SpringRelativeLayout { top: EdgeEffect, bottom: EdgeEffect, view: ViewWeak }
impl SpringRelativeLayout {
    pub fn new(context: &ConstructorContext, attrs: Option<&XmlParserSdkView>, view: ViewWeak) -> Result<Self, CallbackFailure> {
        let top = if crate::utilities::Utilities::get()?.atleast_s { EdgeEffect::new_with_attributes(context, attrs)? } else { EdgeEffect::new(context)? };
        let bottom = if crate::utilities::Utilities::get()?.atleast_s { EdgeEffect::new_with_attributes(context, attrs)? } else { EdgeEffect::new(context)? };
        view.rooted()?.view().set_will_not_draw(false)?;
        Ok(Self { top, bottom, view })
    }
    pub fn create_edge_effect_factory(&self) -> Rc<dyn EdgeEffectFactory> {
        Rc::new(ProxyEdgeEffectFactory { view: self.view.clone(), top: self.top.clone() })
    }
    /// Called after the real superclass draw. Cold effects genuinely test their
    /// owner state; active effects are not silently suppressed.
    pub fn draw_edges(&self, _view: &View) -> Result<(), CallbackFailure> {
        if !self.top.is_finished()? { return Err(crate::boundary("active SpringRelativeLayout top edge draw is outside first cold layout")); }
        if !self.bottom.is_finished()? { return Err(crate::boundary("active SpringRelativeLayout bottom edge draw is outside first cold layout")); }
        Ok(())
    }
}
struct ProxyEdgeEffectFactory { view: ViewWeak, top: EdgeEffect }
impl EdgeEffectFactory for ProxyEdgeEffectFactory {
    fn create_edge_effect(&self, direction: i32) -> Result<EdgeEffect, CallbackFailure> {
        if direction == 1 { let _same_parent = &self.top;
            return Err(crate::boundary("positive SpringRelativeLayout EdgeEffectProxy constructor/override is outside cold layout")); }
        EdgeEffect::new(&self.view.rooted()?.view().context()?)
    }
}
