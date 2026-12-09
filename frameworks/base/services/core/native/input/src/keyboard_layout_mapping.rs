// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! KeyboardLayoutManager's device/IME/PDS/cache selection, in the original owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{KeyboardLayoutManager, KeyboardImeInfo, CallbackFailure, backlight_callback_error};
use native_framework::native_framework_input_device::{InputDevice, InputDeviceIdentifier};
use native_framework::native_keyboard_layout::KeyboardLayout;
use native_locale_client::{FieldsError, LocaleValue};
use std::sync::Arc;

fn locale_failure(error: FieldsError) -> CallbackFailure {
    match error {
        FieldsError::Allocation => native_throwable_sdk::out_of_memory_failure(),
        other => CallbackFailure::new(other),
    }
}
fn string(value: &[u16]) -> Result<String, CallbackFailure> {
    String::from_utf16(value).map_err(CallbackFailure::new)
}

impl KeyboardLayoutManager {
    pub(super) fn legacy_default_layout(&self, device: &InputDevice)
        -> Result<Option<String>, CallbackFailure> {
        let resources = self.context.context_resources().map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let locale = resources.configuration()?.locales()?.get(0)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let language = locale.language().map_err(locale_failure)?;
        if language.is_empty() { return Ok(None); }
        let country = locale.country().map_err(locale_failure)?;
        let variant = locale.variant().map_err(locale_failure)?;
        let mut layouts = Vec::new();
        let package = self.current_package_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        super::super::keyboard_layout_scan::visit_all_layouts(&self.context, package.as_deref(), |_, _, layout| {
            if layout.vendor_id() != device.vendor_id() || layout.product_id() != device.product_id() { return Ok(()); }
            for index in 0..layout.locales().len() {
                let Some(candidate) = layout.locales().get(index as i32) else { continue; };
                let candidate_country = candidate.country().map_err(locale_failure)?;
                if candidate.language().map_err(locale_failure)? == language &&
                    (country.is_empty() || candidate_country.is_empty() || country == candidate_country) {
                    layouts.push(layout);
                    break;
                }
            }
            Ok(())
        })?;
        layouts.sort_by(KeyboardLayout::compare_to);
        // Original second/third passes test country/variant on all locales of
        // an admitted layout, not only the locale which admitted the layout.
        for exact_variant in [true, false] {
            for layout in &layouts {
                for index in 0..layout.locales().len() {
                    if let Some(candidate) = layout.locales().get(index as i32) {
                        if candidate.country().map_err(locale_failure)? == country &&
                            (!exact_variant || candidate.variant().map_err(locale_failure)? == variant) {
                            return Ok(Some(layout.descriptor().to_owned()));
                        }
                    }
                }
            }
        }
        Ok(layouts.first().map(|layout| layout.descriptor().to_owned()))
    }

    fn device_by_identifier(&self, identifier: &InputDeviceIdentifier)
        -> Result<Option<Arc<InputDevice>>, CallbackFailure> {
        self.context.input_manager().map_err(backlight_callback_error)?
            .input_device_by_descriptor(identifier.descriptor())
    }

    pub(super) fn layout_descriptor(&self, identifier: &InputDeviceIdentifier)
        -> Result<String, CallbackFailure> {
        let descriptor = identifier.descriptor().ok_or_else(|| native_throwable_sdk::null_pointer_message(
            Some(&"descriptor must not be null".to_utf16_vec())))?;
        if identifier.vendor_id() == 0 && identifier.product_id() == 0 { return string(descriptor); }
        let mut key = format!("vendor:{},product:{}", identifier.vendor_id(), identifier.product_id());
        if self.use_new_settings_ui()? {
            let device = self.device_by_identifier(identifier)?.ok_or_else(|| native_throwable_sdk::null_pointer_message(
                Some(&"Input device must not be null".to_utf16_vec())))?;
            if let Some(tag) = device.keyboard_language_tag().filter(|value| !value.is_empty()) {
                key.push_str(",languageTag:"); key.push_str(&string(&tag)?);
            }
            if let Some(layout) = device.keyboard_layout_type().filter(|value| !value.is_empty()) {
                key.push_str(",layoutType:"); key.push_str(&string(&layout)?);
            }
        }
        Ok(key)
    }

    fn layout_key(&self, identifier: &InputDeviceIdentifier, ime: Option<&KeyboardImeInfo>)
        -> Result<String, CallbackFailure> {
        let descriptor = self.layout_descriptor(identifier)?;
        Ok(match ime {
            None => descriptor,
            Some(ime) => format!("layoutDescriptor:{descriptor},userId:{},subtypeHandle:{}",
                ime.user_id, string(ime.subtype_handle.string_handle())?),
        })
    }

    pub(super) fn layout_for_identifier(&self, identifier: &InputDeviceIdentifier, ime: Option<&KeyboardImeInfo>)
        -> Result<Option<String>, CallbackFailure> {
        let device = self.device_by_identifier(identifier)?;
        let Some(device) = device.filter(|device| !device.is_virtual() && device.is_full_keyboard()) else {
            return Ok(None);
        };
        let key = self.layout_key(identifier, ime)?;
        let selected = {
            let mut store = self.data_store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            store.get_keyboard_layout(&self.layout_descriptor(identifier)?, &key)
                .map_err(backlight_callback_error)?
        };
        if selected.is_some() { return Ok(selected); }
        let mut cache = self.keyboard_layout_cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(selected) = cache.get(&key) { return Ok(selected.clone()); }
        // The original cache monitor spans candidate visitation/default selection.
        // A computed null is cached as null, rather than treated as a missing key.
        let candidates = self.layout_candidates(identifier, ime)?;
        let selected = default_layout(&device, ime, &candidates)?;
        cache.insert(key, selected.clone());
        Ok(selected)
    }

    fn layout_candidates(&self, identifier: &InputDeviceIdentifier, ime: Option<&KeyboardImeInfo>)
        -> Result<Vec<KeyboardLayout>, CallbackFailure> {
        let key = self.layout_key(identifier, ime)?;
        let selected = {
            let mut store = self.data_store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            store.get_keyboard_layout(&self.layout_descriptor(identifier)?, &key)
                .map_err(backlight_callback_error)?
        };
        let tag = subtype_language_tag(ime)?;
        let mut candidates = Vec::new();
        let mut device_specific = false;
        let package = self.current_package_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        super::super::keyboard_layout_scan::visit_all_layouts(&self.context, package.as_deref(), |_, _, layout| {
            let include = if layout.vendor_id() == identifier.vendor_id() && layout.product_id() == identifier.product_id() {
                if !device_specific { device_specific = true; candidates.clear(); }
                true
            } else if layout.vendor_id() == -1 && layout.product_id() == -1 && !device_specific
                && compatible(&layout, &tag)? {
                true
            } else { selected.as_deref() == Some(layout.descriptor()) };
            if include {
                candidates.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                candidates.push(layout);
            }
            Ok(())
        })?;
        candidates.sort_by(KeyboardLayout::compare_to);
        Ok(candidates)
    }
}

fn subtype_language_tag(ime: Option<&KeyboardImeInfo>) -> Result<Vec<u16>, CallbackFailure> {
    let Some(subtype) = ime.and_then(|ime| ime.subtype.as_ref()) else { return Ok(Vec::new()); };
    match subtype.physical_keyboard_hint_language_tag_string()? {
        Some(tag) => Ok(tag),
        None => subtype.canonicalized_language_tag(),
    }
}

fn scripts(locale: &LocaleValue) -> Result<Vec<i32>, CallbackFailure> {
    let explicit = locale.script().map_err(locale_failure)?;
    if !explicit.is_empty() {
        let code = native_core_icu4j::native_icu_uscript::get_code_from_name(
            &explicit.to_utf16_vec())?;
        if code != -1 { return Ok(vec![code]); }
    }
    Ok(native_core_icu4j::native_icu_uscript::get_code(locale)?.unwrap_or_default())
}

fn compatible(layout: &KeyboardLayout, tag: &[u16]) -> Result<bool, CallbackFailure> {
    if layout.locales().is_empty() || tag.is_empty() { return Ok(true); }
    let expected = scripts(&LocaleValue::for_language_tag(tag))?;
    if expected.is_empty() { return Ok(true); }
    for index in 0..layout.locales().len() {
        if let Some(locale) = layout.locales().get(index as i32) {
            if scripts(&locale)?.iter().any(|code| expected.contains(code)) { return Ok(true); }
        }
    }
    Ok(false)
}

fn default_layout(device: &InputDevice, ime: Option<&KeyboardImeInfo>, layouts: &[KeyboardLayout])
    -> Result<Option<String>, CallbackFailure> {
    // layout_candidates has already applied the original stable Comparable sort.
    for layout in layouts {
        if layout.vendor_id() == device.vendor_id() && layout.product_id() == device.product_id() {
            return Ok(Some(layout.descriptor().to_owned()));
        }
    }
    if let Some(tag) = device.keyboard_language_tag() {
        if let Some(layout) = matching(layouts, &tag, device.keyboard_layout_type().as_deref())? {
            return Ok(Some(layout));
        }
    }
    let Some(subtype) = ime.and_then(|ime| ime.subtype.as_ref()) else { return Ok(None); };
    matching(layouts, &subtype_language_tag(ime)?, Some(subtype.physical_keyboard_hint_layout_type()))
}

fn matching(layouts: &[KeyboardLayout], tag: &[u16], layout_type: Option<&[u16]>)
    -> Result<Option<String>, CallbackFailure> {
    let layout_type = layout_type.map(string).transpose()?.filter(|value| KeyboardLayout::is_layout_type_valid(value))
        .unwrap_or_else(|| "undefined".to_owned());
    let matching_type = matching_language(layouts.iter().filter(|layout| layout.layout_type() == layout_type), tag)?;
    if matching_type.is_some() { return Ok(matching_type); }
    matching_language(layouts.iter(), tag)
}

fn matching_language<'a>(layouts: impl Iterator<Item = &'a KeyboardLayout>, tag: &[u16])
    -> Result<Option<String>, CallbackFailure> {
    let locale = LocaleValue::for_language_tag(tag);
    let language = locale.language().map_err(locale_failure)?;
    let country = locale.country().map_err(locale_failure)?;
    let variant = locale.variant().map_err(locale_failure)?;
    let mut matching_language = None;
    let mut matching_country = None;
    for layout in layouts {
        for index in 0..layout.locales().len() {
            let Some(candidate) = layout.locales().get(index as i32) else { continue; };
            if candidate.language().map_err(locale_failure)? == language {
                if matching_language.is_none() { matching_language = Some(layout.descriptor().to_owned()); }
                if candidate.country().map_err(locale_failure)? == country {
                    if matching_country.is_none() { matching_country = Some(layout.descriptor().to_owned()); }
                    if candidate.variant().map_err(locale_failure)? == variant {
                        return Ok(Some(layout.descriptor().to_owned()));
                    }
                }
            }
        }
    }
    Ok(matching_country.or(matching_language))
}
