// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original optical layout insets on the actual already-constructed subclasses.
//! Bounds/padding and layout insets are not interchangeable.
use super::{DrawableBorrow, Instance, property_failure};
use super::super::{Insets, DrawableError};
use super::super::model::{DrawableKind, WrapperKind, container::ContainerChild};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

fn borrowed(child: &Arc<Instance>) -> DrawableBorrow<'_> {
    DrawableBorrow { handle: Arc::as_ptr(child), lease: std::marker::PhantomData }
}
impl DrawableBorrow<'_> {
    /// Actual getOpticalInsets dispatch, retaining a selected/old child outside
    /// every parent guard. Layer/Ripple inherit the base NONE, not child maxima.
    pub fn get_optical_insets(&self) -> Result<Insets, CallbackFailure> {
        let kind = self.instance().lock().unwrap().constant.kind.clone();
        match kind {
            #[cfg(native_framework_libcore)]
            DrawableKind::ActionBarBackground(_) => Ok(Insets::default()),
            DrawableKind::ScrollBar | DrawableKind::Color(_) | DrawableKind::ColorStateList(_)
                | DrawableKind::Layer(_) | DrawableKind::Ripple(_) => Ok(Insets::default()),
            DrawableKind::Gradient(state) => Ok(state.lock().unwrap().optical_insets),
            DrawableKind::NativeVector(_) => self.instance().lock().unwrap()
                .vector_optical_insets().map_err(property_failure),
            DrawableKind::NativeAnimatedVector(_) => {
                let child = self.instance().lock().unwrap().animated_vector_child()
                    .expect("original AVD constructor publishes its VectorDrawable");
                borrowed(&child).get_optical_insets()
            }
            DrawableKind::LiveContainer(state) => {
                let current = self.instance().lock().unwrap().selected;
                let child = current.map(|index| match &state.lock().unwrap().children[index] {
                    ContainerChild::Live(child) => Ok(child.clone()),
                    ContainerChild::Future(_) => Err(property_failure(DrawableError::Invalid(
                        "selected DrawableContainer child is not its constructed mCurrDrawable".to_owned()))),
                }).transpose()?;
                match child {
                    Some(child) => borrowed(&child).get_optical_insets(),
                    None => Ok(Insets::default()),
                }
            }
            DrawableKind::Wrapper { .. } => {
                let child = self.instance().lock().unwrap().wrapped.clone();
                let mut content = match child {
                    Some(child) => borrowed(&child).get_optical_insets()?,
                    None => Insets::default(),
                };
                // InsetDrawable reads current bounds/state AFTER the child's
                // original getter, not a pre-callback snapshot.
                let wrapper = self.instance().lock().unwrap().constant.wrapper_snapshot()
                    .expect("actual original wrapper class");
                if let WrapperKind::Inset(state) = wrapper.kind {
                    let bounds = self.instance().lock().unwrap().bounds;
                    let width = bounds.width();
                    let height = bounds.height();
                    content.left = content.left.wrapping_add(state.edges[0].dimension(width));
                    content.top = content.top.wrapping_add(state.edges[1].dimension(height));
                    content.right = content.right.wrapping_add(state.edges[2].dimension(width));
                    content.bottom = content.bottom.wrapping_add(state.edges[3].dimension(height));
                }
                Ok(content)
            }
            // These excluded offscreen image/vector snapshots have no live
            // owner constructor. They must not acquire a false base NONE.
            _ => Err(property_failure(DrawableError::Invalid(
                "this Drawable subclass getOpticalInsets receiver is not migrated".to_owned()))),
        }
    }
}
