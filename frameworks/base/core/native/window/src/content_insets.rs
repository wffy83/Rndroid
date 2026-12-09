// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Window.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Window.OnContentApplyWindowInsetsListener and its Pair result.
//! This same-owner internal leaf avoids a View -> full Window -> View graph
//! cycle. The view facet lends the actual original View, not a flags snapshot.
use crate::native_graphics_insets::Insets;
use native_handler_runtime::CallbackFailure;
use crate::native_window_insets::WindowInsets;
use std::sync::Arc;

/// Same View argument read by the selected PhoneWindow default listener.
/// Its implementation retains that View's full allocation/component/image;
/// retaining a reference does not authorize main-owner operations on another thread.
pub trait ContentInsetsView: Send + Sync {
    /// # Safety
    /// Call on the actual View/main owner with its complete allocation retained.
    unsafe fn window_system_ui_visibility(&self) -> Result<i32, CallbackFailure>;
}
/// Same original Pair<Insets,WindowInsets>, preserving annotation-only nullable
/// fields/return until their real consumer dereferences them.
pub struct ContentInsetsResult {
    /// Original Pair.first, consumed as the content inset rectangle.
    pub first: Option<Arc<Insets>>,
    /// Original Pair.second, returned to the View's insets dispatch.
    pub second: Option<Arc<WindowInsets>>,
}
/// Original Window listener, synchronously called with the same View and insets.
pub trait OnContentApplyWindowInsetsListener: Send + Sync {
    /// # Safety
    /// Actual View, original synchronous main owner and callback code/image stay
    /// rooted through this call and any escaping reference's final release.
    unsafe fn on_content_apply_window_insets(&self, view: Option<Arc<dyn ContentInsetsView>>,
        insets: Option<Arc<WindowInsets>>) -> Result<Option<Arc<ContentInsetsResult>>, CallbackFailure>;
}
