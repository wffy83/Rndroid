// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/InputMethodSubtype.java
// Copyright (C) 2010 The Android Open Source Project

//! InputMethodSubtype's immutable constructor values and original contains/equality path.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::sync::{Arc, Mutex};
use native_locale_client::LocaleValue;
mod sdk;
pub mod subtype_locale_utils;
pub use sdk::{sdk_reference, sdk_list, sdk_string, retain_sdk_subtype};

/// One original subtype object. Strings keep their Java UTF-16 contents.
#[derive(Debug)]
pub struct InputMethodSubtype {
    name_resource_id: i32,
    name_override: Vec<u16>,
    icon_resource_id: i32,
    physical_keyboard_language_tag: Vec<u16>,
    physical_keyboard_layout_type: Vec<u16>,
    locale: Vec<u16>,
    language_tag: Vec<u16>,
    mode: Vec<u16>,
    extra_value: Vec<u16>,
    // The deprecated constructor stores these three nullable Strings directly. XML/Builder
    // setters and Parcel construction normalize null in their own original locations.
    null_strings: u8,
    auxiliary: bool,
    overrides_implicitly_enabled: bool,
    subtype_id: i32,
    ascii_capable: bool,
    hash_code: i32,
    cached_locale: Mutex<Option<LocaleValue>>,
    cached_canonicalized_language_tag: Mutex<Option<Vec<u16>>>,
    extra_value_cache: Mutex<Option<Vec<(Vec<u16>, Option<Vec<u16>>)>>>,
}

/// Original builder defaults; the XML constructor sets these in Java's evaluation order.
pub struct InputMethodSubtypeBuilder {
    value: InputMethodSubtype,
}

impl Default for InputMethodSubtypeBuilder {
    fn default() -> Self {
        Self { value: InputMethodSubtype { name_resource_id: 0, name_override: Vec::new(), icon_resource_id: 0,
            physical_keyboard_language_tag: Vec::new(), physical_keyboard_layout_type: Vec::new(),
            locale: Vec::new(), language_tag: Vec::new(), mode: Vec::new(), extra_value: Vec::new(), null_strings: 0,
            auxiliary: false, overrides_implicitly_enabled: false, subtype_id: 0,
            ascii_capable: false, hash_code: 0, cached_locale: Mutex::new(None),
            cached_canonicalized_language_tag: Mutex::new(None), extra_value_cache: Mutex::new(None) } }
    }
}

fn string_hash(value: &[u16]) -> i32 {
    value.iter().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
}

fn boolean_hash(value: bool) -> i32 { if value { 1231 } else { 1237 } }

impl InputMethodSubtypeBuilder {
    /// Original new builder, before any XML getter is evaluated.
    pub fn new() -> Self { Self::default() }
    /// Original name-resource assignment.
    pub fn set_name_resource_id(&mut self, value: i32) { self.value.name_resource_id = value; }
    /// Original name override is stored on this subtype, not resolved from its label ID.
    pub fn set_name_override(&mut self, value: Vec<u16>) { self.value.name_override = value; }
    /// Original icon-resource assignment.
    pub fn set_icon_resource_id(&mut self, value: i32) { self.value.icon_resource_id = value; }
    /// Stores the ULocale.toLanguageTag result, or the original null hint's empty String.
    /// The caller must perform that original conversion, not pass an unconverted locale ID.
    pub fn set_physical_keyboard_hint(&mut self, tag: Option<Vec<u16>>, layout: Vec<u16>) {
        self.value.physical_keyboard_language_tag = tag.unwrap_or_default();
        self.value.physical_keyboard_layout_type = layout;
    }
    /// Original null languageTag maps to LANGUAGE_TAG_NONE (the empty String).
    pub fn set_language_tag(&mut self, value: Option<Vec<u16>>) { self.value.language_tag = value.unwrap_or_default(); }
    /// Original null locale maps to the empty String.
    pub fn set_locale(&mut self, value: Option<Vec<u16>>) { self.value.locale = value.unwrap_or_default(); }
    /// Original null mode maps to the empty String.
    pub fn set_mode(&mut self, value: Option<Vec<u16>>) { self.value.mode = value.unwrap_or_default(); }
    /// Original null extraValue maps to the empty String.
    pub fn set_extra_value(&mut self, value: Option<Vec<u16>>) { self.value.extra_value = value.unwrap_or_default(); }
    /// Original auxiliary assignment.
    pub fn set_auxiliary(&mut self, value: bool) { self.value.auxiliary = value; }
    /// Original implicit-enable override assignment.
    pub fn set_overrides_implicitly_enabled(&mut self, value: bool) { self.value.overrides_implicitly_enabled = value; }
    /// Explicit zero retains the original compatible Arrays.hashCode path.
    pub fn set_subtype_id(&mut self, value: i32) { self.value.subtype_id = value; }
    /// Original ASCII-capable assignment.
    pub fn set_ascii_capable(&mut self, value: bool) { self.value.ascii_capable = value; }
    /// Allocates the immutable subtype once; additional-subtype lists retain this same object.
    pub fn build(mut self) -> Arc<InputMethodSubtype> {
        let value = &mut self.value;
        value.hash_code = if value.subtype_id != 0 { value.subtype_id } else {
            let fields = [string_hash(&value.locale), string_hash(&value.mode),
                string_hash(&value.extra_value), boolean_hash(value.auxiliary),
                boolean_hash(value.overrides_implicitly_enabled)];
            let mut hash = fields.into_iter().fold(1i32,
                |hash, field| hash.wrapping_mul(31).wrapping_add(field));
            // Preserve old enabled-subtype IDs when isAsciiCapable is false.
            if value.ascii_capable { hash = hash.wrapping_mul(31).wrapping_add(boolean_hash(true)); }
            hash
        };
        Arc::new(self.value)
    }
}

impl InputMethodSubtype {
    /// Original public eight-argument constructor. Unlike Builder's public setters,
    /// getBuilder assigns locale/mode/extra directly, including null; ASCII stays false.
    #[allow(clippy::too_many_arguments)] // The original public constructor has these eight arguments.
    pub fn new(name: i32, icon: i32, locale: Option<&[u16]>, mode: Option<&[u16]>,
        extra: Option<&[u16]>, auxiliary: bool, implicit: bool, id: i32) -> Arc<Self> {
        let mut builder = InputMethodSubtypeBuilder::new();
        builder.set_name_resource_id(name);
        builder.set_icon_resource_id(icon);
        builder.set_locale(locale.map(<[u16]>::to_vec));
        builder.set_mode(mode.map(<[u16]>::to_vec));
        builder.set_extra_value(extra.map(<[u16]>::to_vec));
        builder.set_auxiliary(auxiliary);
        builder.set_overrides_implicitly_enabled(implicit);
        builder.set_subtype_id(id);
        builder.value.null_strings = u8::from(locale.is_none())
            | (u8::from(mode.is_none()) << 1) | (u8::from(extra.is_none()) << 2);
        builder.build()
    }
    /// Reads the original deprecated constructor's nullable locale String.
    pub fn nullable_locale(&self) -> Option<&[u16]> { (self.null_strings & 1 == 0).then_some(&self.locale) }
    /// Reads the original deprecated constructor's nullable mode String.
    pub fn nullable_mode(&self) -> Option<&[u16]> { (self.null_strings & 2 == 0).then_some(&self.mode) }
    /// Reads the original deprecated constructor's nullable extra-value String.
    pub fn nullable_extra_value(&self) -> Option<&[u16]> { (self.null_strings & 4 == 0).then_some(&self.extra_value) }
    /// Original equals invokes each String on the other subtype, after ID/hash short-circuits.
    /// Nullable deprecated-constructor fields can therefore throw at that precise receiver.
    pub fn equals(&self, other: Option<&Self>) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let Some(other) = other else { return Ok(false); };
        if self.subtype_id != 0 || other.subtype_id != 0 { return Ok(self.hash_code == other.hash_code); }
        if self.hash_code != other.hash_code { return Ok(false); }
        let null = || native_throwable_sdk::null_pointer_message(None);
        if Some(other.nullable_locale().ok_or_else(null)?) != self.nullable_locale() { return Ok(false); }
        if other.language_tag != self.language_tag { return Ok(false); }
        if Some(other.nullable_mode().ok_or_else(null)?) != self.nullable_mode() { return Ok(false); }
        if Some(other.nullable_extra_value().ok_or_else(null)?) != self.nullable_extra_value() { return Ok(false); }
        Ok(other.auxiliary == self.auxiliary
            && other.overrides_implicitly_enabled == self.overrides_implicitly_enabled
            && other.ascii_capable == self.ascii_capable)
    }
    /// Original writeToParcel field order for the existing plain-string XML name projection.
    /// There is no extra hash recomputation, Locale conversion or eager cache read here.
    pub fn write_to_parcel(&self, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
        -> binder::Result<()> {
        use native_binder_death::proxy::{write_int, write_string16, write_string8_utf16};
        write_int(parcel, self.name_resource_id)?;
        // TextUtils.writeToParcel's non-Spanned/CharSequence String encoding.
        write_int(parcel, 1)?;
        write_string8_utf16(parcel, Some(&self.name_override))?;
        write_string8_utf16(parcel, Some(&self.physical_keyboard_language_tag))?;
        write_string8_utf16(parcel, Some(&self.physical_keyboard_layout_type))?;
        write_int(parcel, self.icon_resource_id)?;
        for value in [self.nullable_locale(), Some(self.language_tag.as_slice()),
            self.nullable_mode(), self.nullable_extra_value()] { write_string16(parcel, value)?; }
        for value in [i32::from(self.auxiliary), i32::from(self.overrides_implicitly_enabled),
            self.hash_code, self.subtype_id, i32::from(self.ascii_capable)] {
            write_int(parcel, value)?;
        }
        Ok(())
    }

    /// Original Parcel constructor, retaining the transported hash and ==1 booleans.
    /// Spanned name overrides are outside the existing plain-string projection and remain
    /// explicit rather than silently dropping their spans or pretending an empty name.
    pub fn read_from_parcel(parcel: &binder::binder_impl::BorrowedParcel<'_>)
        -> Result<Arc<Self>, native_handler_runtime::CallbackFailure> {
        use native_binder_death::proxy::{read_int, read_string16, read_string8_utf16};
        let name_resource_id = read_int(parcel);
        let kind = read_int(parcel);
        let name_override = read_string8_utf16(parcel);
        if kind != 1 && name_override.is_some() {
            return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "InputMethodSubtype Spanned name Parcel is not yet paired")));
        }
        let physical_keyboard_language_tag = read_string8_utf16(parcel).unwrap_or_default();
        let physical_keyboard_layout_type = read_string8_utf16(parcel).unwrap_or_default();
        let icon_resource_id = read_int(parcel);
        let locale = read_string16(parcel).unwrap_or_default();
        let language_tag = read_string16(parcel).unwrap_or_default();
        let mode = read_string16(parcel).unwrap_or_default();
        let extra_value = read_string16(parcel).unwrap_or_default();
        let auxiliary = read_int(parcel) == 1;
        let overrides_implicitly_enabled = read_int(parcel) == 1;
        let hash_code = read_int(parcel);
        let subtype_id = read_int(parcel);
        let ascii_capable = read_int(parcel) == 1;
        Ok(Arc::new(Self { name_resource_id, name_override: name_override.unwrap_or_default(),
            physical_keyboard_language_tag, physical_keyboard_layout_type, icon_resource_id,
            locale, language_tag, mode, extra_value, null_strings: 0, auxiliary, overrides_implicitly_enabled,
            hash_code, subtype_id, ascii_capable, cached_locale: Mutex::new(None),
            cached_canonicalized_language_tag: Mutex::new(None), extra_value_cache: Mutex::new(None) }))
    }

    /// Original getExtraValueOf, after the synchronized map has actually been constructed.
    pub fn extra_value_of(&self, key: &str) -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        let key: Vec<_> = key.to_utf16_vec();
        self.extra_value_of_utf16(Some(&key))
    }
    /// The actual nullable UTF-16 String key, without lossy conversion or a client-side cache.
    pub fn extra_value_of_utf16(&self, key: Option<&[u16]>) -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        let _ = self.contains_extra_value_key_utf16(key)?;
        let cache = self.extra_value_cache.lock().unwrap_or_else(|error| error.into_inner());
        Ok(cache.as_ref().expect("original map initialized").iter()
            .find(|(name, _)| Some(name.as_slice()) == key).and_then(|(_, value)| value.clone()))
    }

    /// Original nullable getLocaleObject cache. Retained results refer to the same Locale;
    /// null is not memoized. This constructor never touches a Locale process default.
    pub fn locale_object(&self) -> Option<LocaleValue> {
        let mut cached = self.cached_locale.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(locale) = cached.as_ref() { return Some(locale.clone()); }
        let result = if !self.language_tag.is_empty() {
            Some(LocaleValue::for_language_tag(&self.language_tag))
        } else { subtype_locale_utils::construct_locale_from_string(&self.locale) };
        *cached = result.as_ref().cloned();
        result
    }

    /// Original physical-keyboard suitability guard, independent of layout hints.
    pub fn is_suitable_for_physical_keyboard_layout_mapping(&self) -> bool {
        self.hash_code != 0 && self.mode.iter().copied().eq("keyboard".encode_utf16())
            && !self.auxiliary
    }

    /// Original getPhysicalKeyboardHintLanguageTag().toLanguageTag() at its
    /// immediate platform consumer; empty stored text remains a null ULocale.
    #[cfg(target_os = "android")]
    pub fn physical_keyboard_hint_language_tag_string(&self)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        if self.physical_keyboard_language_tag.is_empty() { return Ok(None); }
        native_core_icu4j::native_icu_ulocale_owner::language_tag_round_trip(
            &self.physical_keyboard_language_tag, false).map(Some)
    }

    /// Original immutable layout-type hint, including an empty value.
    pub fn physical_keyboard_hint_layout_type(&self) -> &[u16] {
        &self.physical_keyboard_layout_type
    }

    /// Original volatile canonicalized-tag cache. The short Rust storage lock
    /// does not span Locale/ICU calls; concurrent evaluations may still coincide.
    #[cfg(target_os = "android")]
    pub fn canonicalized_language_tag(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        if let Some(value) = self.cached_canonicalized_language_tag.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() { return Ok(value.clone()); }
        let result = match self.locale_object() {
            None => Vec::new(),
            Some(locale) => {
                let tag = locale.language_tag_units_classified().map_err(|error| match error {
                    native_locale_client::FieldsError::Allocation => native_throwable_sdk::out_of_memory_failure(),
                    other => native_handler_runtime::CallbackFailure::new(other),
                })?;
                if tag.is_empty() { Vec::new() } else {
                    native_core_icu4j::native_icu_ulocale_owner::language_tag_round_trip(&tag, true)?
                }
            },
        };
        *self.cached_canonicalized_language_tag.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(result.clone());
        Ok(result)
    }

    /// Original synchronized getExtraValueHashMap/containsKey, including duplicate-key
    /// replacement and split("=") dropping trailing empties. Only real warnings are logged.
    pub fn contains_extra_value_key(&self, key: &str)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.contains_extra_value_key_utf16(Some(&key.to_utf16_vec()))
    }
    /// HashMap.containsKey accepts null; parsed extra-value keys themselves are nonnull.
    pub fn contains_extra_value_key_utf16(&self, key: Option<&[u16]>)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut cache = self.extra_value_cache.lock().unwrap_or_else(|error| error.into_inner());
        if cache.is_none() {
            if self.nullable_extra_value().is_none() {
                return Err(native_throwable_sdk::null_pointer_message(None));
            }
            let mut pairs = self.extra_value.split(|unit| *unit == u16::from(b','))
                .collect::<Vec<_>>();
            if !self.extra_value.is_empty() { while pairs.last().map_or(false, |pair| pair.is_empty()) { pairs.pop(); } }
            let mut map = Vec::<(Vec<u16>, Option<Vec<u16>>)>::new();
            for entry in pairs {
                let mut pair = entry.split(|unit| *unit == u16::from(b'='))
                    .collect::<Vec<_>>();
                if !entry.is_empty() { while pair.last().map_or(false, |value| value.is_empty()) { pair.pop(); } }
                let Some(key) = pair.first() else { continue; };
                let value = if pair.len() > 1 {
                    if pair.len() > 2 {
                        crate::native_log_output::warning_record(crate::native_log_output::SYSTEM,
                            "InputMethodSubtype", "ExtraValue has two or more '='s");
                    }
                    Some(pair[1].to_vec())
                } else { None };
                if let Some((_, previous)) = map.iter_mut().find(|(existing, _)| existing.as_slice() == *key) {
                    *previous = value;
                } else { map.push((key.to_vec(), value)); }
            }
            *cache = Some(map);
        }
        Ok(cache.as_ref().expect("assigned original extra-value map").iter()
            .any(|(existing, _)| Some(existing.as_slice()) == key))
    }
    /// Original String getLocale, used by equality and the duplicate warning.
    pub fn locale(&self) -> &[u16] { &self.locale }
    /// Original mode getter, used by the duplicate warning.
    pub fn mode(&self) -> &[u16] { &self.mode }
    /// Original auxiliary getter at the XML list-building point.
    pub fn is_auxiliary(&self) -> bool { self.auxiliary }
    /// Original stable subtype ID/hash; name/icon/hint are intentionally not in this hash.
    pub fn hash_code(&self) -> i32 { self.hash_code }
    /// Original immutable subtype values, without inventing locale/cache conversions.
    pub fn values(&self) -> SubtypeValues<'_> {
        SubtypeValues { name_resource_id: self.name_resource_id, name_override: &self.name_override,
            icon_resource_id: self.icon_resource_id, physical_keyboard_language_tag: &self.physical_keyboard_language_tag,
            physical_keyboard_layout_type: &self.physical_keyboard_layout_type, locale: &self.locale,
            language_tag: &self.language_tag, mode: &self.mode, extra_value: &self.extra_value,
            auxiliary: self.auxiliary, overrides_implicitly_enabled: self.overrides_implicitly_enabled,
            subtype_id: self.subtype_id, ascii_capable: self.ascii_capable }
    }
}

impl PartialEq for InputMethodSubtype {
    fn eq(&self, other: &Self) -> bool {
        if self.subtype_id != 0 || other.subtype_id != 0 { return self.hash_code == other.hash_code; }
        self.hash_code == other.hash_code && self.null_strings == other.null_strings && self.locale == other.locale
            && self.language_tag == other.language_tag && self.mode == other.mode
            && self.extra_value == other.extra_value && self.auxiliary == other.auxiliary
            && self.overrides_implicitly_enabled == other.overrides_implicitly_enabled
            && self.ascii_capable == other.ascii_capable
    }
}
impl Eq for InputMethodSubtype {}

/// Borrowed original fields; this view neither copies nor canonicalizes String values.
pub struct SubtypeValues<'a> {
    /// Original name resource ID.
    pub name_resource_id: i32,
    /// Original builder's name override, empty on this XML constructor.
    pub name_override: &'a [u16],
    /// Original icon resource ID.
    pub icon_resource_id: i32,
    /// Original normalized ULocale.toLanguageTag hint, empty when null.
    pub physical_keyboard_language_tag: &'a [u16],
    /// Original layout type, empty when its XML String is null.
    pub physical_keyboard_layout_type: &'a [u16],
    /// Original subtype locale.
    pub locale: &'a [u16],
    /// Original subtype language tag.
    pub language_tag: &'a [u16],
    /// Original subtype mode.
    pub mode: &'a [u16],
    /// Original free-form extra value.
    pub extra_value: &'a [u16],
    /// Original auxiliary flag.
    pub auxiliary: bool,
    /// Original implicit-enable override flag.
    pub overrides_implicitly_enabled: bool,
    /// Explicit subtype ID; zero selects the compatible computed hash.
    pub subtype_id: i32,
    /// Original ASCII-capable flag.
    pub ascii_capable: bool,
}
