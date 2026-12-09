// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PendingTransactionActions' original fields, retained by the same executor.
//! Destroy's lifecycle sequence also constructs StopInfo at its intermediate ON_STOP.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::activity_client_record::ActivityClientRecord;
use native_application_abi::Reference;
use crate::native_bundle_object::BundleReference as Bundle;
use crate::native_persistable_bundle::PersistableBundle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub(super) struct PendingTransactionActions {
    restore_instance_state: Cell<bool>,
    call_on_post_create: Cell<bool>,
    old_state: RefCell<Option<Bundle>>,
    stop_info: RefCell<Option<Rc<StopInfo>>>,
}

impl PendingTransactionActions {
    pub(super) fn new() -> Self {
        Self { restore_instance_state: Cell::new(false), call_on_post_create: Cell::new(false),
            old_state: RefCell::new(None), stop_info: RefCell::new(None) }
    }

    // The original clear is after executeCallbacks and executeLifecycleState, not finally.
    // A failed item therefore leaves these fields intact until the original later clear.
    pub(super) fn clear(&self) {
        self.restore_instance_state.set(false);
        self.call_on_post_create.set(false);
        let old = self.old_state.borrow_mut().take();
        drop(old);
        let old = self.stop_info.borrow_mut().take();
        drop(old);
    }

    pub(super) fn should_restore_instance_state(&self) -> bool {
        self.restore_instance_state.get()
    }
    pub(super) fn set_restore_instance_state(&self, value: bool) {
        self.restore_instance_state.set(value);
    }
    pub(super) fn should_call_on_post_create(&self) -> bool { self.call_on_post_create.get() }
    pub(super) fn set_call_on_post_create(&self, value: bool) { self.call_on_post_create.set(value); }
    pub(super) fn old_state(&self) -> Option<Bundle> { self.old_state.borrow().clone() }
    pub(super) fn set_old_state(&self, value: Option<Bundle>) {
        let old = self.old_state.replace(value);
        drop(old);
    }

    pub(super) fn stop_info(&self) -> Option<Rc<StopInfo>> { self.stop_info.borrow().clone() }
    pub(super) fn set_stop_info(&self, value: Rc<StopInfo>) {
        let old = self.stop_info.replace(Some(value));
        drop(old);
    }
}

// Same original StopInfo object: description is assigned during performStop,
// activity/state/persistentState only after visibility and QueuedWork finish.
// No field borrow spans virtual APP execution, Binder, logging or old-value Drop.
pub(super) struct StopInfo {
    activity: RefCell<Option<Rc<ActivityClientRecord>>>,
    state: RefCell<Option<Bundle>>,
    persistent_state: RefCell<Option<PersistableBundle>>,
    description: RefCell<Option<Reference>>,
}

impl StopInfo {
    fn collect_bundle_states(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        let output = std::sync::Arc::new(native_core_oj::native_string_writer::StringWriter::new()
            .ok_or_else(native_throwable_sdk::out_of_memory_failure)?);
        let writer = crate::native_indenting_print_writer::IndentingPrintWriter::new(output.clone(), &[32, 32])?;
        let state = self.state.borrow().clone();
        writer.println(Some(&"Bundle stats:".to_utf16_vec()))?;
        Bundle::dump_stats(&writer, state.as_ref(),
            crate::native_phone_window::PhoneWindow::saved_state_creator())?;
        writer.println(Some(&"PersistableBundle stats:".to_utf16_vec()))?;
        let persistent = self.persistent_state.borrow().clone();
        PersistableBundle::dump_stats(&writer, persistent.as_ref())?;
        let mut result = output.snapshot().ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        // String.stripTrailing uses Character.isWhitespace, not Rust's Unicode White_Space.
        while result.last().map_or(false, |unit|
            native_core_oj::native_character::is_whitespace_char(*unit)) { result.pop(); }
        Ok(result)
    }
    /// Original Runnable.run. Only the actual RuntimeException catch collects stats;
    /// Error/unknown results escape without formatting, wrapping or consuming a cause.
    pub(super) fn run(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        use crate::native_activity_task_manager_framework::activity_client::ActivityClient;
        let record = self.activity.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let state = self.state.borrow().clone();
        let persistent = self.persistent_state.borrow().clone();
        let description = self.description.borrow().clone();
        let result = ActivityClient::get_instance().activity_stopped(Some(record.token()),
            state, persistent, description);
        let Err(original) = result else { return Ok(()); };
        let readout = native_throwable_sdk::borrowed_readout(&original.failure);
        if !readout.map_or(false, |readout| readout.operations.runtime_exception) {
            return Err(original.failure);
        }
        // Original evaluation order: Bundle statistics may itself fail before getCause.
        let stats = self.collect_bundle_states()?;
        let readout = readout.expect("known RuntimeException");
        let cause = unsafe { readout.cause() }.map_err(|_| original.failure.clone())?;
        let too_large = cause.and_then(|cause| unsafe { cause.root() })
            .and_then(|root| unsafe { root.description.as_ref() })
            .and_then(|description| description.resolved_class_name())
            == Some("android.os.TransactionTooLargeException");
        if too_large {
            let same_cause = original.same_transaction_too_large_cause.as_ref()
                .ok_or_else(|| original.failure.clone())?;
            let root = unsafe { readout.root() }.ok_or_else(|| original.failure.clone())?;
            let description = unsafe { root.description.as_ref() }.ok_or_else(|| original.failure.clone())?;
            let message = description.nullable_message().map_err(|_| original.failure.clone())?;
            let mut message = message.unwrap_or(&[110, 117, 108, 108]).to_vec();
            message.push(10); message.extend_from_slice(&stats);
            let cause = native_throwable_sdk::retained_cause(same_cause)
                .ok_or_else(|| original.failure.clone())?;
            // Call the existing original CoreOj owner body directly. Preserve its actual
            // ConstructorResult: an OOME while allocating the wrapper is not the TTLE
            // wrapper which the pre-N branch is permitted to log and ignore.
            let result = unsafe { native_core_oj::native_throwable_sdk_owner::
                native_runtime_exception_sdk_new_message_cause(message.as_ptr(), message.len(), cause) };
            let constructed = result.failure.is_null();
            let failure = unsafe { native_throwable_sdk::constructor_failure(result) };
            if !constructed { return Err(failure); }
            if record.activity_info().target_sdk_version < 24 {
                let readout = native_throwable_sdk::borrowed_readout(&failure).ok_or_else(|| failure.clone())?;
                unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                    &"ActivityStopInfo".to_utf16_vec(),
                    &"App sent too much data in instance state, so it was ignored".to_utf16_vec(),
                    readout) }.map_err(native_throwable_sdk::callback_failure_from_print_completion)?;
                return Ok(());
            }
            return Err(failure);
        }
        crate::native_log_output::record_utf16(crate::native_log_output::MAIN, 5,
            &"ActivityStopInfo".to_utf16_vec(), &stats);
        Err(original.failure)
    }
    pub(super) fn new() -> Rc<Self> {
        Rc::new(Self { activity: RefCell::new(None), state: RefCell::new(None),
            persistent_state: RefCell::new(None), description: RefCell::new(None) })
    }
    pub(super) fn set_activity(&self, activity: Rc<ActivityClientRecord>) {
        let old = self.activity.replace(Some(activity));
        drop(old);
    }
    pub(super) fn set_state(&self, state: Option<Bundle>) {
        let old = self.state.replace(state);
        drop(old);
    }
    pub(super) fn set_persistent_state(&self, state: Option<PersistableBundle>) {
        let old = self.persistent_state.replace(state);
        drop(old);
    }
    pub(super) fn set_description(&self, description: Option<Reference>) {
        let old = self.description.replace(description);
        drop(old);
    }
}
