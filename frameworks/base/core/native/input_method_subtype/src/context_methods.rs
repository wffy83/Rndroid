// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/InputMethodSubtype.java
// Copyright (C) 2010 The Android Open Source Project

//! InputMethodSubtype's original Context-dependent display-name methods.
//! Values and both caches remain on the same subtype object in the original value crate.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_input_method_subtype::InputMethodSubtype;
use native_locale_client::LocaleValue;
use std::sync::Arc;
#[cfg(target_os = "android")]
use native_core_oj::native_formatter_string_argument;

/// Original getDisplayName method on the same immutable subtype instance.
pub trait InputMethodSubtypeDisplayName {
    /// Reads the same Context/PM/resources in the original order, without a new subtype.
    fn display_name(&self, context: &crate::native_context_impl::NativeApplicationContext,
        package: &str, info: &crate::native_package_client::ApplicationResources)
        -> Result<Arc<Vec<u16>>, native_handler_runtime::CallbackFailure>;
}

impl InputMethodSubtypeDisplayName for InputMethodSubtype {
    /// Original Subtype.getDisplayName over the same Context, PM and ApplicationInfo.
    /// LocaleDisplayNames is always evaluated before String.format, even for a literal label.
    fn display_name(&self, context: &crate::native_context_impl::NativeApplicationContext,
        package: &str, info: &crate::native_package_client::ApplicationResources)
        -> Result<Arc<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        use native_icu_locale_display_names_client::Capitalization;
        if self.values().name_resource_id == 0 {
            return if self.values().name_override.is_empty() {
                locale_display_name(self, context, Capitalization::UiListOrMenu).map(Arc::new)
            } else { Ok(Arc::new(self.values().name_override.to_vec())) };
        }
        let pm = context.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let pm = pm.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        let name = pm.text_for_resolved_application(package, self.values().name_resource_id as u32, info)?;
        let Some(name) = name.filter(|name| !name.is_empty()) else { return Ok(Arc::new(Vec::new())); };
        let key = "UntranslatableReplacementStringInSubtypeName";
        let replacement = if self.contains_extra_value_key(key)? {
            self.extra_value_of(key)?.unwrap_or_default()
        } else {
            let capitalization = if name.as_slice() == [37, 115] { Capitalization::UiListOrMenu }
            else if name.starts_with(&[37, 115]) { Capitalization::BeginningOfSentence }
            else { Capitalization::MiddleOfSentence };
            locale_display_name(self, context, capitalization)?
        };
        match native_formatter_string_argument::format_single(&name, &replacement) {
            Ok(text) => Ok(Arc::new(text)),
            Err(native_formatter_string_argument::Error::Original(error)) => Err(error),
            Err(native_formatter_string_argument::Error::Illegal(error)) => {
                let mut message: Vec<u16> = "Found illegal format in subtype name(".to_utf16_vec();
                message.extend_from_slice(&name);
                message.extend("): ".encode_utf16());
                message.extend(error.to_string_utf16()?);
                native_log_println::println_buffer(crate::native_log_output::SYSTEM, 5,
                    &"InputMethodSubtype".to_utf16_vec(), &message);
                Ok(Arc::new(Vec::new()))
            }
        }
    }

}

fn locale_display_name(subtype: &InputMethodSubtype, context: &crate::native_context_impl::NativeApplicationContext,
        capitalization: native_icu_locale_display_names_client::Capitalization)
        -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        use native_handler_runtime::CallbackFailure;
        // Original getLocaleFromContext is evaluated before getLocaleObject. Its nullable
        // first getter and independent second getter are not collapsed into one snapshot.
        let display = match context.context_resources().map_err(resource_failure)? {
            None => None,
            Some(_) => {
                let resources = context.context_resources().map_err(resource_failure)?;
                let resources = resources.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
                let configuration = unsafe { crate::native_system_resources::reference_configuration(resources.borrowed_handle()) }
                    .map_err(resource_failure)?;
                configuration.locales.first_locale()
            }
        };
        let Some(locale) = subtype.locale_object() else { return Ok(Vec::new()); };
        let display = match display {
            Some(display) => display,
            None => LocaleValue::default_value().map_err(|mut error| {
                if let Some(failure) = error.take_original_failure() {
                    let readout = unsafe { failure.readout.cast::<native_throwable_print_abi::BorrowedException>()
                        .as_ref().copied() }.unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
                    unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                        error: native_thread_abi::Failure { payload: Box::into_raw(Box::new(DefaultLocaleFailure(failure))).cast(),
                            destroy: Some(release_default_failure), describe: Some(describe_default_failure) },
                        thread_death: readout.operations.thread_death, print_stack: Some(print_default_failure), readout,
                    }) }
                } else { CallbackFailure::new(error) }
            })?,
        };
        native_icu_locale_display_names_client::LocaleDisplayNames::get_instance(&display, capitalization)?
            .locale_display_name(&locale)
    }


struct DefaultLocaleFailure(native_block_guard_abi::Failure);
// API: M:android.view.inputmethod.InputMethodSubtype#getDisplayName(android.content.Context,String,android.content.pm.ApplicationInfo)
unsafe extern "C" fn release_default_failure(value: *mut std::ffi::c_void) {
    let mut value = Box::from_raw(value.cast::<DefaultLocaleFailure>());
    if let Some(release) = value.0.destroy.take() { release(value.0.payload); }
}
// API: M:android.view.inputmethod.InputMethodSubtype#getDisplayName(android.content.Context,String,android.content.pm.ApplicationInfo)
unsafe extern "C" fn describe_default_failure(value: *const std::ffi::c_void,
    context: *mut std::ffi::c_void, receive: native_thread_abi::Text) {
    let failure = &(*value.cast::<DefaultLocaleFailure>()).0;
    if let Some(describe) = failure.describe { describe(failure.payload, context, receive); }
}
// API: M:android.view.inputmethod.InputMethodSubtype#getDisplayName(android.content.Context,String,android.content.pm.ApplicationInfo)
unsafe extern "C" fn print_default_failure(value: *const std::ffi::c_void,
    target: *const native_throwable_print_abi::PrintStreamOrWriter) -> native_thread_abi::OutputResult {
    let failure = &(*value.cast::<DefaultLocaleFailure>()).0;
    let readout = failure.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied()
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    match readout.operations.print_stack {
        Some(print) if !readout.context.is_null() => print(readout.context, target),
        _ => native_thread_abi::OutputResult::FormatCode(native_throwable_print_abi::FormatCode::UnsupportedReadout),
    }
}

fn resource_failure(mut error: native_system_resources_client::ResourceReadError)
    -> native_handler_runtime::CallbackFailure {
    if let Some(original) = error.original.take() {
        native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original))
    } else { native_handler_runtime::CallbackFailure::new(error) }
}
