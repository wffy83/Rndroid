// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AdditionalSubtypeUtils preference consumer and stable subtype-id algorithm.
use native_handler_runtime::CallbackFailure;
use native_input_method_subtype_client::InputMethodSubtype;
use super::{resource_ids as r, subtype_locale::SubtypeLocaleUtils};

fn split_discard_trailing(value: &str, delimiter: char) -> Vec<&str> {
    if value.is_empty() { return vec![""]; }
    let mut fields: Vec<_> = value.split(delimiter).collect();
    while fields.last() == Some(&"") { fields.pop(); }
    fields
}
fn extra(locale: &str, layout: &str, ascii: bool, emoji: bool, sdk: Option<i32>) -> String {
    let mut values = vec![format!("KeyboardLayoutSet={layout}")];
    if ascii { values.push("AsciiCapable".to_owned()); }
    if sdk.map_or(true, |sdk| sdk >= 16) && SubtypeLocaleUtils::is_exceptional_locale(locale) {
        values.push(format!("UntranslatableReplacementStringInSubtypeName={}",
            SubtypeLocaleUtils::keyboard_layout_display_name(layout).as_deref().unwrap_or("null")));
    }
    if emoji && sdk.map_or(true, |sdk| sdk >= 19) { values.push("EmojiCapable".to_owned()); }
    values.push("isAdditionalSubtype".to_owned());
    values.join(",")
}
fn string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
}
pub(crate) fn create(preference: Option<&str>) -> Result<Vec<Option<InputMethodSubtype>>, CallbackFailure> {
    let Some(preference) = preference.filter(|s| !s.is_empty()) else { return Ok(Vec::new()); };
    let mut subtypes = Vec::new();
    for item in split_discard_trailing(preference, ';') {
        let fields = split_discard_trailing(item, ':');
        if fields.len() != 2 && fields.len() != 3 {
            native_log_output::warning(native_log_output::MAIN, "AdditionalSubtypeUtils",
                &format!("Unknown additional subtype specified: {item} in {preference}"));
            continue;
        }
        let locale = fields[0];
        let layout = fields[1];
        // The optional persisted extra value is intentionally ignored, as in
        // createAsciiEmojiCapableAdditionalSubtype, rather than copied into the owner.
        let name = SubtypeLocaleUtils::subtype_name_id(locale, layout)?;
        let platform_extra = extra(locale, layout, true, true, Some(super::settings_values::build_compat()?.sdk));
        let compatibility_extra = extra(locale, layout, true, true, None);
        let id = [string_hash(locale), string_hash("keyboard"), string_hash(&compatibility_extra), 1237, 1237]
            .into_iter().fold(1_i32, |hash, value| hash.wrapping_mul(31).wrapping_add(value));
        let subtype = InputMethodSubtype::new(name as i32, r::IC_IME_SWITCHER_DARK as i32,
            Some(&locale.encode_utf16().collect::<Vec<_>>()), Some(&"keyboard".encode_utf16().collect::<Vec<_>>()),
            Some(&platform_extra.encode_utf16().collect::<Vec<_>>()), false, false, id)?;
        if subtype.name_resource_id() == r::SUBTYPE_GENERIC as i32 { continue; }
        subtypes.push(Some(subtype));
    }
    Ok(subtypes)
}
