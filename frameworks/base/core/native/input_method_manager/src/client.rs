// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original IMM's IInputMethodClient member and its escaping Binder root.
//! The enclosing IMM owns an inward binding, not a Binder -> IMM -> same Binder cycle.
use crate::native_input_method_manager::InputMethodManager;
use binder::{SpIBinder, WpIBinder};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};
mod receiver;

pub(in crate::native_input_method_manager) struct InputMethodClient {
    owner: Weak<InputMethodManager>,
    binder: Mutex<Option<WpIBinder>>,
}
impl InputMethodClient {
    pub(in crate::native_input_method_manager) fn new_inward(owner: Weak<InputMethodManager>) -> Self {
        Self { owner, binder: Mutex::new(None) }
    }

    pub(in crate::native_input_method_manager) fn binder_for_owner(&self, owner: &Arc<InputMethodManager>)
        -> Result<SpIBinder, CallbackFailure> {
        let actual_owner = self.owner.upgrade().expect("live original IMM member");
        assert!(Arc::ptr_eq(&actual_owner, owner), "same original IInputMethodClient owner");
        let mut field = self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(binder) = field.as_ref().and_then(WpIBinder::promote) { return Ok(binder); }
        // The actual Binder receiver roots the whole same allocation, including
        // its fallback fields, across constructor registration errors and all
        // incoming callbacks. No transaction body is synthesized in this member.
        let mut binder = receiver::new_binder(Arc::clone(owner)).as_binder();
        *field = Some(binder.downgrade());
        Ok(binder)
    }
}
