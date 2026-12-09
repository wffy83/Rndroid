// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original live Drawable outline overrides and their actual inheritance.
//! No Drawable callback is entered while its instance/state guard is held.
use super::{DrawableBorrow, Instance, property_failure};
use super::super::model::DrawableKind;
use crate::native_graphics_outline::Outline;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

fn borrowed(child: &Arc<Instance>) -> DrawableBorrow<'_> {
    DrawableBorrow { handle: Arc::as_ptr(child), lease: std::marker::PhantomData }
}
fn child_outline(child: Arc<Instance>, outline: &Arc<Outline>) -> Result<(), CallbackFailure> {
    // A callback may replace the parent's field. Keep the SAME captured old
    // child through its call and any original failure's final retirement.
    borrowed(&child).get_outline(outline)
}
fn layer_outline(state: Arc<std::sync::Mutex<super::super::model::layer::LayerState>>,
    outline: &Arc<Outline>, ripple: bool) -> Result<(), CallbackFailure> {
    let count = state.lock().unwrap().children.len();
    for index in 0..count {
        let (id, child) = {
            let state = state.lock().unwrap();
            let child = &state.children[index];
            (child.id, child.drawable.clone())
        };
        if ripple && id == 0x0102002e /* android.R.id.mask */ { continue; }
        if let Some(child) = child {
            child_outline(child, outline)?;
            if !outline.is_empty() { return Ok(()); }
        } else if ripple {
            // Ripple's override dereferences every non-mask drawable; unlike
            // LayerDrawable it has no nullable-child skip.
            return Err(native_throwable_sdk::null_pointer_failure());
        }
    }
    Ok(())
}
impl DrawableBorrow<'_> {
    /// Original Drawable.isVisible is a nonvirtual read of this instance field.
    pub fn is_visible(&self) -> bool { self.instance().lock().unwrap().visible }

    /// Original getOutline dispatch on the same background allocation.
    /// Stateful/composite overrides capture their SAME child before dispatch;
    /// only classes that really inherit Drawable use its transparent rectangle.
    #[allow(clippy::result_large_err)]
    pub fn get_outline(&self, outline: &Arc<Outline>) -> Result<(), CallbackFailure> {
        if let Some(class)=self.application_class(){
            if let Some(result)=class.outline(self.handle.cast(),outline){return result;}
        }
        let kind = self.instance().lock().unwrap().constant.kind.clone();
        match kind {
            #[cfg(native_framework_libcore)]
            DrawableKind::ActionBarBackground(owner) => owner.upgrade()
                .map_or(Ok(()), |owner| owner.background_outline(outline)),
            DrawableKind::NativeImage(state) => {
                let (bounds,rtl,width,height,insets,radius,alpha)={
                    let instance=self.instance().lock().unwrap();
                    let local=instance.image_local.as_ref().unwrap();
                    (instance.bounds,instance.layout_rtl,local.width,local.height,
                        local.outline,local.outline_radius,local.alpha())
                };
                let state=state.lock().unwrap().clone();
                if state.is_patch {
                    if bounds.left>=bounds.right||bounds.top>=bounds.bottom { return Ok(()); }
                    if let Some(insets)=insets {
                        if let Some(bitmap_insets)=state.bitmap.as_ref().and_then(|bitmap|bitmap.nine_patch_insets()) {
                            outline.set_round_rect(crate::native_rect::Rect {
                                left:bounds.left.wrapping_add(insets.left),
                                top:bounds.top.wrapping_add(insets.top),
                                right:bounds.right.wrapping_sub(insets.right),
                                bottom:bounds.bottom.wrapping_sub(insets.bottom)},radius);
                            outline.set_alpha(bitmap_insets.alpha*(f32::from(alpha)/255.));
                            return Ok(());
                        }
                    }
                    outline.set_rect(crate::native_rect::Rect {left:bounds.left,top:bounds.top,
                        right:bounds.right,bottom:bounds.bottom});
                    outline.set_alpha(0.);
                } else {
                    let [left,top,right,bottom]=crate::native_view_gravity::apply(state.gravity,
                        width,height,[bounds.left,bounds.top,bounds.right,bounds.bottom],rtl);
                    outline.set_rect(crate::native_rect::Rect {left,top,right,bottom});
                    outline.set_alpha(if match state.bitmap.as_ref(){None=>true,Some(bitmap)=>bitmap.has_alpha()?}
                        {0.}else{f32::from(alpha)/255.});
                }
                Ok(())
            }
            DrawableKind::Color(state) => {
                let bounds = self.instance().lock().unwrap().bounds;
                outline.set_rect(crate::native_rect::Rect { left: bounds.left, top: bounds.top,
                    right: bounds.right, bottom: bounds.bottom });
                // ColorDrawable.getAlpha rereads this same state after setRect.
                outline.set_alpha((state.lock().unwrap().use_color >> 24) as f32 / 255.0);
                Ok(())
            }
            DrawableKind::Layer(state) => layer_outline(state, outline, false),
            DrawableKind::Ripple(state) => layer_outline(state, outline, true),
            DrawableKind::LiveContainer(_) => match self.container_current()? {
                Some(child) => child_outline(child, outline),
                None => Ok(()), // original null mCurrDrawable leaves Outline alone
            },
            DrawableKind::NativeAnimatedVector(_) => {
                let child = self.instance().lock().unwrap().animated_vector_child()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                child_outline(child, outline)
            }
            DrawableKind::LiveAdaptive(_) => {
                let path = self.adaptive_mask();
                let result = outline.set_path(&path.lock().unwrap())
                    .map_err(|error| property_failure(super::super::DrawableError::Invalid(error)));
                result
            }
            DrawableKind::Gradient(_) => self.instance().lock().unwrap()
                .gradient_outline(outline).map_err(property_failure),
            DrawableKind::NativeShape(state) => {
                let shape = state.lock().unwrap().shape.clone();
                if let Some(shape) = shape {
                    shape.lock().unwrap().get_outline(outline).map_err(property_failure)?;
                    outline.set_alpha(state.lock().unwrap().alpha as f32 / 255.0);
                }
                Ok(())
            }
            DrawableKind::Wrapper { .. } | DrawableKind::PlainWrapper => {
                let child = self.instance().lock().unwrap().wrapped.clone();
                if let Some(child) = child { return child_outline(child, outline); }
                if self.wrapper_state().map_or(false,|state|matches!(state.lock().unwrap().kind,super::super::model::WrapperKind::Inset(_))){
                    // Inset overrides the nullable superclass and dereferences getDrawable.
                    return Err(native_throwable_sdk::null_pointer_failure());
                }
                // DrawableWrapper's actual null child delegates to Drawable.
                let bounds = self.instance().lock().unwrap().bounds;
                outline.set_rect(crate::native_rect::Rect { left: bounds.left, top: bounds.top,
                    right: bounds.right, bottom: bounds.bottom });
                outline.set_alpha(0.0);
                Ok(())
            }
            // Neither VectorDrawable nor ColorStateListDrawable overrides
            // Drawable.getOutline; the latter must not delegate to its color.
            DrawableKind::DeclaredBase | DrawableKind::ScrollBar | DrawableKind::NativeVector(_)
                | DrawableKind::ColorStateList(_) => {
                let bounds=self.bounds()?;
                outline.set_rect(crate::native_rect::Rect{left:bounds.left,top:bounds.top,right:bounds.right,bottom:bounds.bottom});
                outline.set_alpha(0.0);Ok(())
            }
            _ => Err(property_failure(super::super::DrawableError::Invalid(
                "this Drawable subclass getOutline receiver is not migrated".to_owned()))),
        }
    }
}
