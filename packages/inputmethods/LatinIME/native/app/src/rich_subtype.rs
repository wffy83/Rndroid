// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RichInputMethodSubtype and the APP's original LocaleUtils value cache.
use native_handler_runtime::CallbackFailure;
use native_input_method_subtype_client::InputMethodSubtype;
use native_locale_client::LocaleValue;
use std::{collections::HashMap, sync::{Arc, Mutex}};
use once_cell::sync::OnceCell;

pub(crate) struct RichSubtype {
    pub(crate) raw: InputMethodSubtype,
    pub(crate) locale: LocaleValue,
    #[allow(dead_code)] // Retain the original Locale object separately from the mapped effective Locale.
    pub(crate) original_locale: LocaleValue,
}
struct Class {
    locale_map: Vec<(LocaleValue, LocaleValue)>,
    no_language_placeholder: Arc<RichSubtype>,
    // Both original static initializers execute even when only the QWERTY
    // fallback is requested; this is not an enabled emoji input path.
    _emoji_placeholder: Arc<RichSubtype>,
    no_language: Mutex<Option<Arc<RichSubtype>>>,
}
fn class() -> Result<&'static Class, CallbackFailure> {
    static CLASS: OnceCell<Result<Class, CallbackFailure>> = OnceCell::new();
    CLASS.get_or_init(|| {
        let locale_map = if super::settings_values::build_compat()?.effective_sdk >= 21 {
            vec![(LocaleValue::for_language_tag(&"sr-Latn".encode_utf16().collect::<Vec<_>>()),
                LocaleValue::from_parts(&"sr_ZZ".encode_utf16().collect::<Vec<_>>(), &[], &[]))]
        } else { Vec::new() };
        let no_language = placeholder(super::resource_ids::SUBTYPE_NO_LANGUAGE_QWERTY,
            "KeyboardLayoutSet=qwerty,AsciiCapable,EnabledWhenDefaultIsNotAsciiCapable,EmojiCapable",
            0xdde0_bfd3_u32 as i32, &locale_map)?;
        let emoji = placeholder(super::resource_ids::SUBTYPE_EMOJI,
            "KeyboardLayoutSet=emoji,EmojiCapable", 0xd78b_2ed0_u32 as i32, &locale_map)?;
        Ok(Class { locale_map, no_language_placeholder: no_language, _emoji_placeholder: emoji,
            no_language: Mutex::new(None) })
    }).as_ref().map_err(Clone::clone)
}
fn placeholder(name: u32, extra: &str, id: i32, map: &[(LocaleValue, LocaleValue)])
    -> Result<Arc<RichSubtype>, CallbackFailure> {
    let subtype = InputMethodSubtype::new(name as i32, super::resource_ids::IC_IME_SWITCHER_DARK as i32,
        Some(&"zz".encode_utf16().collect::<Vec<_>>()), Some(&"keyboard".encode_utf16().collect::<Vec<_>>()),
        Some(&extra.encode_utf16().collect::<Vec<_>>()), false, false, id)?;
    RichSubtype::new_with_map(subtype, map)
}
pub(crate) fn locale_from_string(value: &[u16]) -> LocaleValue {
    static CACHE: OnceCell<Mutex<HashMap<Vec<u16>, LocaleValue>>> = OnceCell::new();
    let mut cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()))
        .lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(locale) = cache.get(value) { return locale.clone(); }
    // Original String.split("_",3), preserving a trailing component because
    // the limit is positive. No language-tag normalization or hidden subtype cache.
    let mut fields = value.splitn(3, |unit| *unit == u16::from(b'_'));
    let language = fields.next().unwrap_or(&[]);
    let country = fields.next().unwrap_or(&[]);
    let variant = fields.next().unwrap_or(&[]);
    let locale = LocaleValue::from_parts(language, country, variant);
    cache.insert(value.to_vec(), locale.clone());
    locale
}
impl RichSubtype {
    fn new_with_map(raw: InputMethodSubtype, map: &[(LocaleValue, LocaleValue)])
        -> Result<Arc<Self>, CallbackFailure> {
        let original_locale = if super::settings_values::build_compat()?.sdk >= 21 {
            let tag = raw.language_tag();
            if tag.is_empty() { locale_from_string(raw.locale().as_deref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?) }
            else { LocaleValue::for_language_tag(&tag) }
        } else { locale_from_string(raw.locale().as_deref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?) };
        let locale = map.iter().find(|(key, _)| *key == original_locale)
            .map_or_else(|| original_locale.clone(), |(_, locale)| locale.clone());
        Ok(Arc::new(Self { raw, locale, original_locale }))
    }
    pub(crate) fn get(raw: Option<InputMethodSubtype>, manager: &super::rich_imm::RichIMM)
        -> Result<Arc<Self>, CallbackFailure> {
        let class = class()?;
        if let Some(raw) = raw { return Self::new_with_map(raw, &class.locale_map); }
        if let Some(subtype) = class.no_language.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(subtype);
        }
        if let Some(raw) = manager.find_subtype("zz", "qwerty")? {
            let subtype = Self::new_with_map(raw, &class.locale_map)?;
            *class.no_language.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(subtype.clone());
            return Ok(subtype);
        }
        native_log_output::warning(native_log_output::MAIN, "RichInputMethodSubtype",
            "Can't find any language with QWERTY subtype");
        // InputMethodSubtype is the actual final platform class; Object.toString
        // uses its overridden public hashCode, not the opaque handle's address.
        let subtype = &class.no_language_placeholder;
        let locale = subtype.locale.locale_string().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        let mut text: Vec<u16> = format!("No input method subtype found; returning placeholder subtype: Multi-lingual subtype: android.view.inputmethod.InputMethodSubtype@{:x}, ",
            subtype.raw.hash_code() as u32).encode_utf16().collect();
        text.extend(locale);
        native_log_output::warning_nullable(native_log_output::MAIN,
            Some(&"RichInputMethodSubtype".encode_utf16().collect::<Vec<_>>()), Some(&text))?;
        Ok(subtype.clone())
    }
}
