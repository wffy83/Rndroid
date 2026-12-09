// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original status-bar icon suppression through the keyguard bouncer.

use crate::{
    command_queue::CommandQueue,
    concurrency::executor_impl::{ExecutorImpl, Runnable},
    dump_manager::{DumpManager, Dumpable},
    keyguard_state_controller::{self, KeyguardStateController},
    shade_expansion_state_manager::{FullExpansionListener, ShadeExpansionStateManager},
    status_bar_window_state_controller::{StatusBarWindowStateController, StatusBarWindowStateListener},
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

const WINDOW_STATE_HIDDEN: i32 = 2;
const REVEAL_DELAY_MS: i64 = 500;

#[derive(Default)]
struct Fields {
    display: i32,
    panel_expanded: bool,
    occluded: bool,
    bouncer_showing: bool,
    top_app_hides_status_bar: bool,
    status_bar_window_hidden: bool,
    hide_icons: bool,
    bouncer_was_showing_when_hidden: bool,
    icons_just_hidden: bool,
}

enum VisibilityChange {
    Unchanged,
    Recompute(i32),
    DelayReveal,
}

/// The original SystemUI component-scoped bouncer icon decision.
pub(crate) struct StatusBarHideIconsForBouncerManager {
    command_queue: Weak<CommandQueue>,
    executor: Arc<ExecutorImpl>,
    fields: Mutex<Fields>,
}

struct BarStateListener(Weak<StatusBarHideIconsForBouncerManager>);
struct KeyguardListener {
    owner: Weak<StatusBarHideIconsForBouncerManager>,
    keyguard: Weak<KeyguardStateController>,
}

impl StatusBarHideIconsForBouncerManager {
    pub(crate) fn new(
        queue: &Arc<CommandQueue>,
        executor: Arc<ExecutorImpl>,
        window: &StatusBarWindowStateController,
        shade: &ShadeExpansionStateManager,
        dump_manager: &DumpManager,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self {
            command_queue: Arc::downgrade(queue),
            executor,
            fields: Mutex::new(Fields::default()),
        });
        let listener = Arc::new(BarStateListener(Arc::downgrade(&owner)));
        dump_manager.register_dumpable("StatusBarHideIconsForBouncerManager", owner.clone())?;
        window.add_listener(listener.clone());
        shade.add_full_listener(listener)?;
        Ok(owner)
    }

    pub(crate) fn bind_keyguard(
        self: &Arc<Self>, keyguard: &Arc<KeyguardStateController>,
    ) -> Result<(), CallbackFailure> {
        let listener = Arc::new(KeyguardListener {
            owner: Arc::downgrade(self),
            keyguard: Arc::downgrade(keyguard),
        });
        keyguard.add_callback(listener)?;
        let current = keyguard.state();
        {
            let mut fields = self.fields();
            fields.occluded = current.occluded;
            fields.bouncer_showing = current.bouncer_showing;
        }
        self.update(false)
    }

    pub(crate) fn set_display_id(&self, display: i32) {
        self.fields().display = display;
    }

    pub(crate) fn set_top_app_hides_status_bar(self: &Arc<Self>, hides: bool) -> Result<(), CallbackFailure> {
        let refresh = {
            let mut fields = self.fields();
            fields.top_app_hides_status_bar = hides;
            if !hides && fields.icons_just_hidden {
                fields.icons_just_hidden = false;
                Some(fields.display)
            } else {
                None
            }
        };
        if let Some(display) = refresh {
            self.recompute(display, true)?;
        }
        self.update(true)
    }

    pub(crate) fn should_hide_status_bar_icons(&self) -> bool {
        let fields = self.fields();
        fields.hide_icons || fields.icons_just_hidden
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn update(self: &Arc<Self>, animate: bool) -> Result<(), CallbackFailure> {
        let (change, hide) = {
            let mut fields = self.fields();
            let because_app = fields.top_app_hides_status_bar && fields.occluded
                && (fields.status_bar_window_hidden || fields.bouncer_showing);
            let because_keyguard = !fields.panel_expanded && !fields.occluded && fields.bouncer_showing;
            let hide = because_app || because_keyguard;
            let change = if std::mem::replace(&mut fields.hide_icons, hide) == hide {
                VisibilityChange::Unchanged
            } else if !hide && fields.bouncer_was_showing_when_hidden {
                fields.icons_just_hidden = true;
                VisibilityChange::DelayReveal
            } else {
                VisibilityChange::Recompute(fields.display)
            };
            (change, hide)
        };
        match change {
            VisibilityChange::Unchanged => {}
            VisibilityChange::Recompute(display) => self.recompute(display, animate)?,
            VisibilityChange::DelayReveal => {
                let owner = self.clone();
                self.executor.execute_delayed(Runnable::new(move || owner.reveal_icons()), REVEAL_DELAY_MS)?;
            }
        }
        if hide {
            let mut fields = self.fields();
            fields.bouncer_was_showing_when_hidden = fields.bouncer_showing;
        }
        Ok(())
    }

    fn reveal_icons(&self) -> Result<(), CallbackFailure> {
        let display = {
            let mut fields = self.fields();
            fields.icons_just_hidden = false;
            fields.display
        };
        self.recompute(display, true)
    }

    fn recompute(&self, display: i32, animate: bool) -> Result<(), CallbackFailure> {
        if let Some(queue) = self.command_queue.upgrade() {
            queue.recompute_disable_flags(display, animate)?;
        }
        Ok(())
    }
}

impl Dumpable for StatusBarHideIconsForBouncerManager {}

impl StatusBarWindowStateListener for BarStateListener {
    fn on_status_bar_window_state_changed(&self, state: i32) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() {
            owner.fields().status_bar_window_hidden = state == WINDOW_STATE_HIDDEN;
            owner.update(false)?;
        }
        Ok(())
    }
}

impl FullExpansionListener for BarStateListener {
    fn on_shade_expansion_fully_changed(&self, expanded: bool) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() {
            let changed = {
                let mut fields = owner.fields();
                std::mem::replace(&mut fields.panel_expanded, expanded) != expanded
            };
            if changed {
                owner.update(false)?;
            }
        }
        Ok(())
    }
}

impl keyguard_state_controller::Callback for KeyguardListener {
    fn on_showing_changed(&self) -> Result<(), CallbackFailure> {
        if let (Some(owner), Some(keyguard)) = (self.owner.upgrade(), self.keyguard.upgrade()) {
            owner.fields().occluded = keyguard.state().occluded;
            owner.update(false)?;
        }
        Ok(())
    }

    fn on_bouncer_showing_changed(&self) -> Result<(), CallbackFailure> {
        if let (Some(owner), Some(keyguard)) = (self.owner.upgrade(), self.keyguard.upgrade()) {
            owner.fields().bouncer_showing = keyguard.state().bouncer_showing;
            owner.update(true)?;
        }
        Ok(())
    }
}
