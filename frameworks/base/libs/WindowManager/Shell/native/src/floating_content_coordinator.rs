// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/FloatingContentCoordinator.kt
// Copyright (C) 2020 The Android Open Source Project

//! Original FloatingContentCoordinator empty constructor. Its bounds remain Shell-local.
use native_handler_runtime::CallbackFailure;
use std::{collections::HashMap, sync::{atomic::AtomicBool, Arc}};

/// Same original singleton coordinator supplied to PiP and Bubbles by their WM component.
/// No content/Rect callback or conflict resolution is evaluated by its constructor.
pub struct FloatingContentCoordinator {
    _all_content_bounds: HashMap<usize, [i32; 4]>,
    _currently_resolving_conflicts: AtomicBool,
}
impl FloatingContentCoordinator {
    /// Original HashMap field initializer then Boolean=false, with no content replay.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        let all_content_bounds = HashMap::new();
        Ok(Arc::new(Self { _all_content_bounds: all_content_bounds,
            _currently_resolving_conflicts: AtomicBool::new(false) }))
    }
}
