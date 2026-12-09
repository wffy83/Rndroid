// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/DockStateReader.java
// Copyright (C) 2022 The Android Open Source Project

//! Original eager DockStateReader fields; its sticky query belongs to a reached layout.
use native_application_client::InwardApplicationContext;
/// Same Context assignment; the immutable ACTION_DOCK_EVENT filter has no external registration.
pub struct DockStateReader {
    _context: InwardApplicationContext,
}
impl DockStateReader {
    /// Original constructor has no receiver registration, service lookup or sticky query.
    pub fn new(context: InwardApplicationContext) -> std::sync::Arc<Self> {
        std::sync::Arc::new(Self { _context: context })
    }
}
