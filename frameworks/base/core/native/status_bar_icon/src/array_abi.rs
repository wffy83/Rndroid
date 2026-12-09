// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Immediate original AppearanceRegion/LetterboxDetails field results.
use native_application_abi::Reference;

#[repr(C)]
pub struct RegionFields {
    pub appearance: i32,
    pub bounds: Reference,
}
#[repr(C)]
pub struct LetterboxFields {
    pub appearance: i32,
    pub inner: Reference,
    pub full: Reference,
}
