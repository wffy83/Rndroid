// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TextAppearanceSpan; retained ColorStateList/Locale/Typeface stay
//! the same allocations in their original owners.
use crate::native_text_style::{CharacterStyle, MetricAffectingSpan};
use native_handler_runtime::CallbackFailure;
use crate::native_text_paint::TextPaint;
use native_typeface_client::Typeface;
use native_color_state_list_client::ColorStateList;
use native_locale_list_client::LocaleList;
use std::sync::Arc;
/// Constructor-only owned field transfer inside the original text.style package.
/// Not a second Android object, live state snapshot, SDK or resource parser.
#[doc(hidden)]
pub struct TextAppearanceContextFields {
    /// Same loaded Typeface; no replacement allocation.
    pub typeface: Option<Typeface>,
    /// Original font weight.
    pub weight: i32,
    /// Same original LocaleList.
    pub locales: Option<LocaleList>,
    /// Original shadow radius.
    pub shadow_radius: f32,
    /// Original shadow horizontal offset.
    pub shadow_dx: f32,
    /// Original shadow vertical offset.
    pub shadow_dy: f32,
    /// Original shadow color.
    pub shadow_color: u32,
    /// Original has-elegant flag.
    pub has_elegant: bool,
    /// Original elegant value.
    pub elegant: bool,
    /// Original has-letter-spacing flag.
    pub has_letter_spacing: bool,
    /// Original letter spacing.
    pub letter_spacing: f32,
    /// Same feature String.
    pub features: Option<Arc<Vec<u16>>>,
    /// Same variation String.
    pub variations: Option<Arc<Vec<u16>>>,
}
/// Original TextAppearanceSpan, with its actual optional font/style/color fields.
/// The StringBlock constructor uses the five-value overload, not a theme substitute.
pub struct TextAppearanceSpan {
    family: Option<Arc<Vec<u16>>>, style: i32, size: i32,
    color: Option<ColorStateList>, link_color: Option<ColorStateList>,
    typeface: Option<Typeface>, weight: i32, locales: Option<LocaleList>,
    shadow_radius: f32, shadow_dx: f32, shadow_dy: f32, shadow_color: u32,
    has_elegant: bool, elegant: bool, has_letter_spacing: bool, letter_spacing: f32,
    features: Option<Arc<Vec<u16>>>, variations: Option<Arc<Vec<u16>>>,
}
impl TextAppearanceSpan {
    /// Original String/style/size/colors constructor, including nullable family/colors.
    pub fn new(family: Option<Arc<Vec<u16>>>, style: i32, size: i32,
        color: Option<ColorStateList>, link_color: Option<ColorStateList>) -> Arc<Self> {
        Arc::new(Self { family, style, size, color, link_color, typeface: None,
            weight: -1, locales: None, shadow_radius: 0.0, shadow_dx: 0.0, shadow_dy: 0.0,
            shadow_color: 0, has_elegant: false, elegant: false,
            has_letter_spacing: false, letter_spacing: 0.0, features: None, variations: None })
    }
    /// Same class's constructor-only completion after the original Context
    /// reads. Uses the five-value constructor and the SAME one span allocation;
    /// no callback or reference publication occurs before all fields are ready.
    #[doc(hidden)]
    pub fn from_context_values(family: Option<Arc<Vec<u16>>>, style: i32, size: i32,
        color: Option<ColorStateList>, link_color: Option<ColorStateList>,
        values: TextAppearanceContextFields) -> Arc<Self> {
        let mut result = Self::new(family, style, size, color, link_color);
        let target = Arc::get_mut(&mut result).expect("unpublished original constructor allocation");
        target.typeface = values.typeface; target.weight = values.weight;
        target.locales = values.locales; target.shadow_radius = values.shadow_radius;
        target.shadow_dx = values.shadow_dx; target.shadow_dy = values.shadow_dy;
        target.shadow_color = values.shadow_color; target.has_elegant = values.has_elegant;
        target.elegant = values.elegant; target.has_letter_spacing = values.has_letter_spacing;
        target.letter_spacing = values.letter_spacing; target.features = values.features;
        target.variations = values.variations;
        result
    }
    /// Original getFamily.
    pub fn family(&self) -> Option<&[u16]> { self.family.as_ref().map(|family| family.as_slice()) }
    /// Same original String allocation for the public getFamily result.
    pub fn family_value(&self) -> Option<Arc<Vec<u16>>> { self.family.clone() }
    /// Original getTextStyle.
    pub fn text_style(&self) -> i32 { self.style }
    /// Original getTextSize.
    pub fn text_size(&self) -> i32 { self.size }
    /// Original getTextColor retains the same ColorStateList.
    pub fn text_color(&self) -> Option<ColorStateList> { self.color.clone() }
    /// Original getLinkTextColor.
    pub fn link_text_color(&self) -> Option<ColorStateList> { self.link_color.clone() }
    /// Original getTypeface.
    pub fn typeface(&self) -> Option<Typeface> { self.typeface.clone() }
    /// Original getTextFontWeight, including the unspecified -1 value.
    pub fn text_font_weight(&self) -> i32 { self.weight }
    /// Original getTextLocales.
    pub fn text_locales(&self) -> Option<LocaleList> { self.locales.clone() }
    /// Original getShadowRadius.
    pub fn shadow_radius(&self) -> f32 { self.shadow_radius }
    /// Original getShadowDx.
    pub fn shadow_dx(&self) -> f32 { self.shadow_dx }
    /// Original getShadowDy.
    pub fn shadow_dy(&self) -> f32 { self.shadow_dy }
    /// Original getShadowColor.
    pub fn shadow_color(&self) -> u32 { self.shadow_color }
    /// Original isElegantTextHeight value (the has-value bit is independent).
    pub fn elegant_text_height(&self) -> bool { self.elegant }
    /// Original getLetterSpacing value, independent of the has-value bit.
    pub fn letter_spacing(&self) -> f32 { self.letter_spacing }
    /// Original nullable font-feature String contents.
    pub fn font_feature_settings(&self) -> Option<&[u16]> { self.features.as_ref().map(|value| value.as_slice()) }
    /// Original nullable font-variation String contents.
    pub fn font_variation_settings(&self) -> Option<&[u16]> { self.variations.as_ref().map(|value| value.as_slice()) }

    fn apply_measure(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        let mut style = 0;
        let styled = if let Some(typeface) = self.typeface.as_ref() {
            style = self.style;
            Some(Typeface::create_from_typeface(Some(typeface), style)?)
        } else if self.family.is_some() || self.style != 0 {
            let previous = paint.paint.typeface();
            style = previous.as_ref().map_or(0, Typeface::style) | self.style;
            Some(if let Some(family) = self.family.as_ref() { Typeface::create(Some(family), style)? }
                else if let Some(previous) = previous.as_ref() { Typeface::create_from_typeface(Some(previous), style)? }
                else { Typeface::default_from_style(style)? })
        } else { None };
        if let Some(styled) = styled {
            let ready = if self.weight >= 0 {
                let weighted = Typeface::create_with_weight(Some(&styled), self.weight.min(1000), style & 2 != 0)?;
                // Original setter returns the same argument and commits it before
                // fake-style reads, then the original second setter still occurs.
                paint.paint.set_typeface(Some(&weighted))?.expect("nonnull original setTypeface argument")
            } else { styled };
            let fake = style & !ready.style();
            if fake & 1 != 0 { paint.paint.set_fake_bold_text(true); }
            if fake & 2 != 0 { paint.paint.set_text_skew_x(-0.25); }
            paint.paint.set_typeface(Some(&ready))?;
        }
        if self.size > 0 { paint.paint.set_text_size(self.size as f32); }
        if let Some(locales) = self.locales.as_ref() {
            unsafe { crate::native_graphics_paint::set_text_locales(paint.paint.as_native_handle(), Some(locales.clone())) }?;
        }
        if self.has_elegant {
            unsafe { crate::native_graphics_paint::set_elegant_text_height(paint.paint.as_native_handle(), self.elegant) };
        }
        if self.has_letter_spacing {
            unsafe { crate::native_graphics_paint::set_letter_spacing(paint.paint.as_native_handle(), self.letter_spacing) };
        }
        if let Some(features) = self.features.as_ref() {
            unsafe { crate::native_graphics_paint::set_font_feature_settings(paint.paint.as_native_handle(), Some(features.clone())) }?;
        }
        if let Some(variations) = self.variations.as_ref() {
            unsafe { crate::native_graphics_paint::set_font_variation_settings(paint.paint.as_native_handle(), Some(variations.clone())) }?;
        }
        Ok(())
    }
}
impl CharacterStyle for TextAppearanceSpan {
    fn update_draw_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> {
        self.apply_measure(paint)?;
        if let Some(color) = self.color.as_ref() {
            let value = match paint.drawable_state.as_ref() {
                Some(state) => color.get_color_for_state(Some(&state.lock().unwrap_or_else(|e| e.into_inner())), 0),
                None => color.get_color_for_state(None, 0),
            }?;
            paint.paint.set_color(value);
        }
        if let Some(color) = self.link_color.as_ref() {
            paint.link_color = match paint.drawable_state.as_ref() {
                Some(state) => color.get_color_for_state(Some(&state.lock().unwrap_or_else(|e| e.into_inner())), 0),
                None => color.get_color_for_state(None, 0),
            }?;
        }
        if self.shadow_color != 0 {
            unsafe { crate::native_graphics_paint::set_shadow_layer(paint.paint.as_native_handle(),
                crate::native_graphics_paint::ShadowLayer { radius: self.shadow_radius, dx: self.shadow_dx,
                    dy: self.shadow_dy, color: u64::from(self.shadow_color) << 32 }) }?;
        }
        Ok(())
    }
    fn underlying(&self) -> Result<Option<&dyn CharacterStyle>, CallbackFailure> { Ok(Some(self)) }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}
impl MetricAffectingSpan for TextAppearanceSpan {
    fn update_measure_state(&self, paint: &mut TextPaint) -> Result<(), CallbackFailure> { self.apply_measure(paint) }
    fn as_character_style(&self) -> &dyn CharacterStyle { self }
}


impl crate::native_spannable::SpanObject for TextAppearanceSpan {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn character_style(&self) -> Option<&dyn CharacterStyle> { Some(self) }
    fn metric_affecting_span(&self) -> Option<&dyn MetricAffectingSpan> { Some(self) }
    fn update_layout(&self) -> bool { true }
    fn update_appearance(&self) -> bool { true }
    fn parcelable_span(&self) -> Option<&dyn crate::native_text_style::ParcelableSpan> { Some(self) }
}
impl TextAppearanceSpan {
    /// Original no-descriptor Parcelable contents.
    pub fn describe_contents(&self) -> i32 { 0 }
    /// Original Parcel constructor's field order, including positive colour
    /// creators and actual typed LocaleList header plus String8 body.
    pub fn from_parcel(source: Option<&binder::binder_impl::BorrowedParcel<'_>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let source = crate::native_text_style::parcel::source(source)?;
        let family = crate::native_text_style::parcel::read_string(source)?.map(Arc::new);
        let style = native_binder_death::proxy::read_int(source);
        let size = native_binder_death::proxy::read_int(source);
        let color = if native_binder_death::proxy::read_int(source) != 0 {
            let handle = unsafe { crate::native_color_state_list::create_from_parcel(Some(source))? };
            Some(unsafe { native_color_state_list_client::ColorStateList::from_native_handle(
                std::ptr::NonNull::new_unchecked(handle)) })
        } else { None };
        let link_color = if native_binder_death::proxy::read_int(source) != 0 {
            let handle = unsafe { crate::native_color_state_list::create_from_parcel(Some(source))? };
            Some(unsafe { native_color_state_list_client::ColorStateList::from_native_handle(
                std::ptr::NonNull::new_unchecked(handle)) })
        } else { None };
        let face = crate::native_graphics_typeface::leaky_storage::read(Some(source))?;
        let typeface = face.map(|face| unsafe {
            Typeface::from_owned_reference(crate::native_graphics_typeface::reference(face))
        });
        let weight = native_binder_death::proxy::read_int(source);
        let locales = crate::native_locale_list::parcel::read_typed(Some(source))?;
        let shadow_radius = native_binder_death::proxy::read_float(source);
        let shadow_dx = native_binder_death::proxy::read_float(source);
        let shadow_dy = native_binder_death::proxy::read_float(source);
        let shadow_color = native_binder_death::proxy::read_int(source) as u32;
        let has_elegant = native_binder_death::proxy::read_int(source) != 0;
        let elegant = native_binder_death::proxy::read_int(source) != 0;
        let has_letter_spacing = native_binder_death::proxy::read_int(source) != 0;
        let letter_spacing = native_binder_death::proxy::read_float(source);
        let features = crate::native_text_style::parcel::read_string(source)?.map(Arc::new);
        let variations = crate::native_text_style::parcel::read_string(source)?.map(Arc::new);
        Ok(Arc::new(Self { family, style, size, color, link_color, typeface, weight, locales,
            shadow_radius, shadow_dx, shadow_dy, shadow_color, has_elegant, elegant,
            has_letter_spacing, letter_spacing, features, variations }))
    }
}
impl crate::native_text_style::ParcelableSpan for TextAppearanceSpan {
    fn simple_class_name(&self) -> &str { "TextAppearanceSpan" }
    fn span_type_id(&self) -> Result<i32, CallbackFailure> { Ok(17) }
    fn write_to_parcel_internal(&self, parcel: Option<&mut binder::binder_impl::BorrowedParcel<'_>>,
        flags: i32) -> Result<(), CallbackFailure> {
        let parcel = crate::native_text_style::parcel::destination(parcel)?;
        crate::native_text_style::parcel::write_string(parcel, self.family())?;
        crate::native_text_style::parcel::write_int(parcel, self.style)?;
        crate::native_text_style::parcel::write_int(parcel, self.size)?;
        crate::native_text_style::parcel::write_int(parcel, i32::from(self.color.is_some()))?;
        if let Some(color) = self.color.as_ref() {
            unsafe { crate::native_color_state_list::write_to_parcel(color.as_native_handle(), Some(&mut *parcel), flags)?; }
        }
        crate::native_text_style::parcel::write_int(parcel, i32::from(self.link_color.is_some()))?;
        if let Some(color) = self.link_color.as_ref() {
            unsafe { crate::native_color_state_list::write_to_parcel(color.as_native_handle(), Some(&mut *parcel), flags)?; }
        }
        unsafe { crate::native_graphics_typeface::leaky_storage::write(
            self.typeface.as_ref().map(Typeface::as_reference), Some(&mut *parcel))?; }
        crate::native_text_style::parcel::write_int(parcel, self.weight)?;
        crate::native_locale_list::parcel::write_typed(self.locales.as_ref(), Some(&mut *parcel), flags)?;
        crate::native_text_style::parcel::write_float(parcel, self.shadow_radius)?;
        crate::native_text_style::parcel::write_float(parcel, self.shadow_dx)?;
        crate::native_text_style::parcel::write_float(parcel, self.shadow_dy)?;
        crate::native_text_style::parcel::write_int(parcel, self.shadow_color as i32)?;
        crate::native_text_style::parcel::write_int(parcel, i32::from(self.has_elegant))?;
        crate::native_text_style::parcel::write_int(parcel, i32::from(self.elegant))?;
        crate::native_text_style::parcel::write_int(parcel, i32::from(self.has_letter_spacing))?;
        crate::native_text_style::parcel::write_float(parcel, self.letter_spacing)?;
        crate::native_text_style::parcel::write_string(parcel, self.features.as_ref().map(|value| value.as_slice()))?;
        crate::native_text_style::parcel::write_string(parcel, self.variations.as_ref().map(|value| value.as_slice()))
    }
}
