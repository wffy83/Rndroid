// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Process-shared `CrossWindowBlurListeners.CROSS_WINDOW_BLUR_SUPPORTED` initializer.

#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use crate::native_binder_death::proxy;
use binder::{binder_impl::{FIRST_CALL_TRANSACTION, FLAG_ONEWAY}, SpIBinder};
use native_utf16::EncodeUtf16 as _;
use once_cell::sync::Lazy;

// Java initializes this final field when CrossWindowBlurListeners is first used, not at
// process startup. The shared DSO prevents each linked client from reading a separate copy.
static SUPPORTED: Lazy<bool> = Lazy::new(|| {
    native_system_properties::get_boolean("ro.surface_flinger.supports_background_blur", false)
        .expect("fixed SurfaceFlinger blur property name cannot fail preflight")
});

/// Returns the single initialized Framework class-field value for this process.
pub fn cross_window_blur_supported() -> bool { *SUPPORTED }

/// SDK read of the same process-wide CrossWindowBlurListeners capability.
#[no_mangle]
pub extern "C" fn native_cross_window_blur_supported() -> bool {
    cross_window_blur_supported()
}

/// Delivers the original one-way ICrossWindowBlurEnabledListener callback.
/// WMS handles a remote transport failure at the original broadcast boundary.
pub fn notify_enabled(listener: &SpIBinder, enabled: bool) -> binder::Result<()> {
    let descriptor = "android.view.ICrossWindowBlurEnabledListener".to_utf16_vec();
    proxy::transact_with_descriptor(
        listener,
        &descriptor,
        FIRST_CALL_TRANSACTION,
        FLAG_ONEWAY,
        false,
        |mut data| data.write(&enabled),
    )?;
    Ok(())
}
#[path = "listeners.rs"]
pub(crate) mod listeners;

