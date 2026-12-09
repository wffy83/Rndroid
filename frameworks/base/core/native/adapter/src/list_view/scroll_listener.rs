// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! OnScrollListener delivery on the AbsListView's owner Looper.
use super::{ListView, Result, ViewReference};
use std::sync::Arc;

pub(super) const IDLE: i32 = 0;
pub(crate) const TOUCH_SCROLL: i32 = 1;
pub(super) const FLING: i32 = 2;

pub(crate) trait ScrollListener: Send + Sync {
    fn scroll(&self, list: &ViewReference, first: i32, visible: i32, total: i32) -> Result<()>;
    fn state_changed(&self, list: &ViewReference, state: i32) -> Result<()>;
}

impl ListView {
    pub(crate) unsafe fn replace_scroll_listener(
        &self,
        listener: Option<Arc<dyn ScrollListener>>,
    ) -> Result<()> {
        let retired = std::mem::replace(&mut self.state().scroll_listener, listener);
        drop(retired);
        unsafe { self.notify_item_scroll() }
    }

    pub(super) unsafe fn notify_item_scroll(&self) -> Result<()> {
        unsafe { self.notify_fast_scroll()? };
        let view = self.base.view();
        let listener = self.state().scroll_listener.clone();
        if let Some(listener) = listener {
            listener.scroll(
                &view.reference()?,
                self.base.first_visible_position(),
                self.base.group().child_count() as i32,
                self.base.count(),
            )?;
        }
        unsafe { view.on_scroll_changed([0; 2], [0; 2]) }
    }

    pub(super) fn report_scroll_state(&self, state: i32) -> Result<()> {
        let listener = {
            let mut fields = self.state();
            if fields.last_scroll_state == state {
                return Ok(());
            }
            let listener = fields.scroll_listener.clone();
            if listener.is_some() {
                fields.last_scroll_state = state;
            }
            listener
        };
        if let Some(listener) = listener {
            listener.state_changed(&self.base.view().reference()?, state)?;
        }
        Ok(())
    }
}
