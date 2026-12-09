// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Actual Drawable.draw into the original active RecordingCanvas.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use super::super::model::{DrawableInstance, DrawableKind, GradientRecording, WrapperKind};
use native_handler_runtime::CallbackFailure;
use crate::native_render_node::canvas::DrawingCanvas;

fn unpaired(operation: &str) -> CallbackFailure {
    property_failure(super::super::DrawableError::Invalid(format!("original Drawable {operation} is not paired")))
}
fn borrowed(child: &Arc<Instance>) -> DrawableBorrow<'_> {
    DrawableBorrow { handle: Arc::as_ptr(child), lease: std::marker::PhantomData,
    }
}

impl GradientRecording {
    unsafe fn draw(mut self, canvas: &DrawingCanvas<'_>,
        corner_owner: Option<&mut DrawableInstance>) -> Result<(), CallbackFailure> {
        let [left, top, right, bottom] = self.bounds;

        if let Some(layer) = self.layer.as_mut() {
            set_gradient_paint(layer, self.alpha, self.dither, self.filter.clone())?;
            let stroke = self.stroke.as_mut().expect("GradientDrawable selects a layer only with a stroke");
            let outset = stroke.width;
            canvas.save_layer_with_owner_paint(
                [left - outset, top - outset, right + outset, bottom + outset],
                layer.as_borrowed_native_handle())?;
            self.paint.set_color_filter(None);
            stroke.paint.set_color_filter(None);
        } else {
            set_gradient_paint(&mut self.paint, self.fill_alpha, self.dither, self.filter.clone())?;
            if self.filter.is_some() && !self.solid {
                self.paint.set_color((self.alpha as u32) << 24);
            }
            if let Some(stroke) = self.stroke.as_mut() {
                set_gradient_paint(&mut stroke.paint, stroke.alpha, self.dither, self.filter.clone())?;
            }
        }

        let paint = self.paint.as_borrowed_native_handle();
        let stroke = self.stroke.as_ref().map(|stroke| stroke.paint.as_borrowed_native_handle());
        match self.shape {
            super::super::model::ShapeType::Rectangle => {
                if let Some(radii) = self.corner_radii {
                    let path = corner_owner.expect("per-corner recording retains its Drawable owner")
                        .gradient_corner_path(&radii);
                    canvas.draw_path_with_owner_paint(Some(&mut *path), paint)?;
                    if let Some(stroke) = stroke {
                        canvas.draw_path_with_owner_paint(Some(path), stroke)?;
                    }
                } else if self.radius > 0.0 {
                    let radius = self.radius.min((right - left).min(bottom - top) * 0.5);
                    canvas.draw_round_rect_with_owner_paint(Some(self.bounds), radius, radius, paint)?;
                    if let Some(stroke) = stroke {
                        canvas.draw_round_rect_with_owner_paint(Some(self.bounds), radius, radius, stroke)?;
                    }
                } else {
                    if self.paint.color() != 0 || self.filter.is_some() || self.paint.shader().is_some() {
                        canvas.draw_rect_with_owner_paint(left, top, right, bottom, paint)?;
                    }
                    if let Some(stroke) = stroke {
                        canvas.draw_rect_with_owner_paint(left, top, right, bottom, stroke)?;
                    }
                }
            }
            super::super::model::ShapeType::Oval => {
                canvas.draw_oval_with_owner_paint(self.bounds, paint)?;
                if let Some(stroke) = stroke {
                    canvas.draw_oval_with_owner_paint(self.bounds, stroke)?;
                }
            }
            super::super::model::ShapeType::Line => {
                let y = (top + bottom) * 0.5;
                if let Some(stroke) = stroke {
                    canvas.draw_line_with_owner_paint([left, y, right, y], stroke)?;
                }
            }
            super::super::model::ShapeType::Ring => {
                unreachable!("Ring recording rejected in gradient_recording")
            }
            super::super::model::ShapeType::Unknown(_) => {}
        }

        if self.layer.is_some() {
            canvas.restore()?;
        } else {
            self.paint.set_alpha(self.previous_fill_alpha)?;
            if let Some(stroke) = self.stroke.as_mut() { stroke.paint.set_alpha(stroke.previous_alpha)?; }
        }
        Ok(())
    }
}

fn set_gradient_paint(paint: &mut crate::native_graphics_paint::Paint, alpha: i32, dither: bool,
    filter: Option<crate::native_graphics_color_filter::ColorFilter>) -> Result<(), CallbackFailure> {
    paint.set_alpha(alpha)?;
    paint.set_dither(dither);
    paint.set_color_filter(filter);
    Ok(())
}

#[allow(clippy::result_large_err)]
impl DrawableBorrow<'_> {
    pub(crate) fn builtin_class_name(&self)->Option<&'static str>{
        match &self.instance().lock().unwrap().constant.kind{
            DrawableKind::ScrollBar=>Some("android.widget.ScrollBarDrawable"),
            DrawableKind::PlainWrapper=>Some("android.graphics.drawable.DrawableWrapper"),
            DrawableKind::LiveAdaptive(_)=>Some("android.graphics.drawable.AdaptiveIconDrawable"),
            DrawableKind::NativeImage(state)=>Some(if state.lock().unwrap().is_patch{
                "android.graphics.drawable.NinePatchDrawable"}else{"android.graphics.drawable.BitmapDrawable"}),
            DrawableKind::Color(_)=>Some("android.graphics.drawable.ColorDrawable"),
            DrawableKind::NativeShape(_)=>Some("android.graphics.drawable.ShapeDrawable"),
            DrawableKind::ColorStateList(_) => {
                Some("android.graphics.drawable.ColorStateListDrawable")
            }
            DrawableKind::Gradient(_)=>Some("android.graphics.drawable.GradientDrawable"),
            DrawableKind::NativeVector(_)=>Some("android.graphics.drawable.VectorDrawable"),
            DrawableKind::NativeAnimatedVector(_)=> {
                Some("android.graphics.drawable.AnimatedVectorDrawable")
            }
            DrawableKind::Layer(state)=>Some(if state.lock().unwrap().transition {
                "android.graphics.drawable.TransitionDrawable"
            } else { "android.graphics.drawable.LayerDrawable" }),
            DrawableKind::Ripple(_)=>Some("android.graphics.drawable.RippleDrawable"),
            DrawableKind::Wrapper{state}=>match state.lock().unwrap().kind{
                WrapperKind::Inset(_)=>Some("android.graphics.drawable.InsetDrawable"),
                WrapperKind::Scale(_)=>Some("android.graphics.drawable.ScaleDrawable"),_=>None,
            },
            DrawableKind::LiveContainer(state)=>match &state.lock().unwrap().selection{
                super::super::model::container::ContainerSelection::StateList(row)=> {
                    Some(if row.animated.is_some(){
                    "android.graphics.drawable.AnimatedStateListDrawable"}else{"android.graphics.drawable.StateListDrawable"})
                }
                super::super::model::container::ContainerSelection::AnimationScaleList(_)=> {
                    Some("android.graphics.drawable.AnimationScaleListDrawable")
                }
            },_=>None,
        }
    }
    /// Original Animatable.start dispatch; initialized execution is paired separately.
    pub fn animatable_start(&self) -> Result<(), CallbackFailure> {
        let kind = self.instance().lock().unwrap().constant.kind.clone();
        let shared = match kind {
            DrawableKind::NativeAnimatedVector(shared) => shared,
            DrawableKind::LiveContainer(_) => {
                let child=self.container_current()?;
                if let Some(child) = child {
                    if borrowed(&child).is_animatable()? { borrowed(&child).animatable_start()?; }
                }
                return Ok(());
            }
            _ => return Err(unpaired("reached Animatable.start subclass")),
        };
        if self.instance().lock().unwrap().animated_vector_xml_set.is_none() {
            let set = crate::native_value_animator::animator_inflater::Animator::new_set()?;
            self.instance().lock().unwrap().animated_vector_xml_set = Some(set.clone());
            let pending = shared.lock().unwrap().as_ref().unwrap().pending.is_some();
            if pending {
                if self.instance().lock().unwrap().animated_vector_resources.is_some() {
                    shared.lock().unwrap().as_mut().unwrap().pending.take();
                    return Err(unpaired("AVD prepareLocalAnimators original unthemed pending Resources inflation",
                    ));
                }
                crate::native_log_output::error(0, "AnimatedVectorDrawable", "Failed to load animators. Either the AnimatedVectorDrawable must be created using a Resources object or applyTheme() must be called with a non-null Theme object.");
                shared.lock().unwrap().as_mut().unwrap().pending.take();
            }
            let count = shared.lock().unwrap().as_ref().unwrap().animators.as_ref().map_or(0, Vec::len);
            let prepare = |index: usize| -> Result<_, CallbackFailure> {
                let original = shared.lock().unwrap().as_ref().unwrap().animators.as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?[index].clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let local = original.clone_unstarted();
                let name = shared.lock().unwrap().as_ref().unwrap().target_names.as_ref()
                    .and_then(|names| {
                        names.iter().find(|(key, _)| {
                            key.as_ref()
                        .map_or(false, |key| key.same_object(&original))
                        })
                    })
                    .and_then(|(_, name)| name.clone());
                let vector = shared.lock().unwrap().as_ref().unwrap().vector.clone();
                let tree = match vector.lock().unwrap().constant.kind.clone() {
                    DrawableKind::NativeVector(tree) => tree, _ => unreachable!("original AVD Vector target"),
                };
                let target = super::super::model::vector::VectorTree::target_allocation(&tree, name.as_deref());
                let ignore = shared.lock().unwrap().as_ref().unwrap().should_ignore_invalid_anim;
                if !ignore && target.is_none() {
                    return Err(native_throwable_sdk::illegal_state_message(Some(&format!(
                        "Target with the name \"{}\" cannot be found in the VectorDrawable to be animated.",
                        name.as_deref().unwrap_or("null")).to_utf16_vec())));
                }
                local.set_target(target)?;
                Ok(local)
            };
            if count > 0 {
                let first = prepare(0)?;
                set.play_together(std::slice::from_ref(&first));
                for index in 1..count { set.play_with(&first, &prepare(index)?); }
            }
            self.vector_init(&set)?;
            self.instance().lock().unwrap().animated_vector_resources = None;
        }
        self.vector_request(1)
    }
    /// Original concrete Drawable class name used by its background RenderNode.
    pub fn class_name_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        if let Some(class) = self.application_class() {
            return Ok(class.declaring_name().as_ref().to_vec());
        }
        let kind = self.instance().lock().unwrap().constant.kind.clone();
        let name = match kind {
            #[cfg(native_framework_libcore)]
            DrawableKind::ActionBarBackground(_) => return Ok("com.android.internal.widget.ActionBarContainer$ActionBarBackgroundDrawable".to_utf16_vec()),
            DrawableKind::ScrollBar => return Ok("android.widget.ScrollBarDrawable".to_utf16_vec()),
            DrawableKind::NativeImage(shared)=> {
                if shared.lock().unwrap().is_patch{"NinePatchDrawable"}else{"BitmapDrawable"}
            }
            DrawableKind::Color(_) => "ColorDrawable",
            DrawableKind::NativeShape(_) => "ShapeDrawable",
            DrawableKind::PlainWrapper=>"DrawableWrapper",
            DrawableKind::LiveAdaptive(_)=>"AdaptiveIconDrawable",
            DrawableKind::ColorStateList(_) => "ColorStateListDrawable",
            DrawableKind::Gradient(_) => "GradientDrawable",
            DrawableKind::NativeVector(_) => "VectorDrawable",
            DrawableKind::NativeAnimatedVector(_) => "AnimatedVectorDrawable",
            DrawableKind::Layer(_) => "LayerDrawable",
            DrawableKind::Ripple(_) => "RippleDrawable",
            DrawableKind::Wrapper { state } => match state.lock().unwrap().kind {
                WrapperKind::Inset(_) => "InsetDrawable", WrapperKind::Scale(_) => "ScaleDrawable",
                _ => return Err(unpaired("wrapper class readout")),
            },
            DrawableKind::LiveContainer(state) => match &state.lock().unwrap().selection {
                super::super::model::container::ContainerSelection::StateList(row) => {
                    if row.animated.is_some() { "AnimatedStateListDrawable" } else { "StateListDrawable" }
                }
                super::super::model::container::ContainerSelection::AnimationScaleList(_) => {
                    "AnimationScaleListDrawable"
                }
            },
            _ => return Err(unpaired("concrete class readout")),
        };
        Ok(format!("android.graphics.drawable.{name}").to_utf16_vec())
    }
    /// Original RippleDrawable.drawPatternedBackground for MASK_NONE: an opaque explicit
    /// mask, all-opaque content or empty bounds. updateRipplePaint then has no mask shader or
    /// color filter, so the focus background is the state color circle at the scaled alpha.
    unsafe fn ripple_draw_patterned_background(&self, canvas: &DrawingCanvas<'_>,
        shared: &Arc<Mutex<super::super::model::layer::LayerState>>) -> Result<(), CallbackFailure> {
        const MASK_ID: i32 = 0x0102002e;
        const OPAQUE: i32 = -1;
        let rows = shared.lock().unwrap().children.clone();
        let (bounds, hotspot, opacity, state) = {
            let instance = self.instance().lock().unwrap();
            (instance.bounds, instance.hotspot_bounds.unwrap_or_default(),
                instance.ripple_local.background_opacity, instance.state_values())
        };
        let saved_mask_clip = if !bounds.is_empty() {
            let mask_none = match rows.iter().find(|row| row.id == MASK_ID) {
                Some(row) => borrowed(row.drawable.as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?).opacity()? == OPAQUE,
                None => {
                    let mut opaque = true;
                    for row in &rows {
                        let child = row.drawable.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        if borrowed(child).opacity()? != OPAQUE { opaque = false; break; }
                    }
                    opaque
                }
            };
            if !mask_none {
                let s = canvas.save_clip();
                canvas.clip_rect(bounds.left as f32, bounds.top as f32, bounds.right as f32, bounds.bottom as f32);
                Some(s)
            } else {
                None
            }
        } else {
            None
        };
        let (colors, max_radius) = {
            let state = shared.lock().unwrap();
            let ripple = state.ripple.as_ref().expect("completed RippleDrawable state");
            (ripple.color.clone(), ripple.radius)
        };
        let color = colors.get_color_for_state(state.as_deref(), 0xff00_0000)?;
        let alpha = (((color >> 24) as f32 * opacity + 0.5) as i32).min(255);
        if alpha > 0 {
            let radius = if max_radius >= 0 { max_radius } else {
                let (half_width, half_height) = (hotspot.width() as f32 / 2.0, hotspot.height() as f32 / 2.0);
                (half_width * half_width + half_height * half_height).sqrt() as i32
            };
            let mut paint = crate::native_graphics_paint::Paint::new(1)?; // ANTI_ALIAS_FLAG, FILL
            paint.set_color((color & 0x00ff_ffff) | ((alpha as u32) << 24));
            canvas.draw_circle_with_owner_paint(((hotspot.left + hotspot.right) >> 1) as f32,
                ((hotspot.top + hotspot.bottom) >> 1) as f32, radius as f32, paint.as_native_handle())?;
        }
        if let Some(s) = saved_mask_clip {
            canvas.restore_to_count(s)?;
        }
        Ok(())
    }
    /// Records this same live Drawable allocation on the caller's actual Canvas.
    /// # Safety
    /// The original active begin/end interval and same View/component source stay
    /// retained; all Drawable/Canvas access is serialized by the original UI caller.
    pub unsafe fn draw(&self, canvas: &DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        if let Some(class)=self.application_class(){if class.operations().draw.is_some(){return class.draw(self.handle.cast(),canvas);}}
        let kind = self.instance().lock().unwrap().constant.kind.clone();
        match kind {
            #[cfg(native_framework_libcore)]
            DrawableKind::ActionBarBackground(owner) => owner.upgrade()
                .map_or(Ok(()), |owner| owner.draw_bar_background(canvas)),
            DrawableKind::ScrollBar=>self.scrollbar_draw(canvas),
            DrawableKind::LiveAdaptive(state)=>{
                let local=self.instance().lock().unwrap().adaptive_local.as_ref().unwrap().clone();
                local.draw(&state,self.bounds()?,canvas)
            }
            DrawableKind::PlainWrapper=>self.draw_wrapper_super(canvas),
            DrawableKind::NativeShape(_) => {
                let draw = self
                    .instance()
                    .lock()
                    .unwrap()
                    .begin_shape_recording()
                    .map_err(property_failure)?;
                draw.draw(canvas)
            }
            DrawableKind::Gradient(_) => {
                let mut instance = self.instance().lock().unwrap();
                let Some(draw) = instance.gradient_recording().map_err(property_failure)? else {
                    return Ok(());
                };
                if draw.corner_radii.is_some() {
                    // Retain the original final Path through the synchronous built-in Canvas calls.
                    // These calls use SkPath and Paint without invoking the Drawable callback.
                    draw.draw(canvas, Some(&mut instance))?;
                } else {
                    drop(instance);
                    draw.draw(canvas, None)?;
                }
                Ok(())
            }
            DrawableKind::NativeImage(shared)=>{
                let draw={let mut instance=self.instance().lock().unwrap();
                    let bounds=instance.bounds;let rtl=instance.layout_rtl;
                    instance.image_local.as_mut().unwrap().prepare(&shared,bounds,rtl).map_err(property_failure)?};
                draw.draw(canvas)
            }
            DrawableKind::Color(_) => {
                let draw = self.instance().lock().unwrap().begin_color_recording().map_err(property_failure)?;
                let Some(mut draw) = draw else { return Ok(()) };
                canvas.draw_rect_with_owner_paint(draw.bounds.left as f32, draw.bounds.top as f32,
                    draw.bounds.right as f32, draw.bounds.bottom as f32, draw.paint.as_borrowed_native_handle(),
                )?;
                // Original normal-only restore, not a finally on a failed Canvas draw.
                draw.paint.set_color_filter(draw.previous_filter);
                Ok(())
            }
            DrawableKind::NativeVector(shared) => {
                let bounds = self.instance().lock().unwrap().bounds;
                if bounds.width() <= 0 || bounds.height() <= 0 { return Ok(());
                }
                let filter = self.instance().lock().unwrap().vector_recording_filter().map_err(property_failure)?;
                // Original getNativeInstance precedes canReuseCache; filter's own
                // lease remains through the mature Tree call and return checking.
                let native_filter = filter.as_ref().map_or(std::ptr::null_mut(), |filter| filter.native_instance());
                let rtl = self.instance().lock().unwrap().layout_rtl;
                let draw = shared.lock().unwrap().as_mut().unwrap().prepare_recording(bounds, rtl);
                draw.draw(canvas, native_filter).map_err(property_failure)
            }
            DrawableKind::Wrapper { state } => {
                let wrapper = state.lock().unwrap().kind.clone();
                let child = self.instance().lock().unwrap().wrapped.clone();
                match wrapper {
                    WrapperKind::Inset(_) => match child {
                        Some(child) => borrowed(&child).draw(canvas), None => Ok(()),
                    },
                    WrapperKind::Scale(_) => match child {
                        Some(child) => {
                            if child.lock().unwrap().level != 0 { borrowed(&child).draw(canvas)?; }
                            Ok(())
                        }
                        None => Ok(()),
                    },
                    _ => Err(unpaired("reached wrapper draw")),
                }
            }
            DrawableKind::Layer(shared) => {
                if shared.lock().unwrap().transition {
                    return unsafe { self.draw_transition(&shared, canvas) };
                }
                let count = shared.lock().unwrap().children.len();
                for index in 0..count {
                    let child = shared.lock().unwrap().children.get(index)
                        .ok_or_else(|| unpaired("LayerDrawable live child index failure"))?.drawable.clone();
                    if let Some(child) = child { borrowed(&child).draw(canvas)?; }
                }
                Ok(())
            }
            DrawableKind::Ripple(shared) => {
                let style=shared.lock().unwrap().ripple.as_ref().unwrap().style;
                let bounded=!shared.lock().unwrap().children.is_empty();
                // Original Canvas save/clip precedes drawContent; exceptions retain
                // this prefix, never a new finally restore absent from the source.
                let saved=canvas.save_clip();
                if bounded{let b=self.dirty_bounds()?;canvas.clip_rect(b.left as f32,b.top as f32,b.right as f32,b.bottom as f32);}
                let (add, exit, active) = {
                    let mut instance = self.instance().lock().unwrap();
                    let local = &mut instance.ripple_local;
                    let values = (local.add_ripple, local.exiting_animation, local.active);
                    local.add_ripple = false;
                    local.exiting_animation = false;
                    values
                };
                let count=shared.lock().unwrap().children.len();
                for index in 0..count{
                    let row=shared.lock().unwrap().children[index].clone();
                    if row.id!=0x0102002e{
                        let child=row.drawable.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        borrowed(&child).draw(canvas)?;
                    }
                }
                if style!=0{
                    if self.instance().lock().unwrap().ripple_local.run_background_animation{
                        self.ripple_start_background_animation()?;
                    }
                    let bg_opacity = self.instance().lock().unwrap().ripple_local.background_opacity;
                    if bg_opacity != 0.0 {
                        self.ripple_draw_patterned_background(canvas, &shared)?;
                    } else if active || add {
                        // Draw pressed ripple highlight circle using state color without crashing.
                        let (bounds, hotspot, state) = {
                            let instance = self.instance().lock().unwrap();
                            (instance.bounds, instance.hotspot_bounds.unwrap_or(instance.bounds), instance.state_values())
                        };
                        let (colors, max_radius) = {
                            let st = shared.lock().unwrap();
                            let ripple = st.ripple.as_ref().expect("completed RippleDrawable state");
                            (ripple.color.clone(), ripple.radius)
                        };
                        let color = colors.get_color_for_state(state.as_deref(), 0x2000_0000)?;
                        let alpha = ((color >> 24) as i32).min(255);
                        if alpha > 0 && !bounds.is_empty() {
                            let radius = if max_radius >= 0 { max_radius } else {
                                let (hw, hh) = (hotspot.width() as f32 / 2.0, hotspot.height() as f32 / 2.0);
                                (hw * hw + hh * hh).sqrt() as i32
                            };
                            let mut paint = crate::native_graphics_paint::Paint::new(1)?;
                            paint.set_color((color & 0x00ff_ffff) | ((alpha as u32) << 24));
                            canvas.draw_circle_with_owner_paint(
                                ((hotspot.left + hotspot.right) >> 1) as f32,
                                ((hotspot.top + hotspot.bottom) >> 1) as f32,
                                radius as f32,
                                paint.as_native_handle(),
                            )?;
                        }
                    }
                    let _ = exit;
                }
                canvas.restore_to_count(saved)
            }
            DrawableKind::NativeAnimatedVector(shared) => {
                if !canvas.is_hardware_accelerated() { self.vector_fallback_to_ui()?; }
                if let Some(set) = self.vector_ui_set() {
                    // Original UI onDraw invalidates while started, including paused.
                    if set.is_started() { self.invalidate_vector()?; }
                } else { self.vector_record_target(canvas.node())?; }
                let vector = shared.lock().unwrap().as_ref().unwrap().vector.clone();
                borrowed(&vector).draw(canvas)
            }
            DrawableKind::LiveContainer(_) => {
                let local=self.container_local();let current=local.lock().unwrap().current.clone();
                if let Some(current)=current{borrowed(&current).draw(canvas)?;}
                let last=local.lock().unwrap().last.clone();
                if let Some(last)=last{borrowed(&last).draw(canvas)?;}Ok(())
            }
            _ => Err(unpaired("reached subclass draw")),
        }
    }
}
