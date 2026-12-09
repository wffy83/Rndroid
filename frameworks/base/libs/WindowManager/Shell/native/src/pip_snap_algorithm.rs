// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/pip/PipSnapAlgorithm.java
// Copyright (C) 2020 The Android Open Source Project

//! Original PipSnapAlgorithm constructor has no state, registration or resource lookup.
/// Same original constructor object; positive snap calculations belong to their reached callers.
pub struct PipSnapAlgorithm;
impl PipSnapAlgorithm {
    /// Original empty constructor only, evaluated by the actual PiP provider.
    pub fn new() -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self)
    }
}
