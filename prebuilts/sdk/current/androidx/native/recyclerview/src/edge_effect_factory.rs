// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecyclerView.EdgeEffectFactory field, including the actual APP
//! override object. Cold setup does not instantiate any of its edge effects.
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewWeak;
pub trait EdgeEffectFactory {
    /// This selected library does not run overscroll before the first layout.
    /// An actual request must go through its original effect constructor, never
    /// return an invented no-op edge.
    fn create_edge_effect(&self, direction: i32) -> Result<native_edge_effect_client::EdgeEffect, CallbackFailure>;
}
pub struct DefaultEdgeEffectFactory { view: ViewWeak }
impl DefaultEdgeEffectFactory { pub fn new(view: ViewWeak) -> Self { Self { view } } }
impl EdgeEffectFactory for DefaultEdgeEffectFactory {
    fn create_edge_effect(&self, _direction: i32) -> Result<native_edge_effect_client::EdgeEffect, CallbackFailure> {
        native_edge_effect_client::EdgeEffect::new(&self.view.rooted()?.view().context()?)
    }
}
