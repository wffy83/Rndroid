// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original shade expansion state and its callback snapshots on SystemUI MAIN.
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum PanelState {
    #[default]
    Closed,
    Opening,
    Open,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ExpansionChange {
    pub fraction: f32,
    pub expanded: bool,
    pub tracking: bool,
    pub drag_down_px: f32,
}

pub(crate) trait ExpansionListener: Send + Sync {
    fn on_panel_expansion_changed(&self, event: ExpansionChange) -> Result<(), CallbackFailure>;
}

pub(crate) trait PanelStateListener: Send + Sync {
    fn on_panel_state_changed(&self, state: PanelState) -> Result<(), CallbackFailure>;
}

pub(crate) trait FullExpansionListener: Send + Sync {
    fn on_shade_expansion_fully_changed(&self, expanded: bool) -> Result<(), CallbackFailure>;
}

pub(crate) trait QsExpansionListener: Send + Sync {
    fn on_qs_expansion_changed(&self, expanded: bool) -> Result<(), CallbackFailure>;
}

#[derive(Default)]
struct Fields {
    state: PanelState,
    expansion: ExpansionChange,
    qs_expanded: bool,
    expansion_listeners: Vec<Arc<dyn ExpansionListener>>,
    state_listeners: Vec<Arc<dyn PanelStateListener>>,
    full_expansion_listeners: Vec<Arc<dyn FullExpansionListener>>,
    qs_expansion_listeners: Vec<Arc<dyn QsExpansionListener>>,
}

#[derive(Default)]
pub(crate) struct ShadeExpansionStateManager {
    fields: Mutex<Fields>,
}

impl ShadeExpansionStateManager {
    fn lock(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn add_expansion_listener(&self, listener: Arc<dyn ExpansionListener>) -> ExpansionChange {
        let mut fields = self.lock();
        fields.expansion_listeners.push(listener);
        fields.expansion
    }

    pub(crate) fn remove_expansion_listener(&self, listener: &Arc<dyn ExpansionListener>) {
        remove(&self.fields, |fields| &mut fields.expansion_listeners, listener);
    }

    pub(crate) fn add_panel_state_listener(&self, listener: Arc<dyn PanelStateListener>) {
        self.lock().state_listeners.push(listener);
    }

    pub(crate) fn remove_panel_state_listener(&self, listener: &Arc<dyn PanelStateListener>) {
        remove(&self.fields, |fields| &mut fields.state_listeners, listener);
    }

    pub(crate) fn add_full_listener(&self, listener: Arc<dyn FullExpansionListener>)
        -> Result<(), CallbackFailure> {
        let expanded = {
            let mut fields = self.lock();
            fields.full_expansion_listeners.push(listener.clone());
            // Original initial callback uses the QS sample.
            fields.qs_expanded
        };
        listener.on_shade_expansion_fully_changed(expanded)
    }

    pub(crate) fn remove_full_listener(&self, listener: &Arc<dyn FullExpansionListener>) {
        remove(&self.fields, |fields| &mut fields.full_expansion_listeners, listener);
    }

    pub(crate) fn add_qs_listener(&self, listener: Arc<dyn QsExpansionListener>)
        -> Result<(), CallbackFailure> {
        let expanded = {
            let mut fields = self.lock();
            fields.qs_expansion_listeners.push(listener.clone());
            fields.qs_expanded
        };
        listener.on_qs_expansion_changed(expanded)
    }

    pub(crate) fn remove_qs_listener(&self, listener: &Arc<dyn QsExpansionListener>) {
        remove(&self.fields, |fields| &mut fields.qs_expansion_listeners, listener);
    }

    pub(crate) fn panel_state(&self) -> PanelState {
        self.lock().state
    }

    pub(crate) fn on_panel_expansion_changed(&self, event: ExpansionChange) -> Result<(), CallbackFailure> {
        if event.fraction.is_nan() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"fraction cannot be NaN".encode_utf16().collect::<Vec<_>>())));
        }
        self.lock().expansion = event;

        if event.expanded && self.panel_state() == PanelState::Closed {
            self.update_state(PanelState::Opening)?;
        }
        if !event.tracking {
            if event.expanded && event.fraction >= 1.0 {
                self.update_state(PanelState::Open)?;
            } else if !event.expanded {
                self.update_state(PanelState::Closed)?;
            }
        }
        let listeners = self.lock().expansion_listeners.clone();
        for listener in listeners {
            listener.on_panel_expansion_changed(event)?;
        }
        Ok(())
    }

    pub(crate) fn update_state(&self, state: PanelState) -> Result<(), CallbackFailure> {
        let listeners = {
            let mut fields = self.lock();
            if fields.state == state {
                return Ok(());
            }
            fields.state = state;
            fields.state_listeners.clone()
        };
        for listener in listeners {
            listener.on_panel_state_changed(state)?;
        }
        Ok(())
    }

    pub(crate) fn on_qs_expansion_changed(&self, expanded: bool) -> Result<(), CallbackFailure> {
        let listeners = {
            let mut fields = self.lock();
            fields.qs_expanded = expanded;
            fields.qs_expansion_listeners.clone()
        };
        for listener in listeners {
            listener.on_qs_expansion_changed(expanded)?;
        }
        Ok(())
    }

    pub(crate) fn on_shade_expansion_fully_changed(&self, expanded: bool) -> Result<(), CallbackFailure> {
        let listeners = {
            let mut fields = self.lock();
            fields.expansion.expanded = expanded;
            fields.full_expansion_listeners.clone()
        };
        for listener in listeners {
            listener.on_shade_expansion_fully_changed(expanded)?;
        }
        Ok(())
    }
}

// The original CopyOnWriteArrayList removes one matching occurrence. Drop it
// after releasing the borrow since a listener can have an observable destructor.
fn remove<T: ?Sized>(owner: &Mutex<Fields>, list: impl FnOnce(&mut Fields) -> &mut Vec<Arc<T>>,
    listener: &Arc<T>) {
    let removed = {
        let mut fields = owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let list = list(&mut fields);
        list.iter().position(|entry| Arc::ptr_eq(entry, listener)).map(|index| list.remove(index))
    };
    drop(removed);
}
