// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/desktopmode/DesktopModeStatus.java
// Copyright (C) 2022 The Android Open Source Project

//! Original DesktopModeStatus declaring-class fields within the loaded Shell cohort.
//! Its initializer reads all four actual properties before any field is returned.
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::sync::Arc;
struct Flags { supported: bool, proto2: bool, veiled_resize: bool, display_change: bool }
/// The same original declaring class, supplied by the real WM component, not global APP state.
pub struct ClassFields { fields: OnceCell<Flags> }
impl ClassFields {
    /// Allocates only the original unevaluated class fields.
    pub fn new() -> Arc<Self> { Arc::new(Self { fields: OnceCell::new() }) }
    fn initialized(&self) -> Result<&Flags, CallbackFailure> {
        self.fields.get_or_try_init(|| {
            let supported = native_system_properties_read_sdk::get_boolean("persist.wm.debug.desktop_mode", false)?;
            let proto2 = native_system_properties_read_sdk::get_boolean("persist.wm.debug.desktop_mode_2", false)?;
            let veiled_resize = native_system_properties_read_sdk::get_boolean("persist.wm.debug.desktop_veiled_resizing", true)?;
            let display_change = native_system_properties_read_sdk::get_boolean("persist.wm.debug.desktop_change_display", false)?;
            Ok(Flags { supported, proto2, veiled_resize, display_change })
        })
    }
    /// Original isProto1Enabled, from the same completed initializer.
    pub fn is_proto1_enabled(&self) -> Result<bool, CallbackFailure> { Ok(self.initialized()?.supported) }
    /// Original isProto2Enabled, not inferred from another feature/config flag.
    pub fn is_proto2_enabled(&self) -> Result<bool, CallbackFailure> { Ok(self.initialized()?.proto2) }
    /// Original isAnyEnabled; it does not query the isActive Settings value.
    pub fn is_any_enabled(&self) -> Result<bool, CallbackFailure> {
        Ok(self.is_proto1_enabled()? || self.is_proto2_enabled()?)
    }
    /// Original veiled resize field.
    pub fn is_veiled_resize_enabled(&self) -> Result<bool, CallbackFailure> { Ok(self.initialized()?.veiled_resize) }
    /// Original display-change field, from this same declaring class.
    pub fn is_display_change_enabled(&self) -> Result<bool, CallbackFailure> { Ok(self.initialized()?.display_change) }
}
