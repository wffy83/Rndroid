// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WOC applySyncTransaction and selected root-task Change/HierarchyOp path.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::transition::Transition;
use super::WindowOrganizerController;
use crate::native_activity_task_manager::{ActivityTaskSyncEngine, ActivityTaskTransitionDisplay,
    ActivityTaskSyncTransactionListener, WindowOrganizerDisplayArea, WindowOrganizerTask};
use native_framework::native_activity_task_manager_framework::window_transaction_callback::TransactionCallbackReference;
use native_framework::native_binder_death::failure::status_to_callback_failure;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_surface_control_client::sdk_transaction::TransactionObject;
use native_framework::native_window_container_transaction::{WindowContainerTransaction,
    Change, HierarchyOp, CHANGE_FORCE_TRANSLUCENT, HIERARCHY_OP_TYPE_REORDER, HIERARCHY_OP_TYPE_REPARENT,
    HIERARCHY_OP_TYPE_SET_ADJACENT_ROOTS, HIERARCHY_OP_TYPE_SET_LAUNCH_ADJACENT_FLAG_ROOT,
    HIERARCHY_OP_TYPE_PENDING_INTENT, HIERARCHY_OP_TYPE_RESTORE_TRANSIENT_ORDER};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
struct CallerInfo { _pid: i32, _uid: i32 }
enum ChangedContainer {
    Task(Arc<dyn WindowOrganizerTask>),
    Area(Arc<dyn WindowOrganizerDisplayArea>),
}
impl ChangedContainer {
    fn same_container(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Task(first), Self::Task(second)) => same_task(first, second),
            (Self::Area(first), Self::Area(second)) => Arc::ptr_eq(first, second),
            _ => false,
        }
    }

    fn identity_hash(&self) -> i32 {
        match self {
            Self::Task(task) => task.sync_identity_hash(),
            Self::Area(area) => area.organizer_identity_hash(),
        }
    }

    fn ensure_activity_configuration(&self) -> Result<(), CallbackFailure> {
        match self {
            Self::Task(task) => task.organizer_ensure_activity_configuration(),
            Self::Area(area) => area.organizer_ensure_activity_configuration(),
        }
    }
}

const CLIENT_CONFIG: i32 = 1;
const LIFECYCLE: i32 = 2;
const CONTROLLABLE_CONFIGS: i32 = 0x2000_0000 | 0x800 | 0x400 | 0x2000 | 0x1000;
const CONTROLLABLE_WINDOWS: i32 = 1 | 2;
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn same_task(first: &Arc<dyn WindowOrganizerTask>, second: &Arc<dyn WindowOrganizerTask>) -> bool {
    std::ptr::eq(Arc::as_ptr(first).cast::<()>(), Arc::as_ptr(second).cast::<()>())
}
fn log(priority: i32, message: Vec<u16>) -> Result<(), CallbackFailure> {
    let tag: Vec<u16> = "WindowOrganizerController".to_utf16_vec();
    let mut result = 0;
    let call = if priority == 5 { native_framework::native_log_output::native_slog_sdk_warning }
        else { native_framework::native_log_output::native_slog_sdk_error };
    let failure = unsafe { call(tag.as_ptr(), tag.len(), message.as_ptr(), message.len(), &mut result) };
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
fn task_message(prefix: &str, task: Option<&Arc<dyn WindowOrganizerTask>>) -> Result<Vec<u16>, CallbackFailure> {
    let mut result: Vec<u16> = prefix.to_utf16_vec();
    match task {
        Some(task) => result.extend(task.sync_object_to_string()?),
        None => result.extend("null".encode_utf16()),
    }
    Ok(result)
}
fn log_detached_display_area(area: &dyn WindowOrganizerDisplayArea) -> Result<(), CallbackFailure> {
    let mut message = "Attempt to operate on detached container: ".to_utf16_vec();
    message.extend(area.organizer_name()?);
    log(6, message)
}

fn proto(hash: i32, id: i32) -> Result<(), CallbackFailure> {
    if native_framework::native_protolog_owner::wm_debug_window_organizer_enabled() {
        native_framework::native_protolog_owner::verbose_wm_debug_window_organizer_strings(
            hash, &[Some(&id.to_string().to_utf16_vec())])?;
    }
    Ok(())
}
impl WindowOrganizerController {
    pub(in crate::native_activity_task_manager) fn start_new_transition_original(&self, transition_type: i32,
        transaction: Option<Arc<WindowContainerTransaction>>) -> Result<Option<binder::SpIBinder>, CallbackFailure> {
        let service = self.service_for_organizer()?;
        service.enforce_task_permission("startTransition()")?;
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let caller = CallerInfo { _pid: caller.calling_pid(), _uid: caller.calling_uid() as i32 };
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global_lock.enter_monitor();
        let controller = self.transition_controller();
        if !controller.is_shell_transitions_enabled() {
            log(5, "Using shell transitions API for legacy transitions.".to_utf16_vec())?;
            let transaction = transaction.ok_or_else(|| native_throwable_sdk::illegal_argument_message(
                Some(&"Can't use legacy transitions in compatibility mode with no WCT.".to_utf16_vec())))?;
            self.apply_transaction(&transaction, -1, caller, false)?;
            return Ok(None);
        }
        if transition_type < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Can't create transition with no type".to_utf16_vec())));
        }
        let display = self.organizer_transition_display(transaction.as_deref())?;
        let owner = self.self_reference.clone();
        controller.start_organizer_transition(transition_type, display, Arc::new(move |transition, deferred| {
            if let Some(transaction) = &transaction {
                let owner = owner.upgrade().ok_or_else(super::owner_retired)?;
                owner.apply_transaction_with_transition(transaction, -1, caller, deferred, Some(transition))?;
                transition.set_ready(true)?;
            }
            Ok(())
        })).map(Some)
    }

    fn organizer_transition_display(&self, transaction: Option<&WindowContainerTransaction>)
        -> Result<Arc<dyn ActivityTaskTransitionDisplay>, CallbackFailure> {
        let mut display = None;
        if let Some(transaction) = transaction {
            let wm = self.wm_for_transaction()?;
            let changes = transaction.changes();
            let operations = transaction.hierarchy_operations();
            let tokens = changes.iter().map(|(token, _)| token).chain(operations.iter().flat_map(|hop|
                hop.container.iter().chain(hop.reparent.iter())));
            for token in tokens {
                if wm.window_organizer_display_area(token)?.is_some() {
                    return Err(unpaired("A display area transition requires its live collection group"));
                }
                let Some(task) = wm.window_organizer_task(token)? else { continue; };
                if !task.organizer_is_attached()? { continue; }
                let id = task.organizer_activity_task()?.transition_participant()?.transition_display_id()?;
                match display {
                    Some(current) if current != id => return Err(unpaired("Window organizer transition spans displays")),
                    None => display = Some(id),
                    _ => {}
                }
            }
        }
        self.service_for_organizer()?.root_for_task_organizer()?
            .display_for_activity_start_transition(display.unwrap_or(0))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::native_activity_task_manager) fn start_transition_original(&self, token: Option<&binder::SpIBinder>,
        transaction: Option<Arc<WindowContainerTransaction>>) -> Result<(), CallbackFailure> {
        let service = self.service_for_organizer()?;
        service.enforce_task_permission("startTransition()")?;
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let caller = CallerInfo { _pid: caller.calling_pid(), _uid: caller.calling_uid() as i32 };
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global_lock.enter_monitor();
        let controller = self.transition_controller();
        let token = token.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let current = controller.fields_for_transition().collecting.clone()
            .filter(|candidate| &candidate.token == token);
        if let Some(current) = &current {
            current.mark_started()?;
        } else if !controller.fields_for_transition().playing.contains_key(token) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Can't create transition with no type".to_utf16_vec())));
        }
        if let Some(transaction) = transaction {
            self.apply_transaction_with_transition(&transaction, -1, caller, false, current.as_ref())?;
        } else if let Some(current) = &current {
            current.apply_display_change_if_needed()?;
        }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn finish_transition_original(&self, token: Option<&binder::SpIBinder>,
        transaction: Option<Arc<WindowContainerTransaction>>, callback: Option<&binder::SpIBinder>)
        -> Result<i32, CallbackFailure> {
        let service = self.service_for_organizer()?;
        service.enforce_task_permission("finishTransition()")?;
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let caller = CallerInfo { _pid: caller.calling_pid(), _uid: caller.calling_uid() as i32 };
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global_lock.enter_monitor();
        let controller = self.transition_controller();
        let token = token.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let sync = if let Some(callback) = callback.filter(|_| transaction.is_some()) {
            let engine = self.wm_for_transaction()?.sync_engine();
            let this = self.self_reference.upgrade().ok_or_else(super::owner_retired)?;
            let group = engine.prepare_sync_set(this, "Organizer")?;
            let id = group.sync_id();
            self.transaction_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(id, Some(TransactionCallbackReference::from_binder(callback.clone())));
            if let Err(failure) = engine.start_sync_set(group) {
                self.abort_organizer_sync(engine.as_ref(), id)?;
                return Err(failure);
            }
            Some((id, engine))
        } else { None };
        let sync_id = sync.as_ref().map_or(-1, |(id, _)| *id);
        let applied = if let Some(transaction) = transaction {
            {
                let mut state = controller.fields_for_transition();
                state.finishing = state.playing.get(token).cloned();
            }
            let applied = self.apply_transaction(&transaction, sync_id, caller, false);
            let retired = controller.fields_for_transition().finishing.take();
            drop(retired);
            applied.map(|_| ())
        } else {
            Ok(())
        };
        let finished = controller.finish_live_transition(token, false);
        let ready = sync.map_or(Ok(()), |(id, engine)| {
            if applied.is_ok() { engine.set_sync_ready(id) } else { self.abort_organizer_sync(engine.as_ref(), id) }
        });
        applied.and(finished).and(ready)?;
        Ok(sync_id)
    }

    fn abort_organizer_sync(&self, engine: &dyn ActivityTaskSyncEngine, id: i32)
        -> Result<(), CallbackFailure> {
        let retired = self.transaction_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, None);
        drop(retired);
        let result = engine.abort_sync_set(id);
        let retired = self.transaction_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id);
        drop(retired);
        result
    }

    fn wm_for_transaction(&self) -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskWindowManager>, CallbackFailure> {
        self.service_for_organizer()?.lock_state().map_err(CallbackFailure::new)?
            .window_manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn task_for_transaction(&self, binder: Option<&binder::SpIBinder>)
        -> Result<Option<Arc<dyn WindowOrganizerTask>>, CallbackFailure> {
        self.wm_for_transaction()?.window_organizer_task(
            binder.ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
    pub(in crate::native_activity_task_manager) fn apply_original(
        &self, transaction: Option<Arc<WindowContainerTransaction>>,
    ) -> Result<(), CallbackFailure> {
        let transaction = transaction.ok_or_else(|| native_throwable_sdk::illegal_argument_message(
            Some(&"Null transaction passed to applyTransaction".to_utf16_vec())))?;
        let service = self.service_for_organizer()?;
        service.enforce_task_permission("applyTransaction()")?;
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let caller = CallerInfo { _pid: caller.calling_pid(), _uid: caller.calling_uid() as i32 };
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global_lock.enter_monitor();
        self.apply_transaction(&transaction, -1, caller, false)?;
        Ok(())
    }

    pub(super) fn apply_sync_original(&self, transaction: Option<Arc<WindowContainerTransaction>>,
        callback: Option<&binder::SpIBinder>) -> Result<i32, CallbackFailure> {
        let transaction = transaction.ok_or_else(|| native_throwable_sdk::illegal_argument_message(
            Some(&"Null transaction passed to applySyncTransaction".to_utf16_vec())))?;
        let service = self.service_for_organizer()?;
        service.enforce_task_permission("applySyncTransaction()")?;
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let caller = CallerInfo { _pid: caller.calling_pid(), _uid: caller.calling_uid() as i32 };
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let _global = self.global_lock.enter_monitor();
        let Some(callback) = callback else {
            self.apply_transaction(&transaction, -1, caller, false)?;
            return Ok(-1);
        };
        let engine = self.wm_for_transaction()?.sync_engine();
        let this = self.self_reference.upgrade().ok_or_else(super::owner_retired)?;
        let group = engine.prepare_sync_set(this.clone(), "Organizer")?;
        let id = group.sync_id();
        let old = self.transaction_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id, Some(TransactionCallbackReference::from_binder(callback.clone())));
        drop(old);
        let apply_controller = this;
        let ready_engine = engine.clone();
        let apply: Arc<dyn Fn(bool) -> Result<(), CallbackFailure> + Send + Sync> = Arc::new(move |deferred| {
            apply_controller.apply_transaction(&transaction, id, caller, deferred)?;
            proto(-930893991, id)?;
            ready_engine.set_sync_ready(id)
        });
        if self.transition_controller().is_shell_transitions_enabled() {
            self.transition_controller().start_legacy_sync_or_queue(group, apply)?;
        } else if !engine.has_active_sync() {
            engine.start_sync_set(group)?;
            apply(false)?;
        } else {
            let start_engine = engine.clone();
            engine.queue_sync_set(Arc::new(move || start_engine.start_sync_set(group.clone())),
                Arc::new(move || apply(false)))?;
        }
        Ok(id)
    }
    fn apply_transaction(&self, transaction: &Arc<WindowContainerTransaction>,
        id: i32, caller: CallerInfo, deferred: bool) -> Result<i32, CallbackFailure> {
        self.apply_transaction_with_transition(transaction, id, caller, deferred, None)
    }

    fn apply_transaction_with_transition(&self, transaction: &Arc<WindowContainerTransaction>,
        id: i32, caller: CallerInfo, deferred: bool, transition: Option<&Arc<Transition>>)
        -> Result<i32, CallbackFailure> {
        let result = self.apply_transaction_body(transaction, id, caller, transition);
        if !deferred { return result; }
        match result {
            Ok(result) => Ok(result),
            Err(original) => {
                let Some(readout) = native_throwable_sdk::borrowed_readout(&original) else { return Err(original); };
                // Java catches only RuntimeException in this deferred overload.
                if !readout.operations.runtime_exception || readout.operations.java_error { return Err(original); }
                let tag = "WindowOrganizerController".to_utf16_vec();
                let message = "Failed to execute deferred applyTransaction".to_utf16_vec();
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 6, &tag, &message, readout) }
                    .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                Ok(0)
            }
        }
    }
    fn apply_transaction_body(&self, transaction: &Arc<WindowContainerTransaction>,
        id: i32, _caller: CallerInfo, transition: Option<&Arc<Transition>>) -> Result<i32, CallbackFailure> {
        proto(906215061, id)?;
        let service = self.service_for_organizer()?;
        service.defer_window_layout_for_launch()?;
        service.supervisor.set_defer_root_visibility_update(true);
        let outcome: Result<i32, CallbackFailure> = (|| {
            if let Some(transition) = transition { transition.apply_display_change_if_needed()?; }
            let mut effects = 0;
            let mut changed: Vec<ChangedContainer> = Vec::new();
            let hops = transaction.hierarchy_operations();
            let wm = self.wm_for_transaction()?;
            let engine = wm.sync_engine();
            for (token, change) in transaction.changes() {
                let (container, current_effect) = if let Some(area) = wm.window_organizer_display_area(&token)? {
                    if !area.organizer_is_attached()? {
                        log_detached_display_area(&*area)?;
                        continue;
                    }
                    if id >= 0 {
                        return Err(unpaired("WOC DisplayArea BLAST sync membership is not paired"));
                    }
                    if transition.is_some() {
                        return Err(unpaired("WOC DisplayArea transition collection is not paired"));
                    }
                    let effect = self.apply_display_area_change(&*area, &change)?;
                    (ChangedContainer::Area(area), effect)
                } else {
                    let task = self.task_for_transaction(Some(&token))?;
                    if match &task { Some(task) => !task.organizer_is_attached()?, None => true } {
                        log(6, task_message("Attempt to operate on detached container: ", task.as_ref())?)?;
                        continue;
                    }
                    let task = task.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if id >= 0 { engine.add_to_sync_set(id, task.organizer_sync_member()?)?; }
                    if let Some(transition) = transition {
                        transition.collect(task.organizer_activity_task()?.transition_participant()?, false)?;
                    }
                    let effect = self.apply_task_change(&task, &change)?;
                    (ChangedContainer::Task(task), effect)
                };
                effects |= current_effect;
                if effects & LIFECYCLE == 0 && current_effect & CLIENT_CONFIG != 0
                    && !changed.iter().any(|other| other.same_container(&container)) {
                    let hash = container.identity_hash();
                    let index = changed.iter().position(|other| other.identity_hash() > hash).unwrap_or(changed.len());
                    changed.insert(index, container);
                }
            }
            if !hops.is_empty() {
                let locked = service.lock_task_mode_state() != crate::native_activity_task_manager::LockTaskModeState::None;
                for hop in hops { effects |= self.apply_hierarchy(&hop, id, &*engine, locked, transition)?; }
            }
            // The original second changes pass still resolves/validates every container.
            // Selected Change has no boundsChangeSurfaceBounds producer; its reader/writer
            // already rejects that actual optional bit rather than pretending a null field.
            for (token, _) in transaction.changes() {
                if let Some(area) = wm.window_organizer_display_area(&token)? {
                    if !area.organizer_is_attached()? {
                        log_detached_display_area(&*area)?;
                    }
                    continue;
                }
                let task = self.task_for_transaction(Some(&token))?;
                if match &task { Some(task) => !task.organizer_is_attached()?, None => true } {
                    log(6, task_message("Attempt to operate on detached container: ", task.as_ref())?)?;
                }
            }
            if effects & LIFECYCLE != 0 {
                service.supervisor.set_defer_root_visibility_update(false);
                let root = self.wm_for_transaction()?.root_window_container();
                root.ensure_activities_visible_for_organizer()?;
                root.resume_focused_tasks_top_activities(None, None, None, false)?;
            } else if effects & CLIENT_CONFIG != 0 {
                for container in changed.into_iter().rev() {
                    container.ensure_activity_configuration()?;
                }
            }
            if effects != 0 { self.wm_for_transaction()?.request_task_organizer_traversal()?; }
            Ok(effects)
        })();
        service.supervisor.set_defer_root_visibility_update(false);
        // Original finally; a failure here replaces the pending body exception.
        service.continue_window_layout_for_launch()?;
        outcome
    }
    fn apply_display_area_change(
        &self, area: &dyn WindowOrganizerDisplayArea, change: &Mutex<Change>,
    ) -> Result<i32, CallbackFailure> {
        let mut requested = {
            let change = change.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if change.change_mask != 0 || change.windowing_mode > -1 {
                return Err(unpaired("WOC DisplayArea change beyond selected configuration fields"));
            }
            let mask = change.config_set_mask & CONTROLLABLE_CONFIGS;
            if mask == 0 {
                return Ok(0);
            }
            let mut requested = area.organizer_requested_configuration()?;
            requested.set_to_window_organizer_fields(&change.configuration, mask,
                change.window_set_mask & CONTROLLABLE_WINDOWS);
            requested
        };
        let fields = native_framework::native_configuration::ConfigurationValueFields::new(&mut requested);
        area.organizer_request_configuration(&fields)?;
        Ok(CLIENT_CONFIG)
    }

    fn apply_task_change(&self, task: &Arc<dyn WindowOrganizerTask>, change: &Arc<Mutex<Change>>)
        -> Result<i32, CallbackFailure> {
        let (mask, window_mask, window_mode) = {
            let change = change.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (change.config_set_mask & CONTROLLABLE_CONFIGS, change.window_set_mask & CONTROLLABLE_WINDOWS,
                change.windowing_mode)
        };
        let mut effects = 0;
        if mask != 0 {
            if window_mode > -1 {
                return Err(unpaired("WOC combined windowing-mode Change has no selected initial producer"));
            }
            let mut requested = task.organizer_requested_configuration()?;
            {
                let change = change.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                requested.set_to_window_organizer_fields(&change.configuration, mask, window_mask);
            }
            task.organizer_request_configuration(
                &native_framework::native_configuration::ConfigurationValueFields::new(&mut requested))?;
            effects |= CLIENT_CONFIG;
        }
        let flags = change.lock().unwrap_or_else(std::sync::PoisonError::into_inner).change_mask;
        if flags & !CHANGE_FORCE_TRANSLUCENT != 0 || window_mode > -1 {
            return Err(unpaired("WOC this nonselected Change field has no actual initial producer"));
        }
        if flags & CHANGE_FORCE_TRANSLUCENT != 0 {
            let translucent = change.lock().unwrap_or_else(std::sync::PoisonError::into_inner).force_translucent;
            task.organizer_set_force_translucent(translucent)?;
            effects = LIFECYCLE; // original assignment, not |=
        }
        if change.lock().unwrap_or_else(std::sync::PoisonError::into_inner).activity_windowing_mode > -1 {
            return Err(unpaired("WOC Activity windowing-mode Change has no actual initial producer"));
        }
        Ok(effects)
    }
    fn apply_hierarchy(&self, hop: &HierarchyOp, id: i32, engine: &dyn ActivityTaskSyncEngine,
        locked: bool, transition: Option<&Arc<Transition>>) -> Result<i32, CallbackFailure> {
        if hop.operation_type == HIERARCHY_OP_TYPE_PENDING_INTENT {
            return self.send_intent_sender(hop, transition);
        }
        if hop.operation_type == HIERARCHY_OP_TYPE_RESTORE_TRANSIENT_ORDER {
            return self.restore_transient_order(hop);
        }
        let task = self.task_for_transaction(hop.container.as_ref())?;
        match hop.operation_type {
            HIERARCHY_OP_TYPE_REPARENT | HIERARCHY_OP_TYPE_REORDER => {
                if match &task { Some(task) => !task.organizer_is_attached()?, None => true } {
                    log(6, task_message("Attempt to operate on detached container: ", task.as_ref())?)?;
                    return Ok(0);
                }
                if locked && hop.operation_type == HIERARCHY_OP_TYPE_REPARENT {
                    let mut message: Vec<u16> = "Skip applying hierarchy operation ".to_utf16_vec();
                    message.extend(hop.object_to_string()?);
                    message.extend(" while in lock task mode".encode_utf16());
                    log(5, message)?; return Ok(0);
                }
                let task = task.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if locked && self.reorder_violates_lock_task_mode(&task)? {
                    return Ok(0);
                }
                if id >= 0 { engine.add_to_sync_set(id, task.organizer_sync_member()?)?; }
                if let Some(transition) = transition {
                    if let Some(parent) = hop.reparent.as_ref() {
                        if let Some(parent) = self.task_for_transaction(Some(parent))? {
                            if parent.organizer_is_attached()? {
                                transition.collect(parent.organizer_activity_task()?.transition_participant()?, false)?;
                            }
                        }
                    }
                    transition.collect(task.organizer_activity_task()?.transition_participant()?, false)?;
                }
                self.sanitize_task_hierarchy(&task, hop)
            }
            HIERARCHY_OP_TYPE_SET_ADJACENT_ROOTS => {
                let task = task.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let other = self.task_for_transaction(hop.reparent.as_ref())?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if !task.organizer_created_by_organizer() || !other.organizer_created_by_organizer() {
                    let mut message: Vec<u16> = "setAdjacentRootsHierarchyOp: Not created by organizer root1=".to_utf16_vec();
                    message.extend(task.sync_object_to_string()?); message.extend(" root2=".encode_utf16());
                    message.extend(other.sync_object_to_string()?);
                    return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
                }
                if task.organizer_adjacent_task()?.as_ref().map_or(false, |adjacent| same_task(adjacent, &other)) {
                    return Ok(0);
                }
                task.organizer_set_adjacent_task(other)?; Ok(LIFECYCLE)
            }
            HIERARCHY_OP_TYPE_SET_LAUNCH_ADJACENT_FLAG_ROOT => {
                if match &task { Some(task) => !task.organizer_is_attached()?, None => true } {
                    log(6, task_message("Attempt to set launch adjacent to a detached container: ", task.as_ref())?)?;
                    return Ok(0);
                }
                let task = task.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if !task.organizer_created_by_organizer() {
                    return Err(native_throwable_sdk::unsupported_operation_message(Some(
                        &task_message("Cannot set non-organized task as adjacent flag root: ", Some(&task))?)));
                }
                if task.organizer_adjacent_task()?.is_none() && !hop.to_top {
                    return Err(native_throwable_sdk::unsupported_operation_message(Some(
                        &task_message("Cannot set non-adjacent task as adjacent flag root: ", Some(&task))?)));
                }
                task.organizer_set_launch_adjacent_root(hop.to_top)?; Ok(0)
            }
            _ => Err(unpaired("WOC this HierarchyOp has no selected producer")),
        }
    }

    fn restore_transient_order(&self, hop: &HierarchyOp) -> Result<i32, CallbackFailure> {
        let finishing = self.transition_controller().fields_for_transition().finishing.clone();
        let Some(finishing) = finishing else { return Ok(0); };
        let Some(container) = hop.container.as_ref() else { return Ok(0); };
        let Some(task) = self.task_for_transaction(Some(container))? else { return Ok(0); };
        let identity = task.organizer_activity_task()?.transition_participant()?.transition_identity();
        let Some(previous) = finishing.transient_restore_target(identity)? else { return Ok(0); };
        let token = previous.transition_surface_state()?.token;
        let binder = token.as_ref().map(|token| token.as_binder_original()).transpose()?;
        let Some(binder) = binder else { return Ok(0); };
        if let Some(previous) = self.task_for_transaction(Some(&binder))? {
            task.organizer_restore_transient_order(previous)?;
        }
        Ok(0)
    }

    fn send_intent_sender(&self, hop: &HierarchyOp, transition: Option<&Arc<Transition>>)
        -> Result<i32, CallbackFailure> {
        use binder::{binder_impl::Parcel, Parcelable};
        use native_framework::native_pending_intent_client::{
            PendingIntentItem, PendingIntentOptions, PendingIntentSendRequest,
        };

        let sender = hop.pending_intent.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let activity_intent = hop.activity_intent.as_ref().map(|intent|
            intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
        let service = self.service_for_organizer()?;
        if let (Some(options), Some(intent)) = (&hop.launch_options, &activity_intent) {
            let is_transient = native_framework::native_activity_options::transient_launch_requested(options)?;
            if is_transient {
                let creator = sender.info().map_err(CallbackFailure::new)?.creator_uid;
                if let Some(creator) = creator {
                    if service.is_caller_recents(creator as i32).map_err(CallbackFailure::new)? {
                        const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;
                        native_framework::native_trace_client::trace_begin(
                            TRACE_TAG_WINDOW_MANAGER, Some("startExistingRecents"));
                        let started = self.start_existing_recents(intent, options, transition);
                        native_framework::native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
                        if let Err(error) = &started {
                            native_framework::native_log_output::warning_record(
                                native_framework::native_log_output::SYSTEM, "WindowOrganizerController",
                                &format!("startExistingRecents failed: {error}"));
                        }
                        if started? { return Ok(0); }
                    }
                }
            }
        }
        let encode_failure = |error: binder::StatusCode| status_to_callback_failure(error.into());
        let fill_in = activity_intent.map(|intent| -> Result<PendingIntentItem, CallbackFailure> {
            let mut parcel = Parcel::new();
            intent.write_to_parcel(&mut parcel.borrowed()).map_err(encode_failure)?;
            let owner_payload = parcel.marshal().map_err(encode_failure)?;
            let resolved_type = intent.value.mime_type.clone();
            Ok(PendingIntentItem { intent: intent.value, owner_payload, resolved_type })
        }).transpose()?;
        let activity_options_bundle = hop.launch_options.as_ref().map(|options| {
            let mut parcel = Parcel::new();
            native_framework::native_bundle::Bundle::write_nullable(&mut parcel.borrowed(), Some(options))
                .map_err(encode_failure)?;
            parcel.marshal().map_err(encode_failure)
        }).transpose()?;
        let request = PendingIntentSendRequest {
            code: 0, fill_in, allowlist_token: None, required_permission: None,
            flags_mask: 0, flags_values: 0,
            options: PendingIntentOptions { activity_options_bundle, ..Default::default() },
        };
        let result = self.wait_async_start(move || sender.send_and_return_result(None, request, None)
            .map_err(CallbackFailure::new))?;
        if (0..=99).contains(&result) { return Ok(LIFECYCLE); }
        native_framework::native_log_output::warning_record(
            native_framework::native_log_output::SYSTEM, "WindowOrganizerController",
            &format!("PendingIntent did not start an activity (start result {result})"));
        Ok(0)
    }

    fn start_existing_recents(&self, intent: &native_framework::native_intent::ParcelledIntent,
        bundle: &native_framework::native_bundle::Bundle, transition: Option<&Arc<Transition>>)
        -> Result<bool, CallbackFailure> {
        let Some(component) = intent.value.component.as_ref() else { return Ok(false); };
        let service = self.service_for_organizer()?;
        let activity_type = if service.recent_tasks.state().recents_component().as_ref() == Some(component) {
            3 // ACTIVITY_TYPE_RECENTS
        } else {
            2 // ACTIVITY_TYPE_HOME
        };
        let Some(launch) = self.wm_for_transaction()?.organizer_existing_recents(component, activity_type)?
        else { return Ok(false); };
        let options = native_framework::native_activity_options::from_launch_bundle(bundle)?;
        let root = service.current_root_window_container()
            .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?;
        root.start_power_mode_launch_if_needed(true, &launch.activity)?;
        let guard = self.global_lock.enter_monitor();
        let metrics = &service.supervisor.metrics_logger;
        let launching = metrics.notify_activity_launching(&guard, Arc::new(Mutex::new(intent.clone())), None, -1)
            .map_err(|error| match error {
                native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure) => failure,
                other => CallbackFailure::new(other),
            })?;
        service.defer_window_layout_for_launch()?;
        let launched = (|| {
            let current = transition.cloned().or_else(||
                self.transition_controller().fields_for_transition().collecting.clone());
            if let Some(current) = current {
                let app = launch.activity.window_process().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                current.set_remote_animation_app(app.application_thread().map_err(CallbackFailure::new)?);
                let activity = launch.activity.clone().transition_participant()?;
                let task = launch.task.organizer_activity_task()?.transition_participant()?;
                current.set_transient_launch(activity, task, launch.root, launch.restore_below,
                    launch.hidden_roots, launch.visible_leaves)?;
            }
            launch.task.organizer_resume_existing_recents(&options)?;
            metrics.notify_basic_activity_launched(&guard, &launching, 2 /* START_TASK_TO_FRONT */,
                false, Some(launch.activity.metrics_record()))
        })();
        service.continue_window_layout_for_launch()?;
        launched.map(|_| true)
    }

    fn wait_async_start(&self, launch: impl FnOnce() -> Result<i32, CallbackFailure> + Send + 'static)
        -> Result<i32, CallbackFailure> {
        use native_framework::native_handler_runtime::{HandlerError, HandlerExecutor};
        use native_framework::native_monitor_client::WaitError;

        let service = self.service_for_organizer()?;
        let handler = if service.task_handler.is_current_thread() {
            self.wm_for_transaction()?.organizer_animation_handler()
        } else {
            service.task_handler.clone()
        };
        let global = service.window_manager_global_lock();
        let completion = Arc::new(Mutex::new(None));
        let result = completion.clone();
        let notify = global.clone();
        HandlerExecutor::new(&handler).execute_fallible(move || {
            let status = match launch() {
                Ok(status) => status,
                Err(failure) => {
                    native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                        "WindowOrganizerController", &format!("Activity start failed: {failure}"));
                    -96 // START_CANCELED
                }
            };
            *result.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(status);
            notify.notify_all();
            Ok(())
        }).map_err(|error| match error {
            HandlerError::CallbackFailed(failure) => failure,
            other => CallbackFailure::new(other),
        })?;
        loop {
            if let Some(status) = *completion.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
                return Ok(status);
            }
            match global.wait_millis(0) {
                Ok(()) | Err(WaitError::Interrupted) => {}
                Err(WaitError::InvalidTimeout) => return Err(native_throwable_sdk::illegal_argument_message(None)),
            }
        }
    }
    fn reorder_violates_lock_task_mode(&self, task: &Arc<dyn WindowOrganizerTask>)
        -> Result<bool, CallbackFailure> {
        let service = self.service_for_organizer()?;
        let parent = task.organizer_parent_task()?;
        let mut blocked = service.lock_task_blocks_existing_task(&task.organizer_activity_task()?)?;
        if !blocked {
            if let Some(parent) = &parent {
                blocked = service.lock_task_blocks_existing_task(&parent.organizer_activity_task()?)?;
            }
        }
        if blocked {
            let mut message = task_message(
                "Can't support the operation since in lock task mode violation. Task: ", Some(task))?;
            if let Some(parent) = &parent {
                message.extend(" Parent : ".encode_utf16());
                message.extend(parent.sync_object_to_string()?);
            }
            log(5, message)?;
        }
        Ok(blocked)
    }
    fn sanitize_task_hierarchy(&self, task: &Arc<dyn WindowOrganizerTask>, hop: &HierarchyOp)
        -> Result<i32, CallbackFailure> {
        if !task.organizer_has_display()? {
            log(5, task_message("Container is no longer attached: ", Some(task))?)?;
            return Ok(0);
        }
        if hop.operation_type == HIERARCHY_OP_TYPE_REORDER {
            task.organizer_reorder(hop.to_top)?;
            return Ok(LIFECYCLE);
        }
        if !task.organizer_is_root_task()
            && !task.organizer_parent_task()?.map_or(false, |parent| parent.organizer_created_by_organizer()) {
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &task_message("Reparenting leaf Tasks is not supported now. ", Some(task))?)));
        }
        let Some(parent_token) = hop.reparent.as_ref() else {
            task.organizer_reparent_to_default_area(hop.to_top)?; return Ok(LIFECYCLE);
        };
        let Some(parent) = self.task_for_transaction(Some(parent_token))? else {
            log(6, "Can't resolve parent window from token".to_utf16_vec())?; return Ok(0);
        };
        if task.organizer_parent_task()?.as_ref().map_or(false, |old| same_task(old, &parent)) {
            parent.organizer_position_root(hop.to_top)?;
        } else {
            let mode = parent.organizer_windowing_mode()?;
            if mode != 0 && mode != 1 && task.organizer_is_leaf_task()? {
                let mut message = None;
                if mode == 2 {
                    message = Some(task_message("Can't support moving a task to another PIP window... newParent=", Some(&parent))?);
                } else if !task.organizer_supports_multi_window_under(&parent)? {
                    message = Some(task_message("Can't support task that doesn't support multi-window mode in multi-window mode... newParent=", Some(&parent))?);
                }
                if let Some(mut message) = message {
                    message.extend(" task=".encode_utf16()); message.extend(task.sync_object_to_string()?);
                    log(5, message)?; return Ok(0);
                }
            }
            task.organizer_reparent_to_task(parent, hop.to_top)?;
        }
        Ok(LIFECYCLE)
    }
}
impl ActivityTaskSyncTransactionListener for WindowOrganizerController {
    fn on_transaction_ready(&self, id: i32, transaction: Arc<TransactionObject>)
        -> Result<(), CallbackFailure> {
        proto(-497620140, id)?;
        let callback = self.transaction_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&id).cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(callback) = callback {
            if let Err(failure) = callback.on_transaction_ready(id, Some(&transaction)) {
                if !failure.remote_exception { return Err(failure.original); }
                transaction.with_transaction(native_framework::native_surface_control_client::Transaction::apply);
            }
        } else {
            // The WCT already returned its failure. Apply collected operations and
            // release the sync group without also sending a successful callback.
            transaction.with_transaction(native_framework::native_surface_control_client::Transaction::apply);
        }
        let removed = self.transaction_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id);
        drop(removed);
        Ok(())
    }
    fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("com.android.server.wm.WindowOrganizerController@{:x}",
            self as *const Self as usize as u32).to_utf16_vec())
    }
}
