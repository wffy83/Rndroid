// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Themes.getDefaultBodyFont(Context), same nullable font-family String.
use native_handler_runtime::CallbackFailure;
use native_view_client::ConstructorContext;
pub fn default_body_font(
    context: &ConstructorContext,
) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let theme = context
        .theme()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut array = theme.obtain_styled_attributes_null_classified(
        &[crate::r::ATTR_FONTFAMILY],
        0,
        crate::r::STYLE_TEXTAPPEARANCE_DEVICEDEFAULT,
    )?;
    let value = array.get_string_units_classified(0)?;
    array.recycle_classified()?;
    Ok(value)
}
