// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TextAppearanceSpan Context constructors, compiled in their original
//! package separately from the span entity to avoid the Resources/View cycle.
//! There is no second span, cache, resource parser or appearance authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_locale_list_client::LocaleList;
use crate::native_text_style::{TextAppearanceSpan, TextAppearanceContextFields};
use std::sync::Arc;

/// Original Context/TextAppearance constructor, with optional Theme color override.
/// # Safety
/// Same original Context/component/image survives every virtual getter and
/// synchronous Resources/Theme/font operation on its original owner.
pub unsafe fn from_context(context: Option<&dyn crate::native_view_context::ViewContext>,
    appearance: i32, color_list: i32) -> Result<Arc<TextAppearanceSpan>, CallbackFailure> {
    use native_system_resources_client::styleables as r;
    let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut array = theme.obtain_styled_attributes_null_classified(&r::TEXTAPPEARANCE, 0, appearance as u32)?;
    let mut color = array.get_color_state_list(r::TEXTAPPEARANCE_TEXTCOLOR)?;
    let link_color = array.get_color_state_list(r::TEXTAPPEARANCE_TEXTCOLORLINK)?;
    let size = array.get_dimension_pixel_size(r::TEXTAPPEARANCE_TEXTSIZE, -1)?;
    let style = array.get_int(r::TEXTAPPEARANCE_TEXTSTYLE, 0)?;
    let typeface = if !context.is_restricted()? && context.can_load_unsafe_resources()? {
        // Original constructor has no TextView.readTextAppearance font catch.
        array.get_font(r::TEXTAPPEARANCE_FONTFAMILY).map_err(|error| error.into_callback_failure())?
    } else { None };
    let family = if typeface.is_some() { None } else {
        match array.get_string_units_classified(r::TEXTAPPEARANCE_FONTFAMILY)? {
            Some(family) => Some(family),
            None => match array.get_int(r::TEXTAPPEARANCE_TYPEFACE, 0)? {
                1 => Some("sans".to_utf16_vec()),
                2 => Some("serif".to_utf16_vec()),
                3 => Some("monospace".to_utf16_vec()),
                _ => None,
            },
        }
    }.map(Arc::new);
    let weight = array.get_int(r::TEXTAPPEARANCE_TEXTFONTWEIGHT, -1)?;
    let locales = array.get_string_units_classified(r::TEXTAPPEARANCE_TEXTLOCALE)?
        .map(|units| LocaleList::for_language_tags_utf16(Some(&units))).transpose()?
        .filter(|locales| !locales.is_empty());
    let shadow_radius = array.get_float_classified(r::TEXTAPPEARANCE_SHADOWRADIUS, 0.0)?;
    let shadow_dx = array.get_float_classified(r::TEXTAPPEARANCE_SHADOWDX, 0.0)?;
    let shadow_dy = array.get_float_classified(r::TEXTAPPEARANCE_SHADOWDY, 0.0)?;
    let shadow_color = array.get_int(r::TEXTAPPEARANCE_SHADOWCOLOR, 0)? as u32;
    let has_elegant = array.has_value_classified(r::TEXTAPPEARANCE_ELEGANTTEXTHEIGHT)?;
    let elegant = array.get_boolean_classified(r::TEXTAPPEARANCE_ELEGANTTEXTHEIGHT, false)?;
    let has_letter_spacing = array.has_value_classified(r::TEXTAPPEARANCE_LETTERSPACING)?;
    let letter_spacing = array.get_float_classified(r::TEXTAPPEARANCE_LETTERSPACING, 0.0)?;
    let features = array.get_string_units_classified(r::TEXTAPPEARANCE_FONTFEATURESETTINGS)?.map(Arc::new);
    let variations = array.get_string_units_classified(r::TEXTAPPEARANCE_FONTVARIATIONSETTINGS)?.map(Arc::new);
    array.recycle_classified()?;
    if color_list >= 0 {
        // Original getTheme is called again, after first normal-only recycle.
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut colors = theme.obtain_styled_attributes_null_classified(&r::THEME, 0, r::THEME_RESOURCE)?;
        color = colors.get_color_state_list(color_list as usize)?;
        colors.recycle_classified()?;
    }
    Ok(TextAppearanceSpan::from_context_values(family, style, size, color, link_color,
        TextAppearanceContextFields { typeface, weight, locales, shadow_radius,
            shadow_dx, shadow_dy, shadow_color, has_elegant, elegant,
            has_letter_spacing, letter_spacing, features, variations }))
}
/// Original two-argument Context overload, delegating colorList=-1.
/// # Safety
/// Same Context/callback-source contract as from_context.
pub unsafe fn from_context_default(context: Option<&dyn crate::native_view_context::ViewContext>,
    appearance: i32) -> Result<Arc<TextAppearanceSpan>, CallbackFailure> {
    from_context(context, appearance, -1)
}
