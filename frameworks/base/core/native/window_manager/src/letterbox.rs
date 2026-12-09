// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original pair of IWindowManager queries used by LetterboxBackgroundProvider.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use super::{DESCRIPTOR, LocalWindowManager, Service, retain};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

impl Service {
    fn query_letterbox_background(&self, multi_colored: bool) -> Result<i32, CallbackFailure> {
        if let Some(local) = &self.local {
            let table = unsafe { local.table::<LocalWindowManager>() };
            return if multi_colored {
                unsafe { (table.letterbox_background_is_multi_colored)(local.context()) }.map(i32::from)
            } else {
                unsafe { (table.letterbox_background_color)(local.context()) }
            };
        }
        let descriptor = DESCRIPTOR.encode_utf16().collect::<Vec<_>>();
        let code = if multi_colored { 139 } else { 138 };
        let transaction = native_binder_failure_sdk::transact_with_descriptor(
            &self.binder, &descriptor, code, 0, true, |_| Ok(()),
        ).map_err(|failure| failure.failure)?;
        let parcel = transaction.parcel.expect("synchronous IWindowManager letterbox reply");
        let reply = parcel.borrowed_ref();
        native_binder_failure_sdk::read_exception(reply).map_err(|failure| failure.failure)?;
        Ok(native_binder_death::proxy::read_int(reply))
    }
}

unsafe fn service(reference: *const Reference) -> Result<Arc<Service>, CallbackFailure> {
    let reference = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !reference.has_class(native_application_abi::ReferenceClass::WINDOW_MANAGER_SERVICE) {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "IWindowManager reference has another issuer",
        )));
    }
    retain(reference.as_ptr());
    Ok(Arc::from_raw(reference.as_ptr().cast()))
}

/// Reads the color from the original WMS registration.
/// # Safety
/// The Framework service reference and output remain live for the synchronous query.
// API: M:android.view.IWindowManager#getLetterboxBackgroundColorInArgb()
#[no_mangle]
pub unsafe extern "C" fn native_wm_sdk_letterbox_background_color(
    reference: *const Reference, output: *mut i32,
) -> *mut c_void {
    service(reference).and_then(|service| service.query_letterbox_background(false))
        .map(|color| output.write(color)).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Reads whether the original WMS background is multi-colored.
/// # Safety
/// The Framework service reference and output remain live for the synchronous query.
// API: M:android.view.IWindowManager#isLetterboxBackgroundMultiColored()
#[no_mangle]
pub unsafe extern "C" fn native_wm_sdk_letterbox_background_is_multi_colored(
    reference: *const Reference, output: *mut bool,
) -> *mut c_void {
    service(reference).and_then(|service| service.query_letterbox_background(true))
        .map(|classified| output.write(classified != 0)).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
