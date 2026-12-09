// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/animation/AnimationUtils.java
// Copyright (C) 2007 The Android Open Source Project

//! Original AnimationUtils.loadAnimation and the selected XML constructors.
//! Resources owns parser/theme/TypedArray state; Animation owns all timing/state.
use crate::native_animation_utils_interpolator_client::{inflate_failure, load_shared_interpolator,
    not_found, resource_failure, InterpolatorContext};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{styleables, ClassifiedXmlResourceError,
    ThemedTypedArray, XmlResourceParser};
use crate::native_view_animation::{Animation, Description, XmlAnimationKind};
use std::sync::Arc;

/// The original Context calls required by these constructors. This is the same
/// Context passed by AttributeCache.Entry, never a substitute package context.
pub trait AnimationContext: InterpolatorContext {
    /// AnimationSet reads Context.getApplicationInfo.targetSdkVersion after super.
    fn animation_target_sdk(&self) -> Result<i32, CallbackFailure>;
    /// Description's dimension branch executes the same Context Resources and
    /// live DisplayMetrics read. This keeps Resources' owner independent of
    /// AnimationUtils' stateless XML layer, not a second metrics snapshot.
    fn animation_display_metrics(&self)
        -> Result<crate::native_display_metrics::DisplayMetricsObject, CallbackFailure>;
}

fn array(context: &dyn AnimationContext, parser: &mut XmlResourceParser, attributes: &[u32])
    -> Result<ThemedTypedArray, CallbackFailure> {
    let theme = context.interpolator_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    theme.obtain_styled_attributes_xml_classified(parser, attributes, 0, 0)
}

fn superclass(context: &dyn AnimationContext, parser: &mut XmlResourceParser,
    animation: &Animation) -> Result<(), CallbackFailure> {
    let mut a = array(context, parser, &styleables::ANIMATION)?;
    animation.set_duration(i64::from(a.get_int(styleables::ANIMATION_DURATION, 0)?))?;
    animation.set_start_offset(i64::from(a.get_int(styleables::ANIMATION_STARTOFFSET, 0)?));
    animation.set_fill_enabled(a.get_boolean_classified(styleables::ANIMATION_FILLENABLED, false)?);
    animation.set_fill_before(a.get_boolean_classified(styleables::ANIMATION_FILLBEFORE, true)?);
    animation.set_fill_after(a.get_boolean_classified(styleables::ANIMATION_FILLAFTER, false)?);
    animation.set_repeat_count(a.get_int(styleables::ANIMATION_REPEATCOUNT, 0)?);
    animation.set_repeat_mode(a.get_int(styleables::ANIMATION_REPEATMODE, 1)?);
    animation.set_z_adjustment(a.get_int(styleables::ANIMATION_ZADJUSTMENT, 0)?);
    animation.set_backdrop_color(a.get_int(styleables::ANIMATION_BACKDROPCOLOR, 0)?);
    // Deprecated setDetachWallpaper is an original no-op, but its argument is read.
    let _ = a.get_boolean_classified(styleables::ANIMATION_DETACHWALLPAPER, false)?;
    animation.set_show_wallpaper(a.get_boolean_classified(styleables::ANIMATION_SHOWWALLPAPER, false)?);
    animation.set_has_rounded_corners(a.get_boolean_classified(styleables::ANIMATION_HASROUNDEDCORNERS, false)?);
    animation.set_show_backdrop(a.get_boolean_classified(styleables::ANIMATION_SHOWBACKDROP, false)?);
    let interpolator = a.get_resource_id_classified(styleables::ANIMATION_INTERPOLATOR, 0)?;
    // Original recycle is normal-only, and precedes optional interpolator XML loading.
    a.recycle_classified()?;
    if interpolator > 0 {
        // Stable Rust lacks trait-object upcasting; this thin borrow delegates
        // the two original virtual getters, without a Context/state allocation.
        let view = InterpolatorView(context);
        if let Some(value) = load_shared_interpolator(&view, interpolator as u32)? {
            animation.set_interpolator(value);
        }
    }
    animation.ensure_interpolator();
    Ok(())
}

struct InterpolatorView<'a>(&'a dyn AnimationContext);
impl InterpolatorContext for InterpolatorView<'_> {
    fn interpolator_resources(&self) -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
        self.0.interpolator_resources()
    }
    fn interpolator_theme(&self) -> Result<Option<native_system_resources_client::Theme>, CallbackFailure> {
        self.0.interpolator_theme()
    }
}

fn description(context: &dyn AnimationContext, value: Option<(u32, u32)>)
    -> Result<Description, CallbackFailure> {
    let Some((kind, data)) = value else { return Ok(Description::default()); };
    let result = match kind {
        6 => Description { kind: if data & 0xf == 1 { 2 } else { 1 },
            value: native_framework_resources::typed_value::complex_to_float(data) },
        4 => Description { kind: 0, value: f32::from_bits(data) },
        0x10..=0x1f => Description { kind: 0, value: data as i32 as f32 },
        5 => {
            let metrics = context.animation_display_metrics()?;
            let pixels = crate::native_typed_value_owner::apply_dimension(data & 0xf,
                native_framework_resources::typed_value::complex_to_float(data),&metrics);
            Description { kind: 0, value: pixels }
        }
        _ => Description::default(),
    };
    Ok(result)
}

fn construct(context: &dyn AnimationContext, parser: &mut XmlResourceParser, name: &str)
    -> Result<Arc<Animation>, CallbackFailure> {
    let kind = match name {
        "set" => XmlAnimationKind::Set,
        "alpha" => XmlAnimationKind::Alpha,
        "translate" => XmlAnimationKind::Translate,
        "scale" => XmlAnimationKind::Scale,
        "rotate" => XmlAnimationKind::Rotate,
        "extend" => XmlAnimationKind::Extend,
        "cliprect" => return Err(CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                format!("Original {name} Animation XML constructor is not yet paired")))),
        _ => return Err(inflate_failure(&format!("Unknown animation name: {name}"))),
    };
    let animation = Animation::new_xml(kind);
    superclass(context, parser, &animation)?;
    match kind {
        XmlAnimationKind::Set => {
            animation.initialize_xml_set_fields();
            let mut a = array(context, parser, &styleables::ANIMATIONSET)?;
            let share = a.get_boolean_classified(styleables::ANIMATIONSET_SHAREINTERPOLATOR, true)?;
            animation.finish_xml_set(share, 0);
            let mut flags = 0;
            if context.animation_target_sdk()? >= 14 {
                for (index, flag) in [(styleables::ANIMATIONSET_DURATION, 32),
                    (styleables::ANIMATIONSET_FILLBEFORE, 2), (styleables::ANIMATIONSET_FILLAFTER, 1),
                    (styleables::ANIMATIONSET_REPEATMODE, 4), (styleables::ANIMATIONSET_STARTOFFSET, 8)] {
                    if a.has_value_classified(index)? { flags |= flag; }
                    animation.finish_xml_set(share, flags);
                }
            }
            a.recycle_classified()?;
        }
        XmlAnimationKind::Alpha => {
            let mut a = array(context, parser, &styleables::ALPHAANIMATION)?;
            let from = a.get_float_classified(styleables::ALPHAANIMATION_FROMALPHA, 1.0)?;
            animation.set_alpha_values(from, 0.0);
            let to = a.get_float_classified(styleables::ALPHAANIMATION_TOALPHA, 1.0)?;
            animation.set_alpha_values(from, to);
            a.recycle_classified()?;
        }
        XmlAnimationKind::Scale => {
            // Original final mResources assignment follows the complete super,
            // not the outer loadAnimation Resources or an early metrics snapshot.
            animation.set_scale_resources(context.interpolator_resources()?);
            let mut a = array(context, parser, &styleables::SCALEANIMATION)?;
            for (position, index) in [
                styleables::SCALEANIMATION_FROMXSCALE, styleables::SCALEANIMATION_TOXSCALE,
                styleables::SCALEANIMATION_FROMYSCALE, styleables::SCALEANIMATION_TOYSCALE]
                .into_iter().enumerate() {
                animation.set_scale_xml_value(position, a.peek_value_kind_and_data(index)?);
            }
            let pivot = description(context, a.peek_value_kind_and_data(styleables::SCALEANIMATION_PIVOTX)?)?;
            animation.set_scale_xml_pivot(0, pivot);
            let pivot = description(context, a.peek_value_kind_and_data(styleables::SCALEANIMATION_PIVOTY)?)?;
            animation.set_scale_xml_pivot(1, pivot);
            a.recycle_classified()?;
            animation.finish_scale_xml();
        }
        XmlAnimationKind::Rotate => {
            let mut a = array(context, parser, &styleables::ROTATEANIMATION)?;
            for (position, index) in [styleables::ROTATEANIMATION_FROMDEGREES,
                styleables::ROTATEANIMATION_TODEGREES].into_iter().enumerate() {
                animation.set_rotate_xml_degrees(position, a.get_float_classified(index, 0.0)?);
            }
            for (position, index) in [styleables::ROTATEANIMATION_PIVOTX,
                styleables::ROTATEANIMATION_PIVOTY].into_iter().enumerate() {
                let pivot = description(context, a.peek_value_kind_and_data(index)?)?;
                animation.set_rotate_xml_pivot(position, pivot);
            }
            a.recycle_classified()?;
            animation.finish_rotate_xml();
        }
        XmlAnimationKind::Translate => {
            let mut a = array(context, parser, &styleables::TRANSLATEANIMATION)?;
            let mut values = [Description::default(); 4];
            for (position, index) in [
                styleables::TRANSLATEANIMATION_FROMXDELTA, styleables::TRANSLATEANIMATION_TOXDELTA,
                styleables::TRANSLATEANIMATION_FROMYDELTA, styleables::TRANSLATEANIMATION_TOYDELTA]
                .into_iter().enumerate() {
                values[position] = description(context, a.peek_value_kind_and_data(index)?)?;
                animation.set_translate_descriptions(values);
            }
            a.recycle_classified()?;
        }
        XmlAnimationKind::Extend => {
            let mut a = array(context, parser, &styleables::EXTENDANIMATION)?;
            let mut values = [Description::default(); 8];
            for (position, index) in [
                styleables::EXTENDANIMATION_FROMEXTENDLEFT, styleables::EXTENDANIMATION_FROMEXTENDTOP,
                styleables::EXTENDANIMATION_FROMEXTENDRIGHT, styleables::EXTENDANIMATION_FROMEXTENDBOTTOM,
                styleables::EXTENDANIMATION_TOEXTENDLEFT, styleables::EXTENDANIMATION_TOEXTENDTOP,
                styleables::EXTENDANIMATION_TOEXTENDRIGHT, styleables::EXTENDANIMATION_TOEXTENDBOTTOM]
                .into_iter().enumerate() {
                values[position] = description(context, a.peek_value_kind_and_data(index)?)?;
                animation.set_extend_descriptions(values);
            }
            a.recycle_classified()?;
        }
    }
    Ok(animation)
}

fn create(context: &dyn AnimationContext, parser: &mut XmlResourceParser,
    parent: Option<&Arc<Animation>>, depth: i32, id: u32)
    -> Result<Option<Arc<Animation>>, CallbackFailure> {
    let mut animation = None;
    loop {
        let event = parser.next_event_typed().map_err(|error| match error {
            ClassifiedXmlResourceError::Parser(original) => not_found(id, resource_failure(original)).into_failure(),
            ClassifiedXmlResourceError::Resource(original) => resource_failure(original),
        })?;
        if event.event_type == 1 || (event.event_type == 3 && event.depth <= depth) { break; }
        if event.event_type != 2 { continue; }
        let name = event.name.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let current = construct(context, parser, name)?;
        if name == "set" { create(context, parser, Some(&current), event.depth, id)?; }
        if let Some(parent) = parent { parent.add_animation(current.clone()); }
        animation = Some(current);
    }
    Ok(animation)
}

/// Original parser finally applies to construction/parse errors and legal null.
/// Only original parser exceptions gain AnimationUtils' caused NotFound wrapper;
/// arbitrary Context/Resources/constructor failures retain their real identity.
pub fn load_animation(context: &dyn AnimationContext, id: u32)
    -> Result<Option<Arc<Animation>>, CallbackFailure> {
    let resources = context.interpolator_resources()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut parser = resources.animation(id).map_err(resource_failure)?;
    let result = create(context, &mut parser, None, 0, id);
    parser.close();
    result
}
