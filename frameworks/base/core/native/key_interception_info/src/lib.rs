// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original com.android.internal.policy.KeyInterceptionInfo immutable snapshot.
use std::sync::Arc;
/// The same framework value passed between WindowState and WindowManagerInternal.
pub struct KeyInterceptionInfo {
    /// Original final LayoutParams.type.
    pub layout_params_type: i32,
    /// Original final LayoutParams.privateFlags.
    pub layout_params_private_flags: i32,
    /// Original nullable immutable title String. Its strong reference preserves
    /// the actual String identity used by WindowState's subsequent cache check.
    pub window_title: Option<Arc<[u16]>>,
}
impl KeyInterceptionInfo {
    /// Original constructor performs only the three assignments, in declaration order.
    pub fn new(window_type: i32, private_flags: i32, title: Option<Arc<[u16]>>) -> Self {
        Self { layout_params_type: window_type, layout_params_private_flags: private_flags,
            window_title: title }
    }
}
