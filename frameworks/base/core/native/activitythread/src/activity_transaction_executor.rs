// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TransactionExecutor's one PendingTransactionActions and reusable lifecycle helper.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::activity_client_record::{ActivityClientRecord, ON_CREATE, ON_START, ON_RESUME,
    ON_PAUSE, ON_STOP, ON_DESTROY, ON_RESTART};
use super::activity_main_dispatcher::MainActivityThreadDispatcher;
use super::activity_transaction::ClientTransaction;
use super::activity_transaction_actions::PendingTransactionActions;
use super::activity_transaction_helper::{TransactionExecutorHelper, UNDEFINED};
use native_handler_runtime::CallbackFailure;
use std::rc::Rc;

// Core-only endpoint observation. No Throwable operations, payload formatting,
// reference transfer or replacement CF belongs to this diagnostic.
pub(super) fn activity_window_diag(phase: &str, ident: Option<i32>,
    detail: std::fmt::Arguments<'_>, failure: Option<&CallbackFailure>) {
    if failure.is_none() && !crate::native_log_output::is_debug_loggable(c"NativeWindowDiag") {
        return;
    }
    let ready = rustutils::system_properties::read_bool(
        "ro.boot.native_core_diagnostic_ams_ready", false).unwrap_or(false);
    let core = rustutils::system_properties::read_bool(
        "ro.boot.native_core_diagnostic", false).unwrap_or(false);
    if !(ready || core) { return; }
    let error = failure.map(|failure| {
        let readout = unsafe { crate::native_handler_runtime_owner::borrowed_failure_exception_readout(
            failure.borrowed_native_handle()) };
        format!("CF readout_available={} unknown_host={} runtime_exception={} java_error={} dead_system={} thread_death={} class=UNKNOWN",
            !readout.context.is_null(), readout.operations.unknown_host,
            readout.operations.runtime_exception, readout.operations.java_error,
            readout.operations.dead_system, readout.operations.thread_death)
    });
    crate::native_log_output::info_record(crate::native_log_output::MAIN, "NativeWindowDiag",
        &format!("DIAG client=ActivityThread phase={phase} ident={ident:?} {detail} failure={} payload=REDACTED",
            error.as_deref().unwrap_or("none")));
}

pub(super) struct TransactionExecutor {
    pending_actions: PendingTransactionActions,
    helper: TransactionExecutorHelper,
}

impl TransactionExecutor {
    pub(super) fn new() -> Self {
        Self { pending_actions: PendingTransactionActions::new(),
            helper: TransactionExecutorHelper::new() }
    }

    // The actual H lends its same handler for execution. Avoid an owning AT -> executor
    // -> AT strong self-cycle formerly collected by the removed Java/VM mechanism.
    pub(super) fn execute(&self, client: &MainActivityThreadDispatcher,
        transaction: &ClientTransaction) -> Result<(), CallbackFailure> {
        let ident = transaction.activity_token().and_then(|token| client.activity_record(token))
            .map(|record| record.ident());
        let target = transaction.lifecycle_request().map(|item| item.target_state());
        activity_window_diag("transaction.main.enter", ident,
            format_args!("token_present={} lifecycle_target={target:?} callbacks={}",
                transaction.activity_token().is_some(), transaction.callbacks().map_or(0, <[_]>::len)), None);
        let result = (|| {
        if let Some(token) = transaction.activity_token() {
            if let Some(destroy_item) = client.owner().activity_destroy_item(token) {
                if transaction.lifecycle_request_is(&destroy_item) {
                    let removed = client.owner().remove_activity_destroy_item(token);
                    drop(removed);
                }
                if client.activity_record(token).is_none() {
                    // This token will never execute its queued relaunch to release these inputs.
                    drop(client.owner().take_relaunch_request(token)?);
                    activity_window_diag("transaction.skip.pre_destroyed", ident,
                        format_args!("lifecycle_target={target:?}"), None);
                    // Report the real Native transaction's token/items, without manufacturing
                    // Java hashCode/class-address text. This is Slog.w, not Log.w.
                    crate::native_log_output::warning(crate::native_log_output::SYSTEM, "TransactionExecutor",
                        &format!("Skip pre-destroyed transaction:\n{transaction:?}\nTarget activity: Not found for token: {token:?}"));
                    return Ok(());
                }
            }
        }
        self.execute_callbacks(client, transaction)?;
        self.execute_lifecycle_state(client, transaction)?;
        // Original clear is neither a finally nor a compensation for skipped/failed items.
        self.pending_actions.clear();
        Ok(())
        })();
        activity_window_diag("transaction.main.return", ident,
            format_args!("lifecycle_target={target:?} ok={}", result.is_ok()), result.as_ref().err());
        result
    }

    fn execute_callbacks(&self, client: &MainActivityThreadDispatcher,
        transaction: &ClientTransaction) -> Result<(), CallbackFailure> {
        let Some(callbacks) = transaction.callbacks().filter(|items| !items.is_empty()) else {
            return Ok(());
        };
        let token = transaction.activity_token();
        let mut record = token.and_then(|token| client.activity_record(token));
        let final_state = transaction.lifecycle_request().map_or(UNDEFINED, |item| item.target_state());
        let last_request = transaction.last_callback_requesting_state()?;
        for (index, item) in callbacks.iter().enumerate() {
            let item = item.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let post_state = item.post_execution_state();
            if item.should_have_defined_pre_execution_state() {
                let pre_state = self.helper.get_closest_pre_execution_state(
                    record.as_deref(), item.post_execution_state())?;
                if pre_state != UNDEFINED {
                    let record = record.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    self.cycle_to_path(client, record, pre_state, false)?;
                }
            }
            let ident = record.as_ref().map(|record| record.ident());
            activity_window_diag("callback.execute.enter", ident,
                format_args!("index={index} post_state={post_state}"), None);
            let result = item.execute(client, token, &self.pending_actions);
            activity_window_diag("callback.execute.return", ident,
                format_args!("index={index} post_state={post_state} ok={}", result.is_ok()), result.as_ref().err());
            result?;
            let result = item.post_execute(client, token, &self.pending_actions);
            activity_window_diag("callback.post_execute.return", ident,
                format_args!("index={index} post_state={post_state} ok={}", result.is_ok()), result.as_ref().err());
            result?;
            if record.is_none() { record = token.and_then(|token| client.activity_record(token)); }
            if post_state != UNDEFINED {
                if let Some(record) = &record {
                    self.cycle_to_path(client, record, post_state,
                        Some(index) == last_request && final_state == post_state)?;
                }
            }
        }
        Ok(())
    }

    fn execute_lifecycle_state(&self, client: &MainActivityThreadDispatcher,
        transaction: &ClientTransaction) -> Result<(), CallbackFailure> {
        let Some(item) = transaction.lifecycle_request() else {
            activity_window_diag("lifecycle.skip.no_request", None, format_args!(""), None);
            return Ok(());
        };
        let Some(record) = transaction.activity_token().and_then(|token| client.activity_record(token))
            else {
                activity_window_diag("lifecycle.skip.no_record", None,
                    format_args!("target={}", item.target_state()), None);
                return Ok(());
            };
        activity_window_diag("lifecycle.execute.enter", Some(record.ident()),
            format_args!("from={} target={}", record.lifecycle_state(), item.target_state()), None);
        self.cycle_to_path(client, &record, item.target_state(), true)?;
        let result = item.execute(client, transaction.activity_token(), &self.pending_actions);
        activity_window_diag("lifecycle.execute.return", Some(record.ident()),
            format_args!("target={} state={} ok={}", item.target_state(), record.lifecycle_state(), result.is_ok()), result.as_ref().err());
        result?;
        let result = item.post_execute(client, transaction.activity_token(), &self.pending_actions);
        activity_window_diag("lifecycle.post_execute.return", Some(record.ident()),
            format_args!("target={} state={} ok={}", item.target_state(), record.lifecycle_state(), result.is_ok()), result.as_ref().err());
        result
    }

    fn cycle_to_path(&self, client: &MainActivityThreadDispatcher,
        record: &Rc<ActivityClientRecord>, finish: i32, exclude_last: bool)
        -> Result<(), CallbackFailure> {
        self.helper.get_lifecycle_path(record.lifecycle_state(), finish, exclude_last)?;
        // The original IntArray is shared with reentrant helper calls. Capture only its
        // original size, then read each live element without a borrow spanning APP dispatch.
        let size = self.helper.lifecycle_sequence_size();
        for index in 0..size {
            let state = self.helper.lifecycle_sequence_state(index);
            activity_window_diag("lifecycle.cycle", Some(record.ident()),
                format_args!("from={} next={state} finish={finish} exclude_last={exclude_last}", record.lifecycle_state()), None);
            match state {
                ON_CREATE => { client.handle_launch_activity(record, Some(&self.pending_actions), -1, None)?; }
                ON_START => client.handle_start_activity(record, Some(&self.pending_actions), None)?,
                ON_RESUME => client.handle_resume_activity(record, false, record.is_forward(), false,
                    "LIFECYCLER_RESUME_ACTIVITY")?,
                ON_PAUSE => client.handle_pause_activity(record, false, false, 0, false,
                    &self.pending_actions, "LIFECYCLER_PAUSE_ACTIVITY")?,
                ON_STOP => client.handle_stop_activity(record, 0, &self.pending_actions, false,
                    "LIFECYCLER_STOP_ACTIVITY")?,
                ON_DESTROY => {
                    let final_state = self.helper.lifecycle_sequence_state(size - 1);
                    client.handle_destroy_activity(record, false, 0, false,
                        &format!("performLifecycleSequence. cycling to:{final_state}"))?;
                }
                ON_RESTART => client.perform_restart_activity(record, false)?,
                _ => {
                    let message: Vec<u16> = format!("Unexpected lifecycle state: {state}")
                        .to_utf16_vec();
                    return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
                }
            }
        }
        Ok(())
    }
}
