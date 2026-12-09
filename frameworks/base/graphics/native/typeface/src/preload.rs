// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Typeface.java
// Copyright (C) 2006 The Android Open Source Project

//! Typeface's original static cache warmup using the installed fonts and boot locale.

use native_core_icu4j::native_icu_ulocale_owner::{
    likely_script_for_language_tag, likely_script_for_locale,
};
use native_file_path_client::{FilePath, OperationError};
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_char;

extern "C" {
    // ABI-INTEROP: Typeface_warmUpCache
    fn native_hwui_typeface_warm_up_font_file(path: *const c_char);
    // ABI-INTEROP: Typeface_registerLocaleList
    fn native_hwui_typeface_register_locale_list(tags: *const c_char);
}

fn modified_utf8(units: &[u16]) -> Vec<u8> {
    let mut bytes = vec![0; crate::native_modified_utf8::count_bytes(units) + 1];
    let capacity = bytes.len() - 1;
    crate::native_modified_utf8::encode_into(units, &mut bytes[..capacity]);
    bytes
}

fn preload_font_file(file: &FilePath) -> Result<(), CallbackFailure> {
    if file.exists().map_err(|error| CallbackFailure::new(OperationError::from(error)))? {
        let absolute = file.absolute_file()
            .map_err(|error| CallbackFailure::new(OperationError::from(error)))?;
        let path = modified_utf8(absolute.as_utf16());
        // The original native cache retains its mapping under its own lock.
        unsafe { native_hwui_typeface_warm_up_font_file(path.as_ptr().cast()) };
    }
    Ok(())
}

pub(crate) fn preload_system_fonts() -> Result<(), CallbackFailure> {
    for path in ["/system/fonts/Roboto-Regular.ttf", "/system/fonts/RobotoStatic-Regular.ttf"] {
        let file = FilePath::new(Some(&path.to_utf16_vec()))
            .map_err(|error| CallbackFailure::new(OperationError::from(error)))?;
        preload_font_file(&file)?;
    }
    let locale = crate::native_system_properties_read_sdk::get_with_default_utf16(
        Some(&"persist.sys.locale".to_utf16_vec()), Some(&"en-US".to_utf16_vec()),
    )?;
    let boot_script = likely_script_for_language_tag(&locale)
        .map_err(|error| error.into_callback_failure())?;
    let config = crate::native_system_fonts::preinstalled_configuration()?;
    for family in &config.families {
        if !family.locales.is_empty() {
            let tags = modified_utf8(&family.locales.to_language_tags()?);
            unsafe { native_hwui_typeface_register_locale_list(tags.as_ptr().cast()) };
        }
        for index in 0..family.locales.len() {
            let locale = family.locales.get(index as i32)
                .expect("index in the original immutable LocaleList");
            let script = likely_script_for_locale(&locale)
                .map_err(|error| error.into_callback_failure())?;
            if script == boot_script {
                for font in &family.fonts {
                    preload_font_file(&font.file)?;
                }
                break;
            }
        }
    }
    Ok(())
}
