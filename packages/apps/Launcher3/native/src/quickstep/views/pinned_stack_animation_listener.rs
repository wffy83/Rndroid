// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecentsView.PinnedStackAnimationListener declaration and cold
//! setActivityAndRecentsView fields. No Shell Binder is materialized merely by
//! constructing the Stub; actual SystemUiProxy's nullable IPip decides its use.
use super::recents_activity::RecentsActivity;
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewWeak;
use std::sync::{Arc, Mutex};
struct Captures {
    activity: Option<Arc<dyn RecentsActivity>>,
    recents: Option<ViewWeak>,
}
pub struct PinnedStackAnimationListener {
    _peer: Mutex<Option<binder::WpIBinder>>,
    captures: Mutex<Captures>,
}
impl PinnedStackAnimationListener {
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self {
            _peer: Mutex::new(None),
            captures: Mutex::new(Captures {
                activity: None,
                recents: None,
            }),
        }))
    }
    pub fn set_activity_and_recents(
        &self,
        activity: Option<Arc<dyn RecentsActivity>>,
        recents: Option<ViewWeak>,
    ) -> Result<(), CallbackFailure> {
        let old = std::mem::replace(
            &mut *self.captures.lock().unwrap(),
            Captures { activity, recents },
        );
        drop(old);
        Ok(())
    }
}
