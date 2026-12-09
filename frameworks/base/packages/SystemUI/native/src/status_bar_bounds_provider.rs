// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The collapsed fragment's original live icon bounds and layout listener.

use crate::status_bar_content_insets_provider::ids;
use native_handler_runtime::CallbackFailure;
use native_view_client::{LayoutChangeListener, View, ViewMember};
use std::sync::{Arc, Mutex, PoisonError, Weak};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Bounds {
    pub start: [i32; 4],
    pub end: [i32; 4],
}

pub(crate) struct StatusBarBoundsProvider {
    start: ViewMember,
    end: ViewMember,
    previous: Mutex<Bounds>,
    listener: LayoutChangeListener,
    notify: Box<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>,
}

impl StatusBarBoundsProvider {
    pub(crate) fn start(
        view: &View, notify: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let start = view.find_view_by_id(ids::STATUS_BAR_START_SIDE_CONTENT as i32)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let end = view.find_view_by_id(ids::STATUS_BAR_END_SIDE_CONTENT as i32)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let previous = Bounds {
            start: start.view().bounds_on_screen()?,
            end: end.view().bounds_on_screen()?,
        };
        let owner = Arc::new_cyclic(|this: &Weak<Self>| {
            let weak = this.clone();
            let listener = LayoutChangeListener::new(move |_view, _bounds, _previous| {
                if let Some(owner) = weak.upgrade() {
                    owner.on_layout_changed()?;
                }
                Ok(())
            });
            Self {
                start: start.member().clone(),
                end: end.member().clone(),
                previous: Mutex::new(previous),
                listener,
                notify: Box::new(notify),
            }
        });
        start.view().add_layout_change_listener(&owner.listener)?;
        if let Err(error) = end.view().add_layout_change_listener(&owner.listener) {
            start.view().remove_layout_change_listener(&owner.listener)?;
            return Err(error);
        }
        Ok(owner)
    }

    pub(crate) fn bounds(&self) -> Result<Bounds, CallbackFailure> {
        Ok(Bounds {
            start: self.start.with_rooted(|view| view.view().bounds_on_screen())?,
            end: self.end.with_rooted(|view| view.view().bounds_on_screen())?,
        })
    }

    fn on_layout_changed(&self) -> Result<(), CallbackFailure> {
        // Native View invokes this on the layout owner and roots the current View.
        let next = self.bounds()?;
        let changed = {
            let mut previous = self.previous.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut *previous, next) != next
        };
        if changed {
            (self.notify)()?;
        }
        Ok(())
    }

    pub(crate) fn stop(&self) -> Result<(), CallbackFailure> {
        let start = self.start.with_rooted(|view| view.view().remove_layout_change_listener(&self.listener));
        let end = self.end.with_rooted(|view| view.view().remove_layout_change_listener(&self.listener));
        start.and(end)
    }
}
