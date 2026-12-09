// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original createShortcut's two listener assignments, after apply succeeds.
use super::Launcher;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ClickAction, ClickListener, FocusListener, ScopedViewResult, View};
use std::rc::{Rc, Weak};

struct ClickFields {
    source: native_activity_client::ActivitySource,
    launcher: Weak<Launcher>,
}

impl ClickAction for ClickFields {
    fn click(&self, view: &ScopedViewResult<'_>) -> Result<(), CallbackFailure> {
        let _root = self.source.rooted()?;
        let launcher = self.launcher.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { launcher.on_item_clicked(view.view()) }
    }
}
impl Launcher{
    /// Actual QuickstepLauncher override, not BaseDraggingActivity's static
    /// ItemClickListener.INSTANCE. Each evaluation creates its own bound lambda.
    pub(crate) fn item_on_click_listener(&self) -> Result<ClickListener, CallbackFailure> {
        let source = self.activity_source()?;
        let fields = Rc::new(ClickFields { source: source.clone(), launcher: Rc::downgrade(&self.same_instance()?) });
        Ok(ClickListener::new(fields).with_activity(source.field_source()))
    }
    unsafe fn on_item_clicked(&self, view: &View) -> Result<(), CallbackFailure> {
        let split = self.split_workspace_controller.borrow().clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !unsafe { split.handle_second_app_selection(view) }? {
            unsafe { self.class_statics.item_click_listener().on_click(view) }?;
        }
        Ok(())
    }
    pub(crate) fn attach_shortcut_click_listener(&self, view: &View) -> Result<(), CallbackFailure> {
        view.set_click_listener(Some(&self.item_on_click_listener()?))
    }

    pub(crate) fn attach_shortcut_focus_listener(&self, view: &View) -> Result<(), CallbackFailure> {
        let listener = self.focus_handler.borrow().clone();
        let descriptor = listener.map(|listener| {
            let enclosing = listener.enclosing().clone();
            FocusListener::new(listener, Some(&enclosing))
        });
        view.set_focus_listener(descriptor.as_ref())
    }
}
