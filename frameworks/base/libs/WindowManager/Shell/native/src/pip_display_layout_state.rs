// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/pip/PipDisplayLayoutState.java
// Copyright (C) 2023 The Android Open Source Project

//! Original PipDisplayLayoutState owns one mutable DisplayLayout, not a Display authority.
use crate::display_layout::DisplayLayout;
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::sync::{
    atomic::{AtomicI32, Ordering},
    Arc,
};
/// Same original context/display-id/layout fields; construction does not query a Display.
pub struct PipDisplayLayoutState {
    _context: InwardApplicationContext,
    display_id: AtomicI32,
    layout: Arc<DisplayLayout>,
}
impl PipDisplayLayoutState {
    /// Context assignment followed by the original empty DisplayLayout constructor.
    pub fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self {
            _context: context,
            display_id: AtomicI32::new(0),
            layout: Arc::new(DisplayLayout::new_empty()?),
        }))
    }
    /// Mutates the SAME original layout, including its own mutable InsetsState.
    pub fn set_display_layout(&self, layout: &DisplayLayout) -> Result<(), CallbackFailure> {
        self.layout.set_from(layout)
    }
    /// Original getter returns a fresh copy, not the live internal layout.
    pub fn display_layout(&self) -> Result<DisplayLayout, CallbackFailure> {
        DisplayLayout::copy_of(&self.layout)
    }
    /// Original new Rect(0,0,width,height), used only as its local geometric value.
    pub fn display_bounds(&self) -> [i32; 4] {
        [0, 0, self.layout.width(), self.layout.height()]
    }
    /// Original current display id, initially Java's zero.
    pub fn display_id(&self) -> i32 {
        self.display_id.load(Ordering::Relaxed)
    }
    /// Original scalar setter does not query/create another display.
    pub fn set_display_id(&self, id: i32) {
        self.display_id.store(id, Ordering::Relaxed);
    }
}
