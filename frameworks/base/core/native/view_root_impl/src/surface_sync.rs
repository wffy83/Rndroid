// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Root's real local SSG consumers and original first-frame transaction state.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::native_build_time;

use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::ViewRootImpl;
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::{HandlerError, MessageOptions, TypedEventDispatcher};
use crate::native_surface_sync_group::{AddedToSyncListener, SurfaceSyncGroup, TransactionReadyConsumer,
    TransactionReference, SyncCompleteExecutor, SyncCompleteRunnable};
use std::sync::{Arc, Weak};

const TRACE_VIEW: u64 = 1 << 3;
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn root_sources(root: &Weak<ViewRootImpl>)
    -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> {
    let root = root.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData, "original non-null SSG callback Root retired before outward acceptance")))?;
    Ok(vec![root.source_reference()?])
}

/// Original mSimpleExecutor method reference: Runnable::run, no queue/state.
pub(super) struct SimpleExecutor;
impl SyncCompleteExecutor for SimpleExecutor {
    unsafe fn execute(&self, runnable: &Arc<dyn SyncCompleteRunnable>) -> Result<(), CallbackFailure> {
        runnable.run()
    }
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> { Ok(Vec::new()) }
}
struct SyncFinished;
impl SyncCompleteRunnable for SyncFinished {
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let _original_lock = super::SYNC_PROGRESS.0.enter();
        let remaining = {
            let mut count = super::SYNC_PROGRESS.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            *count = count.wrapping_sub(1);
            *count
        };
        if remaining == 0 { crate::native_hardware_renderer::set_rt_animations_enabled(true); }
        Ok(())
    }
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> { Ok(Vec::new()) }
}
struct EnableTimeout { active: Arc<SurfaceSyncGroup> }
impl SyncCompleteRunnable for EnableTimeout {
    unsafe fn run(&self) -> Result<(), CallbackFailure> { self.active.toggle_timeout(true) }
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> { self.active.source_roots() }
}
struct SafeguardCommitted { root: Weak<ViewRootImpl>, safeguard: Arc<SurfaceSyncGroup> }
impl crate::native_surface_control_client::TransactionCommittedListener for SafeguardCommitted {
    unsafe fn on_transaction_committed(&self) -> Result<(), CallbackFailure> {
        self.safeguard.mark_sync_ready()?;
        let root = self.root.upgrade().expect("native committed listener retains complete same Root");
        let _original_lock = root.previous_sync_safeguard_lock.enter();
        let retired = {
            let mut previous = root.previous_sync_safeguard.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if previous.as_ref().map_or(false, |previous| Arc::ptr_eq(previous, &self.safeguard)) {
                previous.take()
            } else { None }
        };
        drop(retired);
        Ok(())
    }
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> {
        root_sources(&self.root)
    }
}

struct WmsTransactionReady { root: Weak<ViewRootImpl>, seq_id: i32 }
impl TransactionReadyConsumer for WmsTransactionReady {
    unsafe fn accept(&self, transaction: Option<TransactionReference>) -> Result<(), CallbackFailure> {
        let root = self.root.upgrade().expect("escaping SSG callbacks root complete original Root");
        root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .wms_request_sync_group_state = 3; // WMS_SYNC_MERGED before report
        root.report_draw_finished(transaction, self.seq_id)
    }
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> {
        root_sources(&self.root)
    }
}
struct AddedToSync { root: Weak<ViewRootImpl> }
impl AddedToSyncListener for AddedToSync {
    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let root = self.root.upgrade().expect("escaping SSG listener roots complete Root");
        let current = native_thread_client::Thread::current();
        if current.as_ptr() == root.thread.get().expect("original Root thread assigned").as_ptr() {
            root.run_added_to_sync()
        } else {
            // One fresh Runnable on the original H, with its full enclosing
            // Root held through observer/identity cleanup and message recycle.
            let handler = crate::native_handler_runtime_owner::handler_from_owned_native_handle(
                root.outward_handler()?.into_owned_native_handle());
            match handler.typed(Arc::new(AddedDispatch)).send_delayed(root, 0,
                MessageOptions { callback_token: Some(crate::native_handler_runtime_owner::CallbackToken::new()),
                    ..MessageOptions::default() }) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                Err(HandlerError::CallbackFailed(error)) => Err(CallbackFailure::from_owned_handle(
                    error.into_owned_runtime_handle())),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        }
    }
    fn source_roots(&self) -> Result<Vec<native_application_abi::SourceLease>, CallbackFailure> {
        root_sources(&self.root)
    }
}
struct AddedDispatch;
impl TypedEventDispatcher<Arc<ViewRootImpl>> for AddedDispatch {
    fn dispatch(&self, _: Arc<ViewRootImpl>) { unreachable!("fallible original added Runnable"); }
    fn try_dispatch(&self, root: Arc<ViewRootImpl>) -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        unsafe { root.run_added_to_sync().map_err(|failure|
            crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(failure.into_owned_handle())) }
    }
}

impl ViewRootImpl {
    pub(super) unsafe fn update_sync_in_progress_count(&self, group: &Arc<SurfaceSyncGroup>)
        -> Result<(), CallbackFailure> {
        if self.current_renderer().is_none() { return Ok(()); }
        {
            let _original_lock = super::SYNC_PROGRESS.0.enter();
            let previous = {
                let mut count = super::SYNC_PROGRESS.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let old = *count;
                *count = count.wrapping_add(1);
                old
            };
            if previous == 0 { crate::native_hardware_renderer::set_rt_animations_enabled(false); }
        }
        group.add_sync_complete_callback(self.simple_executor.clone(), Arc::new(SyncFinished))
    }
    pub(super) unsafe fn safeguard_overlapping_syncs(&self, active: &Arc<SurfaceSyncGroup>)
        -> Result<(), CallbackFailure> {
        let tag = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag.clone();
        let mut name = units("Safeguard-"); name.extend_from_slice(&tag);
        let safeguard = SurfaceSyncGroup::new(&name)?;
        safeguard.toggle_timeout(false)?;
        {
            let _original_lock = self.previous_sync_safeguard_lock.enter();
            let exists = self.previous_sync_safeguard.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some();
            if exists {
                let previous = self.previous_sync_safeguard.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let _added = active.add_local(&previous, false)?;
                active.toggle_timeout(false)?;
                let previous = self.previous_sync_safeguard.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                previous.add_sync_complete_callback(self.simple_executor.clone(),
                    Arc::new(EnableTimeout { active: active.clone() }))?;
            }
            let old = self.previous_sync_safeguard.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .replace(safeguard.clone());
            drop(old);
        }
        // Complete the native listener's Root pair before putting this same
        // new transaction under its private storage lock/into the active SSG.
        let mut transaction = crate::native_surface_control_client::Transaction::new();
        transaction.add_transaction_committed_listener(Arc::new(SafeguardCommitted {
            root: self.same.clone(), safeguard }))?;
        active.add_transaction(&Arc::new(std::sync::Mutex::new(transaction)))
    }
    pub(super) fn is_hardware_enabled(&self) -> bool {
        self.current_renderer().map_or(false, |renderer| renderer.is_enabled())
    }

    /// Original AttachedSurfaceControl.applyTransactionOnDraw, including the
    /// pending merge/flag/post order. This is the same allocated Transaction,
    /// not a second buffering authority.
    pub(super) unsafe fn apply_transaction_on_draw(&self, transaction: &TransactionReference)
        -> Result<bool, CallbackFailure> {
        self.apply_transaction_on_draw_using(|pending| {
            let mut transaction=transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match pending { Some(pending)=>{pending.merge(&mut transaction);},None=>transaction.apply() }
        })
    }
    /// The public API's same allocating TransactionObject, not a copy/new peer.
    pub(super) unsafe fn apply_transaction_on_draw_api(&self,
        transaction:&crate::native_surface_control_client::sdk_transaction::TransactionObject)
        ->Result<bool,CallbackFailure>{
        self.apply_transaction_on_draw_using(|pending|transaction.with_transaction(|transaction|{
            match pending {Some(pending)=>{pending.merge(transaction);},None=>transaction.apply()}
        }))
    }
    unsafe fn apply_transaction_on_draw_using(&self,
        operation:impl FnOnce(Option<&mut crate::native_surface_control_client::Transaction>))
        ->Result<bool,CallbackFailure>{
        let removed = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).removed;
        if removed || !self.is_hardware_enabled() {
            operation(None);
        } else {
            {
                let mut pending=self.pending_transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                operation(Some(&mut pending));
            }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .has_pending_transactions = true;
            self.schedule_traversals()?;
        }
        Ok(true)
    }

    pub(super) unsafe fn create_sync_if_needed(&self) -> Result<(), CallbackFailure> {
        let (in_wms_sync, report, seq_id, tag) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.wms_request_sync_group.is_some(), fields.report_next_draw,
                fields.sync_seq_id, fields.tag.clone())
        };
        if in_wms_sync || !report { return Ok(()); }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .wms_request_sync_group_state = 1; // WMS_SYNC_PENDING before constructor
        let mut name = units("wmsSync-"); name.extend_from_slice(&tag);
        let group = SurfaceSyncGroup::with_consumer(&name, Arc::new(WmsTransactionReady {
            root: self.same.clone(), seq_id }))?;
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .wms_request_sync_group.replace(group);
        drop(previous);
        // Original add(AttachedSurfaceControl, null): getOrCreate runs before
        // the parent.add(group) local-binder dispatch.
        let child = self.get_or_create_surface_sync_group()?;
        let parent = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .wms_request_sync_group.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _added = parent.add_local(&child, false)?;
        Ok(())
    }

    pub(super) unsafe fn get_or_create_surface_sync_group(&self)
        -> Result<Arc<SurfaceSyncGroup>, CallbackFailure> {
        let is_new = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .active_surface_sync_group.is_none();
        if is_new {
            let tag = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag.clone();
            let group = SurfaceSyncGroup::new(&tag)?;
            let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .active_surface_sync_group.replace(group);
            drop(previous);
            let group = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .active_surface_sync_group.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            group.set_added_to_sync_listener(Some(Arc::new(AddedToSync { root: self.same.clone() })));
        }
        let mut trace = units(&format!("getOrCreateSurfaceSyncGroup isNew={is_new} "));
        trace.extend_from_slice(&self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag);
        native_trace_client::instant_utf16(TRACE_VIEW, Some(&trace));
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.num_paused_for_sync = fields.num_paused_for_sync.wrapping_add(1);
        }
        self.handler.remove_messages(37);
        let message = native_message_client::Message::obtain();
        message.set_what(37);
        let timeout = 1000i32.wrapping_mul(native_build_time::hw_timeout_multiplier().map_err(CallbackFailure::new)?);
        let _posted = crate::native_message::send_to_handler_delayed(message.as_raw(),
            self.outward_handler()?.into_owned_native_handle(), i64::from(timeout))
            .map_err(|error| CallbackFailure::from_owned_handle(error))?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .active_surface_sync_group.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    unsafe fn run_added_to_sync(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.num_paused_for_sync > 0 { fields.num_paused_for_sync -= 1; }
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).num_paused_for_sync == 0 {
            self.handler.remove_messages(37);
            if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_traversal {
                self.schedule_traversals()?;
            }
        }
        Ok(())
    }
    pub(super) unsafe fn paused_for_sync_timeout(&self) -> Result<(), CallbackFailure> {
        let tag = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag.clone();
        let _written = native_log_println::println(6, &tag, &units("Timedout waiting to unpause for sync"));
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).num_paused_for_sync = 0;
        self.schedule_traversals()
    }

    pub(super) unsafe fn report_draw_finished(&self, transaction: Option<TransactionReference>, seq_id: i32)
        -> Result<(), CallbackFailure> {
        self.window_diag("reportDrawFinished.enter", format_args!(
            "seq_id={seq_id} transaction_present={}", transaction.is_some()), None);
        if native_trace_client::is_tag_enabled(TRACE_VIEW) {
            let mut name = units("reportDrawFinished ");
            name.extend_from_slice(&self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag);
            name.extend(units(&format!(" seqId={seq_id}")));
            native_trace_client::instant_utf16(TRACE_VIEW, Some(&name));
        }
        let result = (|| {
            match self.finish_drawing(transaction.clone(), seq_id) {
                Ok(()) => Ok(()),
                Err(error) if native_binder_death::is_remote_callback_failure(&error) => {
                    let tag = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag.clone();
                    let readout = crate::native_handler_runtime_owner::borrowed_failure_exception_readout(
                        error.borrowed_native_handle());
                    crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                        &tag, &units("Unable to report draw finished"), readout)
                        .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                    if let Some(transaction) = &transaction {
                        transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner).apply();
                    }
                    Ok(())
                },
                Err(error) => Err(error),
            }
        })();
        // Original finally even after Log.e/apply/finishDrawing throws.
        if let Some(transaction) = transaction {
            transaction.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
        }
        self.window_diag("reportDrawFinished.return", format_args!("seq_id={seq_id} ok={}", result.is_ok()), result.as_ref().err());
        result
    }
}
