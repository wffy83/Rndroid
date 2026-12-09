// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/pip/PipUiEventLogger.java
// Copyright (C) 2020 The Android Open Source Project

//! Original PipUiEventLogger constructor and initial nullable package state.
use native_context_sdk::PackageManager;
use native_ui_event_logger_sdk::UiEventLogger;
use std::sync::{Arc, Mutex};
struct Fields { _package_name: Option<Vec<u16>>, _package_uid: i32 }
/// Same original helper; the shared Framework logger and PackageManager are retained inputs.
pub struct PipUiEventLogger {
    _logger: UiEventLogger,
    _package_manager: PackageManager,
    _fields: Mutex<Fields>,
}
impl PipUiEventLogger {
    /// Original implicit field initialization followed by the two constructor assignments.
    /// It does not perform PackageManager UID lookup or write a stats event.
    pub fn new(logger: UiEventLogger, package_manager: PackageManager) -> Arc<Self> {
        Arc::new(Self { _logger: logger, _package_manager: package_manager,
            _fields: Mutex::new(Fields { _package_name: None, _package_uid: -1 }) })
    }
}
