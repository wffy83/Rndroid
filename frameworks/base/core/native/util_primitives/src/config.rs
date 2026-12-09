// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/Config.java
//   Copyright (C) 2006 The Android Open Source Project

//! frameworks/base/core/java/android/util/Config.java.
/// Original deprecated constant holder, with no references or GC dependencies.
pub struct Config;
impl Config {
    /// Original public hidden constructor.
    pub fn new() -> Self { Self }
    /// Original constant.
    pub const DEBUG: bool = false;
    /// Original constant.
    pub const RELEASE: bool = true;
    /// Original constant.
    pub const PROFILE: bool = false;
    /// Original constant.
    pub const LOGV: bool = false;
    /// Original constant.
    pub const LOGD: bool = true;
}
