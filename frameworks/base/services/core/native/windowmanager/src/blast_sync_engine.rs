// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original WMS BLASTSyncEngine, shared by ATMS and the organizer's legacy WCTs.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::wms_instance::WindowManagerService;
use crate::native_activity_task_manager::{ActivityTaskSyncEngine, ActivityTaskSyncGroup,
    ActivityTaskSyncIdleListener, ActivityTaskSyncMember, ActivityTaskSyncTransactionListener};
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, Handler,
    HandlerError, MessageOptions, TypedEventDispatcher};
use native_framework::native_surface_control_client::{Transaction, TransactionCommittedListener,
    sdk_transaction::TransactionObject};
use std::sync::{Arc, Mutex, Weak};

const TRACE_TAG: u64 = 1 << 5;
const TIMEOUT_MS: u64 = 5000;
type SyncRunnable = dyn Fn() -> Result<(), CallbackFailure> + Send + Sync;

struct PendingSyncSet { start: Arc<SyncRunnable>, apply: Arc<SyncRunnable> }
struct GroupState {
    ready: bool,
    sync_method: i32,
    ignore_indirect_members: bool,
    members: Vec<Arc<dyn ActivityTaskSyncMember>>,
    dependencies: Vec<Arc<SyncGroup>>,
    orphan_transaction: Option<Arc<Mutex<Option<Transaction>>>>,
}
struct SyncGroup {
    self_reference: Weak<Self>,
    engine: Weak<BlastSyncEngine>,
    id: i32,
    listener: Arc<dyn ActivityTaskSyncTransactionListener>,
    timeout: CallbackToken,
    trace_name: Option<String>,
    state: Mutex<GroupState>,
}
struct SyncState {
    next_sync_id: i32,
    active_syncs: Vec<Arc<SyncGroup>>,
    pending_sync_sets: Vec<PendingSyncSet>,
    on_idle_listeners: Vec<Arc<SyncRunnable>>,
    tmp_finish_queue: Vec<Arc<SyncGroup>>,
    tmp_fringe: Vec<Arc<SyncGroup>>,
}
pub(in crate::window_manager) struct BlastSyncEngine {
    self_reference: Weak<Self>,
    service: Weak<WindowManagerService>,
    handler: Handler,
    state: Mutex<SyncState>,
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected,
        "The original WMS BLAST sync owner retired"))
}
fn illegal_state(message: String) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec()))
}
fn same_member(a: &Arc<dyn ActivityTaskSyncMember>, b: &Arc<dyn ActivityTaskSyncMember>) -> bool {
    a.sync_identity() == b.sync_identity()
}
fn original_group(group: &dyn ActivityTaskSyncGroup) -> Result<Arc<SyncGroup>, CallbackFailure> {
    group.as_any().downcast_ref::<SyncGroup>()
        .and_then(|group| group.self_reference.upgrade()).ok_or_else(retired)
}
fn proto(hash: i32, args: Vec<Vec<u16>>) -> Result<(), CallbackFailure> {
    native_framework::native_protolog_owner::verbose_wm_debug_sync_engine_strings(hash,
        &args.iter().map(|value| Some(value.as_slice())).collect::<Vec<_>>())
}
fn proto_enabled() -> bool {
    native_framework::native_protolog_owner::wm_debug_sync_engine_enabled()
}
fn decimal(value: i32) -> Vec<u16> { value.to_string().to_utf16_vec() }
fn slog(priority: i32, message: Vec<u16>) -> Result<(), CallbackFailure> {
    let tag = "BLASTSyncEngine".to_utf16_vec();
    let mut output = 0;
    let call = match priority {
        4 => native_framework::native_log_output::native_slog_sdk_info,
        5 => native_framework::native_log_output::native_slog_sdk_warning,
        _ => native_framework::native_log_output::native_slog_sdk_error,
    };
    let error = unsafe { call(tag.as_ptr(), tag.len(), message.as_ptr(), message.len(), &mut output) };
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
fn text(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn members_string(members: &[Arc<dyn ActivityTaskSyncMember>]) -> Result<Vec<u16>, CallbackFailure> {
    let mut result = text("{");
    for (index, member) in members.iter().enumerate() {
        if index != 0 { result.extend(text(", ")); }
        result.extend(member.sync_object_to_string()?);
    }
    result.extend(text("}")); Ok(result)
}
impl ActivityTaskSyncGroup for SyncGroup {
    fn sync_id(&self) -> i32 { self.id }
    fn sync_method(&self) -> i32 {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sync_method
    }
    fn orphan_transaction(&self) -> Arc<Mutex<Option<Transaction>>> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.orphan_transaction.get_or_insert_with(||
            Arc::new(Mutex::new(Some(Transaction::new())))).clone()
    }
    fn as_any(&self) -> &dyn std::any::Any { self }
}
impl SyncGroup {
    fn engine(&self) -> Result<Arc<BlastSyncEngine>, CallbackFailure> {
        self.engine.upgrade().ok_or_else(retired)
    }
    fn this(&self) -> Result<Arc<Self>, CallbackFailure> {
        self.self_reference.upgrade().ok_or_else(retired)
    }
    fn object_to_string(&self) -> Vec<u16> {
        text(&format!("com.android.server.wm.BLASTSyncEngine$SyncGroup@{:x}",
            self as *const Self as usize as u32))
    }
    fn members(&self) -> Vec<Arc<dyn ActivityTaskSyncMember>> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).members.clone()
    }
    fn dependencies(&self) -> Vec<Arc<Self>> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dependencies.clone()
    }
    fn is_ignoring(&self, member: &dyn ActivityTaskSyncMember) -> Result<bool, CallbackFailure> {
        if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ignore_indirect_members
            || member.is_sync_window_state() { return Ok(false); }
        Ok(member.own_sync_group()?.map_or(true, |group| group.sync_id() != self.id))
    }
    fn add_to_sync(&self, member: Arc<dyn ActivityTaskSyncMember>) -> Result<(), CallbackFailure> {
        if self.members().iter().any(|other| same_member(other, &member)) { return Ok(()); }
        if proto_enabled() {
            proto(-1973119651, vec![decimal(self.id), member.sync_object_to_string()?])?;
        }
        let dependency = member.inherited_sync_group()?.as_deref().map(original_group).transpose()?;
        if let Some(dependency) = dependency.filter(|group| group.id != self.id) {
            if !dependency.is_ignoring(member.as_ref())? {
                slog(5, text(&format!("SyncGroup {} conflicts with {}: Making {} depend on {}",
                    self.id, dependency.id, self.id, dependency.id)))?;
                if !self.dependencies().iter().any(|group| Arc::ptr_eq(group, &dependency)) {
                    if dependency.depends_on(self)? {
                        let mut message = text(&format!(" Detected dependency cycle between {} and {}: Moving ",
                            self.id, dependency.id));
                        message.extend(member.sync_object_to_string()?);
                        message.extend(text(&format!(" to {}", self.id)));
                        slog(5, message)?;
                        if let Some(previous) = member.own_sync_group()? {
                            let previous = original_group(previous.as_ref())?;
                            previous.remove_member(&member);
                            self.insert_member(member.clone());
                            member.set_sync_group(self.this()?, true)?;
                        } else { member.set_sync_group(self.this()?, false)?; }
                    } else {
                        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                            .dependencies.push(dependency);
                    }
                }
                member.prepare_sync()?;
                if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ready {
                    self.engine()?.service()?.request_traversal_locked()?;
                }
                return Ok(());
            }
        }
        self.insert_member(member.clone());
        member.set_sync_group(self.this()?, false)?;
        member.prepare_sync()?;
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ready {
            self.engine()?.service()?.request_traversal_locked()?;
        }
        Ok(())
    }
    fn insert_member(&self, member: Arc<dyn ActivityTaskSyncMember>) {
        // ArraySet orders signed hashes; equal-hash unequal objects append to the collision run.
        let hash = member.sync_identity_hash();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let index = state.members.iter().position(|other| other.sync_identity_hash() > hash)
            .unwrap_or(state.members.len());
        state.members.insert(index, member);
    }
    fn remove_member(&self, member: &Arc<dyn ActivityTaskSyncMember>) {
        let removed = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.members.iter().position(|other| same_member(other, member))
                .map(|index| state.members.remove(index))
        };
        drop(removed);
    }
    fn depends_on(&self, other: &SyncGroup) -> Result<bool, CallbackFailure> {
        if self.dependencies().is_empty() { return Ok(false); }
        let engine = self.engine()?;
        {
            let mut state = engine.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.tmp_fringe.clear();
            state.tmp_fringe.push(self.this()?);
        }
        let mut head = 0;
        loop {
            let next = engine.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .tmp_fringe.get(head).cloned();
            let Some(next) = next else { break; };
            if next.id == other.id {
                engine.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tmp_fringe.clear();
                return Ok(true);
            }
            for dependency in next.dependencies() {
                let mut state = engine.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if !state.tmp_fringe.iter().any(|item| Arc::ptr_eq(item, &dependency)) {
                    state.tmp_fringe.push(dependency);
                }
            }
            head += 1;
        }
        engine.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tmp_fringe.clear();
        Ok(false)
    }
    fn set_ready(&self, ready: bool) -> Result<bool, CallbackFailure> {
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ready == ready {
            return Ok(false);
        }
        if proto_enabled() { proto(-874087484, vec![decimal(self.id), text(if ready { "true" } else { "false" })])?; }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ready = ready;
        if ready { self.engine()?.service()?.request_traversal_locked()?; }
        Ok(true)
    }
    fn try_finish(&self) -> Result<bool, CallbackFailure> {
        if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ready { return Ok(false); }
        if proto_enabled() { proto(966569777, vec![decimal(self.id), members_string(&self.members())?])?; }
        let dependencies = self.dependencies();
        if !dependencies.is_empty() {
            if proto_enabled() {
                let mut string = text("[");
                for (index, group) in dependencies.iter().enumerate() {
                    if index != 0 { string.extend(text(", ")); }
                    string.extend(group.object_to_string());
                }
                string.extend(text("]"));
                proto(1820873642, vec![decimal(self.id), string])?;
            }
            return Ok(false);
        }
        let count = self.members().len();
        for index in (0..count).rev() {
            let member = self.members().get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if !member.is_sync_finished(self)? {
                if proto_enabled() { proto(-230587670, vec![decimal(self.id), member.sync_object_to_string()?])?; }
                return Ok(false);
            }
        }
        self.finish_now()?; Ok(true)
    }
    fn finish_now(&self) -> Result<(), CallbackFailure> {
        let engine = self.engine()?;
        if let Some(name) = &self.trace_name {
            native_framework::native_trace_client::async_trace_end(TRACE_TAG, Some(name), self.id);
        }
        if proto_enabled() { proto(-1905191109, vec![decimal(self.id)])?; }
        let merged = TransactionObject::new(Transaction::new());
        {
            let orphan = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .orphan_transaction.clone();
            if let Some(orphan) = orphan {
                let mut orphan = crate::window_manager::display_area::PendingTransactionLease::new(orphan)
                    .map_err(|detail| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, detail)))?;
                merged.with_transaction(|transaction| { transaction.merge(orphan.transaction()); });
            }
            // Keep the same original orphan wrapper after merge empties its native transaction.
        }
        let members = self.members();
        for member in &members {
            merged.with_transaction(|transaction| member.finish_sync(transaction, self, false))?;
        }
        let mut awaiting = Vec::new();
        for member in &members { member.wait_for_sync_commit(&mut awaiting)?; }
        let callback = Arc::new(CommitCallback { service: engine.service()?,
            handler: engine.handler.clone(), timeout: CallbackToken::new(), ran: Mutex::new(false),
            awaiting: Mutex::new(awaiting), merged: merged.clone() });
        merged.with_transaction(|transaction| transaction.add_transaction_committed_listener(callback.clone()))?;
        let timeout_callback = callback.clone();
        engine.post(TIMEOUT_MS, Some(callback.timeout), Arc::new(move || timeout_callback.run_timeout()))?;
        native_framework::native_trace_client::trace_begin(TRACE_TAG, Some("onTransactionReady"));
        self.listener.on_transaction_ready(self.id, merged)?;
        native_framework::native_trace_client::trace_end(TRACE_TAG);
        let removed = {
            let mut state = engine.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.active_syncs.iter().position(|group| group.id == self.id)
                .map(|index| state.active_syncs.remove(index))
        };
        drop(removed);
        engine.handler.remove_callbacks(self.timeout, None);
        let pending = {
            let mut state = engine.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.active_syncs.is_empty() && !state.pending_sync_sets.is_empty() {
                Some(state.pending_sync_sets.remove(0))
            } else { None }
        };
        if let Some(pending) = pending {
            if proto_enabled() { proto(1730300180, Vec::new())?; }
            (pending.start)()?;
            if !engine.has_active_sync() {
                return Err(illegal_state("Pending Sync Set didn't start a sync.".into()));
            }
            let service = engine.service()?;
            engine.post(0, None, Arc::new(move || {
                service.global_lock_for_animator()?.with_lock(|| (pending.apply)())
            }))?;
        }
        let count = engine.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).on_idle_listeners.len();
        for index in (0..count).rev() {
            if engine.has_active_sync() { break; }
            let listener = engine.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .on_idle_listeners.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            listener()?;
        }
        Ok(())
    }
    fn on_timeout(&self) -> Result<(), CallbackFailure> {
        let engine = self.engine()?;
        if !engine.active().iter().any(|group| group.id == self.id) { return Ok(()); }
        let mut all_finished = true;
        let count = self.members().len();
        for index in (0..count).rev() {
            let member = self.members().get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if !member.is_sync_finished(self)? {
                all_finished = false;
                let mut message = text("Unfinished container: "); message.extend(member.sync_object_to_string()?);
                slog(4, message)?;
            }
        }
        for dependency in self.dependencies().into_iter().rev() {
            all_finished = false;
            slog(4, text(&format!("Unfinished dependency: {}", dependency.id)))?;
        }
        if all_finished && !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ready {
            slog(5, text(&format!("Sync group {} timed-out because not ready. If you see this, please file a bug.", self.id)))?;
        }
        self.finish_now()?;
        engine.remove_from_dependencies(self.id)
    }
}

struct PostedWork { work: Arc<SyncRunnable>, service: Arc<WindowManagerService> }
impl TypedEventDispatcher<()> for PostedWork {
    fn dispatch(&self, event: ()) { self.try_dispatch(event).expect("BLAST sync Runnable failure"); }
    fn try_dispatch(&self, (): ()) -> Result<(), CallbackFailure> {
        (self.work)()
    }
}
struct CommitCallback {
    service: Arc<WindowManagerService>,
    handler: Handler,
    timeout: CallbackToken,
    ran: Mutex<bool>,
    awaiting: Mutex<Vec<Arc<dyn ActivityTaskSyncMember>>>,
    merged: Arc<TransactionObject>,
}
impl CommitCallback {
    fn on_committed(&self, transaction: Arc<TransactionObject>) -> Result<(), CallbackFailure> {
        self.service.global_lock_for_animator()?.with_lock(|| {
            if *self.ran.lock().unwrap_or_else(std::sync::PoisonError::into_inner) { return Ok(()); }
            self.handler.remove_callbacks(self.timeout, None);
            *self.ran.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
            let count = self.awaiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in 0..count {
                let member = self.awaiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                transaction.with_transaction(|transaction| member.on_sync_committed(transaction))?;
            }
            transaction.with_transaction(Transaction::apply);
            let retired = std::mem::take(&mut *self.awaiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
            drop(retired);
            Ok(())
        })
    }
    fn run_timeout(&self) -> Result<(), CallbackFailure> {
        native_framework::native_trace_client::trace_begin(TRACE_TAG, Some("onTransactionCommitTimeout"));
        slog(6, text("WM sent Transaction to organized, but never received commit callback. Application ANR likely to follow."))?;
        native_framework::native_trace_client::trace_end(TRACE_TAG);
        self.service.global_lock_for_animator()?.with_lock(|| {
            let transaction = if self.merged.with_transaction(|transaction| !transaction.borrowed_native_handle().is_null()) {
                self.merged.clone()
            } else { TransactionObject::new(Transaction::new()) };
            self.on_committed(transaction)
        })
    }
}
impl TransactionCommittedListener for CommitCallback {
    unsafe fn on_transaction_committed(&self) -> Result<(), CallbackFailure> {
        self.on_committed(TransactionObject::new(Transaction::new()))
    }
    fn source_roots(&self) -> Result<Vec<native_framework::native_application_abi::SourceLease>, CallbackFailure> {
        // This callback is original resident services.jar code, retained through the
        // SystemServer artifact's existing DT_NEEDED root, not an unloadable APP image.
        Ok(Vec::new())
    }
}

impl BlastSyncEngine {
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>, handler: &Handler) -> Arc<Self> {
        Arc::new_cyclic(|self_reference: &Weak<Self>| Self {
            self_reference: self_reference.clone(), service: Arc::downgrade(service),
            handler: handler.clone(), state: Mutex::new(SyncState { next_sync_id: 0,
                active_syncs: Vec::new(), pending_sync_sets: Vec::new(), on_idle_listeners: Vec::new(),
                tmp_finish_queue: Vec::new(), tmp_fringe: Vec::new() }),
        })
    }
    fn service(&self) -> Result<Arc<WindowManagerService>, CallbackFailure> {
        self.service.upgrade().ok_or_else(retired)
    }
    fn active(&self) -> Vec<Arc<SyncGroup>> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).active_syncs.clone()
    }
    fn group(&self, id: i32) -> Result<Arc<SyncGroup>, CallbackFailure> {
        self.active().into_iter().find(|group| group.id == id)
            .ok_or_else(|| illegal_state(format!("SyncGroup is not started yet id={}", id)))
    }
    fn post(&self, delay: u64, token: Option<CallbackToken>, work: Arc<SyncRunnable>)
        -> Result<(), CallbackFailure> {
        let service = self.service()?;
        let queued = self.handler.typed(Arc::new(PostedWork { work, service: service.clone() }));
        match queued.send_delayed((), delay, MessageOptions { callback_token: token, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // original ignored post(false)
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    pub(in crate::window_manager) fn has_active_sync(&self) -> bool { !self.active().is_empty() }
    pub(in crate::window_manager) fn add_on_idle_listener(&self, listener: Arc<SyncRunnable>) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).on_idle_listeners.push(listener);
    }
    fn remove_from_dependencies(&self, id: i32) -> Result<(), CallbackFailure> {
        let mut any_change = false;
        for group in self.active() {
            let removed = {
                let mut state = group.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.dependencies.iter().position(|group| group.id == id).map(|index| state.dependencies.remove(index))
            };
            if removed.is_some() && group.dependencies().is_empty() { any_change = true; }
            drop(removed);
        }
        if any_change { self.service()?.request_traversal_locked()?; }
        Ok(())
    }
    pub(in crate::window_manager) fn on_surface_placement(&self) -> Result<(), CallbackFailure> {
        let active = self.active();
        if active.is_empty() { return Ok(()); }
        let mut visits = (active.len() + 1) * active.len() / 2;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tmp_finish_queue.extend(active);
        loop {
            let group = {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.tmp_finish_queue.is_empty() { None } else { Some(state.tmp_finish_queue.remove(0)) }
            };
            let Some(group) = group else { break; };
            if visits == 0 {
                slog(6, text("Trying to finish more syncs than theoretically possible. This should never happen. Most likely a dependency cycle wasn't detected."))?;
            }
            visits = visits.saturating_sub(1);
            let Some(index) = self.active().iter().position(|candidate| candidate.id == group.id) else { continue; };
            if !group.try_finish()? { continue; }
            let mut insert_at = 0;
            for (other_index, other) in self.active().into_iter().enumerate() {
                let removed = {
                    let mut state = other.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    state.dependencies.iter().position(|candidate| candidate.id == group.id)
                        .map(|index| state.dependencies.remove(index))
                };
                let changed = removed.is_some();
                drop(removed);
                if !changed || other_index >= index || !other.dependencies().is_empty() { continue; }
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .tmp_finish_queue.insert(insert_at, other);
                insert_at += 1;
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn cancel_member(group: &dyn ActivityTaskSyncGroup,
        member: &Arc<dyn ActivityTaskSyncMember>) -> Result<(), CallbackFailure> {
        original_group(group)?.remove_member(member); Ok(())
    }
    pub(in crate::window_manager) fn orphan_transaction(group: &dyn ActivityTaskSyncGroup)
        -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        let group = original_group(group)?;
        let mut state = group.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(state.orphan_transaction.get_or_insert_with(||
            Arc::new(Mutex::new(Some(Transaction::new())))).clone())
    }
    pub(in crate::window_manager) fn group_is_ignoring(group: &dyn ActivityTaskSyncGroup,
        member: &dyn ActivityTaskSyncMember) -> Result<bool, CallbackFailure> {
        original_group(group)?.is_ignoring(member)
    }
}
impl ActivityTaskSyncEngine for BlastSyncEngine {
    fn add_on_idle_listener(&self, listener: ActivityTaskSyncIdleListener) -> Result<(), CallbackFailure> {
        BlastSyncEngine::add_on_idle_listener(self, listener); Ok(())
    }
    fn prepare_sync_set(&self, listener: Arc<dyn ActivityTaskSyncTransactionListener>, name: &str)
        -> Result<Arc<dyn ActivityTaskSyncGroup>, CallbackFailure> {
        let id = {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let id = state.next_sync_id; state.next_sync_id = state.next_sync_id.wrapping_add(1); id
        };
        let trace_name = if native_framework::native_trace_client::is_tag_enabled(TRACE_TAG) {
            let name = format!("{}SyncGroupReady", name);
            native_framework::native_trace_client::async_trace_begin(TRACE_TAG, Some(&name), id); Some(name)
        } else { None };
        Ok(Arc::new_cyclic(|self_reference: &Weak<SyncGroup>| SyncGroup {
            self_reference: self_reference.clone(), engine: self.self_reference.clone(), id, listener,
            timeout: CallbackToken::new(), trace_name, state: Mutex::new(GroupState { ready: false,
                sync_method: 1, // BLASTSyncEngine.METHOD_BLAST
                ignore_indirect_members: false, members: Vec::new(), dependencies: Vec::new(),
                orphan_transaction: None }),
        }))
    }
    fn start_sync_set(&self, group: Arc<dyn ActivityTaskSyncGroup>) -> Result<(), CallbackFailure> {
        let group = original_group(group.as_ref())?;
        if self.has_active_sync() {
            slog(6, text(&format!("SyncGroup {}: Started when there is other active SyncGroup", group.id)))?;
        }
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).active_syncs.push(group.clone());
        group.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ignore_indirect_members = false;
        if proto_enabled() {
            proto(-1828118576, vec![decimal(group.id), Vec::new(), group.listener.object_to_string()?])?;
        }
        let token = group.timeout;
        self.post(TIMEOUT_MS, Some(token), Arc::new(move || {
            slog(5, text(&format!("Sync group {} timeout", group.id)))?;
            let service = group.engine()?.service()?;
            service.global_lock_for_animator()?.with_lock(|| group.on_timeout())
        }))
    }
    fn has_active_sync(&self) -> bool { BlastSyncEngine::has_active_sync(self) }
    fn queue_sync_set(&self, start: ActivityTaskSyncIdleListener, apply: ActivityTaskSyncIdleListener)
        -> Result<(), CallbackFailure> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_sync_sets.push(PendingSyncSet { start, apply }); Ok(())
    }
    fn add_to_sync_set(&self, id: i32, member: Arc<dyn ActivityTaskSyncMember>)
        -> Result<(), CallbackFailure> { self.group(id)?.add_to_sync(member) }
    fn set_sync_ready(&self, id: i32) -> Result<(), CallbackFailure> {
        self.set_sync_ready_state(id, true)
    }
    fn set_sync_method(&self, id: i32, method: i32) -> Result<(), CallbackFailure> {
        let group = self.group(id)?;
        let mut state = group.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.members.is_empty() {
            return Err(illegal_state("Cannot change sync method after adding members".to_owned()));
        }
        state.sync_method = method;
        Ok(())
    }
    fn set_sync_ready_state(&self, id: i32, ready: bool) -> Result<(), CallbackFailure> {
        self.group(id)?.set_ready(ready)?; Ok(())
    }
    fn abort_sync_set(&self, id: i32) -> Result<(), CallbackFailure> {
        let group = self.active().into_iter().find(|group| group.id == id);
        group.map_or(Ok(()), |group| group.finish_now())
    }
    fn process_ready_syncs(&self) -> Result<(), CallbackFailure> {
        self.on_surface_placement()
    }
}
