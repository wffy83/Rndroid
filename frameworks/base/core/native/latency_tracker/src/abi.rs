// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Borrowed byte views used only during one synchronous LatencyTracker update call.

#[repr(C)]
/// A borrowed UTF-8 string passed during one synchronous tracker update.
pub struct View {
    /// Address of the borrowed UTF-8 bytes.
    pub data: *const u8,
    /// Number of borrowed UTF-8 bytes.
    pub len: usize,
}

#[allow(dead_code)] // One method is consumed by each side of this shared C ABI.
impl View {
    /// Borrows a Rust string for the duration of the synchronous C ABI call.
    pub fn of(value: &str) -> Self {
        Self {
            data: value.as_ptr(),
            len: value.len(),
        }
    }

    /// # Safety
    /// The caller must keep this UTF-8 view live for the whole C call.
    pub unsafe fn text<'a>(&self) -> &'a str {
        std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.data, self.len))
    }
}

#[repr(C)]
/// One nullable DeviceConfig property in the tracker update call.
pub struct Property {
    /// Property name.
    pub key: View,
    /// Property value; ignored when `has_value` is false.
    pub value: View,
    /// Whether this property has a non-null value.
    pub has_value: bool,
}
