// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! KLM's original getKeyboardLayoutOverlay, with the same Resource stream and Reader.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use super::{KeyboardLayoutManager, InputManagerService, CallbackFailure, backlight_callback_error, KEYBOARD_LAYOUT_TAG};
use native_framework::native_framework_input_device::InputDeviceIdentifier;
use native_framework::native_system_resources_client::Resources;
use native_core_oj::native_input_stream_reader::{InputStreamReader, Reader};

pub(in crate::native_input_configuration) struct KeyboardOverlay {
    pub descriptor: String,
    pub contents: Option<Vec<u16>>,
}

fn suppress(primary: CallbackFailure, secondary: CallbackFailure) -> CallbackFailure {
    let unavailable = || CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        "Reader close suppression lacks an original Throwable readout"));
    let Some(readout) = native_throwable_sdk::borrowed_readout(&primary) else { return unavailable(); };
    let Some(cause) = native_throwable_sdk::retained_cause(&secondary) else { return unavailable(); };
    match unsafe { native_throwable_sdk::add_suppressed(readout, cause) } {
        Ok(()) => primary, Err(error) => error,
    }
}

impl KeyboardLayoutManager {
    fn keyboard_overlay(&self, identifier: &InputDeviceIdentifier)
        -> Result<Option<KeyboardOverlay>, CallbackFailure> {
        let selected = if self.use_new_settings_ui()? {
            let _lock = self.ime_info_lock.enter();
            let ime = self.current_ime_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            self.layout_for_identifier(identifier, ime.as_ref())?
        } else {
            // Original legacy getter performs its feature/key reads before mDataStore.
            if self.use_new_settings_ui()? {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                    KEYBOARD_LAYOUT_TAG, "getCurrentKeyboardLayoutForInputDevice API not supported");
                None
            } else {
                let key = self.layout_descriptor(identifier)?;
                let mut store = self.data_store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut layout = store.get_current_keyboard_layout(&key).map_err(backlight_callback_error)?;
                let descriptor = String::from_utf16(identifier.descriptor()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?).map_err(CallbackFailure::new)?;
                if layout.is_none() && key != descriptor {
                    layout = store.get_current_keyboard_layout(&descriptor).map_err(backlight_callback_error)?;
                }
                layout
            }
        };
        let Some(descriptor) = selected else { return Ok(None); };
        let mut result: Option<KeyboardOverlay> = None;
        let package = self.current_package_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        super::super::keyboard_layout_scan::visit_layout(&self.context, package.as_deref(), &descriptor,
            |resources, id, layout| {
                let read = (|| -> Result<(), CallbackFailure> {
                    let stream = Resources::from_package(resources.clone()).open_raw_resource(id as u32)?;
                    let input = unsafe { native_framework::native_system_resources::borrowed_asset_input_stream(stream.as_reference()) }?;
                    // Same retained Resource Asset, privately read and closed here;
                    // it has no MemoryFile mapping/unmap or shared IO-array dependency.
                    let mut reader = unsafe { InputStreamReader::new(input) }?;
                    // Store only result[0]. If a descriptor appears twice and the
                    // later read fails, Java retains the preceding result[1].
                    if let Some(previous) = result.as_mut() { previous.descriptor = layout.descriptor().to_owned(); }
                    else { result = Some(KeyboardOverlay { descriptor: layout.descriptor().to_owned(), contents: None }); }
                    let body = native_core_libart::native_streams::read_fully(&mut reader).map(|contents| {
                        result.as_mut().expect("same result array").contents = Some(contents);
                    });
                    // readFully closes in finally; this is the outer try-with-resources
                    // close, including its original suppression when both calls fail.
                    match (body, reader.close()) {
                        (Ok(()), close) => close,
                        (Err(primary), Ok(())) => Err(primary),
                        (Err(primary), Err(secondary)) => Err(suppress(primary, secondary)),
                    }
                })();
                match read {
                    Err(error) if matches!(native_throwable_sdk::catch_membership(&error),
                        Some(native_throwable_sdk::CatchMembership::IOException
                            | native_throwable_sdk::CatchMembership::ResourcesNotFound)) => Ok(()),
                    Err(error) => Err(error.into()),
                    Ok(()) => Ok(()),
                }
            })?;
        if result.is_none() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                KEYBOARD_LAYOUT_TAG, &format!("Could not get keyboard layout with descriptor '{descriptor}'."));
        }
        Ok(result)
    }
}
impl InputManagerService {
    pub(in crate::native_input_configuration) fn keyboard_layout_overlay(&self, identifier: &InputDeviceIdentifier)
        -> Result<Option<KeyboardOverlay>, CallbackFailure> {
        if !self.is_system_ready() { return Ok(None); }
        self.keyboard_layouts.keyboard_overlay(identifier)
    }
}
