// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same Task/TaskFragment hierarchy, configuration and sync methods called by WOC.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Task, AreaParent, DisplayAreaObject, TaskDisplayAreaTask, WindowContainerState,
    CallbackFailure, Configuration, PendingTransactionLease, task_boundary, Ordering};
use crate::native_activity_task_manager::{WindowOrganizerTask, ActivityTaskSyncMember};
use native_framework::native_window_container_token_client::WindowContainerIdentity;
use std::sync::{Arc, Mutex};
use native_framework::native_surface_control_client::Transaction;
use native_framework::native_configuration::ConfigurationFieldAccess;
use crate::window_manager::root_window_container::configuration_container::{self as config_tree, ConfigurationContainerMember as TreeMember};

fn concrete(task: Arc<dyn WindowOrganizerTask>) -> Result<Arc<Task>, CallbackFailure> {
    task.into_wms_task().downcast::<Task>().map_err(|_| native_throwable_sdk::class_cast_message(None))
}
fn same_parent(first: &AreaParent, second: &AreaParent) -> bool {
    match (first, second) {
        (AreaParent::Task(a), AreaParent::Task(b)) => a.ptr_eq(b),
        (AreaParent::TaskDisplayArea(a), AreaParent::TaskDisplayArea(b)) => a.ptr_eq(b),
        _ => false,
    }
}
fn parent_display(parent: &AreaParent) -> Result<Option<Arc<super::DisplayContent>>, CallbackFailure> {
    match parent {
        AreaParent::Task(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .display_content_for_info().map_err(task_boundary),
        AreaParent::TaskDisplayArea(parent) => Ok(Some(parent.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.display_for_launch()?)),
        _ => Err(task_boundary("Task reparent parent concrete class is not selected")),
    }
}
fn parent_sync_state(parent: &AreaParent) -> Result<i32, CallbackFailure> {
    match parent {
        AreaParent::Task(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .task_sync_state_for_reparent(),
        AreaParent::TaskDisplayArea(parent) => parent.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.sync_state_for_task_reparent(),
        _ => Err(task_boundary("Task sync reparent parent concrete class is not selected")),
    }
}
fn parent_transaction(parent: &AreaParent, local_sync: bool)
    -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
    match parent {
        AreaParent::Task(parent) => {
            let parent = parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if local_sync { parent.task_local_sync_for_reparent() } else { parent.sync_transaction_for_children() }
        }
        AreaParent::TaskDisplayArea(parent) => parent.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.transaction_for_task_reparent(local_sync),
        _ => Err(task_boundary("Task transaction parent concrete class is not selected")),
    }
}
impl WindowOrganizerTask for Task {
    fn organizer_sync_member(&self) -> Result<Arc<dyn ActivityTaskSyncMember>, CallbackFailure> {
        Ok(self.this_for_organizer()? as Arc<dyn ActivityTaskSyncMember>)
    }
    fn organizer_activity_task(&self) -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterTask>, CallbackFailure> {
        Ok(self.this_for_organizer()?)
    }
    fn into_wms_task(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> { self }
    fn organizer_is_attached(&self) -> Result<bool, CallbackFailure> { self.is_attached() }
    fn organizer_has_display(&self) -> Result<bool, CallbackFailure> {
        Ok(self.display_content_for_info().map_err(task_boundary)?.is_some())
    }
    fn organizer_is_root_task(&self) -> bool {
        !matches!(self.parent_for_ordering(), Some(AreaParent::Task(_)))
    }
    fn organizer_parent_task(&self) -> Result<Option<Arc<dyn WindowOrganizerTask>>, CallbackFailure> {
        match self.parent_for_ordering() {
            Some(AreaParent::Task(parent)) => Ok(Some(parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)? as Arc<dyn WindowOrganizerTask>)),
            _ => Ok(None),
        }
    }
    fn organizer_created_by_organizer(&self) -> bool { self.created_by_organizer_for_registration() }
    fn organizer_windowing_mode(&self) -> Result<i32, CallbackFailure> { self.windowing_mode_for_launch() }
    fn organizer_is_leaf_task(&self) -> Result<bool, CallbackFailure> {
        Ok(!self.children_for_ordering()?.iter().any(|child| child.clone().as_task().is_some()))
    }
    fn organizer_supports_multi_window_under(&self, parent: &Arc<dyn WindowOrganizerTask>)
        -> Result<bool, CallbackFailure> {
        let parent = concrete(parent.clone())?;
        self.supports_multi_window_for_info(parent.display_area_for_info().map_err(task_boundary)?.as_deref())
    }
    fn organizer_requested_configuration(&self) -> Result<Configuration, CallbackFailure> {
        self.requested_configuration_copy_original()
    }
    fn organizer_request_configuration(&self,
        value: &dyn native_framework::native_configuration::ConfigurationFieldAccess) -> Result<(), CallbackFailure> {
        self.on_requested_configuration_from_fields(value)
    }
    fn organizer_set_force_translucent(&self, value: bool) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.force_translucent = value;
        Ok(())
    }
    fn organizer_ensure_activity_configuration(&self) -> Result<(), CallbackFailure> {
        let count = self.visibility_child_count()?;
        for index in (0..count).rev() {
            let child = self.visibility_child_at(index)?;
            if let Some(task) = child.clone().as_task() { task.organizer_ensure_activity_configuration()?; }
            else if let Some(activity) = child.as_activity_record() {
                activity.ensure_activity_configuration_for_visibility(0, true, false)?;
            } else { return Err(task_boundary("Task organizer activity traversal reached an unpaired child")); }
        }
        Ok(())
    }
    fn organizer_reparent_to_task(&self, parent: Arc<dyn WindowOrganizerTask>, on_top: bool)
        -> Result<(), CallbackFailure> {
        let parent = concrete(parent)?;
        let this = self.this_for_organizer()?;
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        let reason: Vec<u16> = "reParentTask:sanitizeAndApplyHierarchyOp".to_utf16_vec();
        let _ = write_event_array(31003, Some(&[EventItem::Int32(self.task_id()),
            EventItem::Int32(this.root_task_for_launch_ticks().map_err(task_boundary)?.task_id()),
            EventItem::Int32(self.display_id_from_container().map_err(task_boundary)?), EventItem::StringUtf16(&reason)]));
        this.reparent_for_organizer(AreaParent::Task(Arc::downgrade(&parent)), on_top)?;
        parent.position_child_for_launch(this, if on_top { i32::MAX } else { i32::MIN }, false)
    }
    fn organizer_reparent_to_default_area(&self, on_top: bool) -> Result<(), CallbackFailure> {
        let display = self.display_content_for_info().map_err(task_boundary)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let area = display.default_task_display_area().map_err(task_boundary)?;
        if self.parent_for_ordering().as_ref().map_or(false, |old|
            same_parent(old, &AreaParent::TaskDisplayArea(Arc::downgrade(&area)))) {
            // Original WOC sanitizeAndApplyHierarchyOp resolves null to this TDA
            // and positions the same root when it is already the actual parent.
            // Do not enter Task.reparent's already-child IllegalArgumentException.
            let root = self.this_for_organizer()?.root_task_for_launch_ticks().map_err(task_boundary)?;
            return area.position_child_for_launch(root,
                if on_top { i32::MAX } else { i32::MIN }, false);
        }
        // The reached target is this same default display, so original canBeLaunchedOnDisplay
        // returns from its same-current-display short circuit without another permission query.
        let this = self.this_for_organizer()?;
        this.reparent_for_organizer(AreaParent::TaskDisplayArea(Arc::downgrade(&area)), on_top)?;
        if self.organizer_is_leaf_task()? { area.on_leaf_task_moved(&this, on_top, !on_top)?; }
        Ok(())
    }
    fn organizer_position_root(&self, on_top: bool) -> Result<(), CallbackFailure> {
        let root = self.this_for_organizer()?.root_task_for_launch_ticks().map_err(task_boundary)?;
        let parent = root.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        parent.position_child(root, if on_top { i32::MAX } else { i32::MIN }, false)
    }
    fn organizer_reorder(&self, on_top: bool) -> Result<(), CallbackFailure> {
        let parent = self.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let position = if on_top { i32::MAX } else { i32::MIN };
        parent.position_child(self.this_for_organizer()?, position, false)
    }
    fn organizer_restore_transient_order(&self,
        target: Arc<dyn WindowOrganizerTask>) -> Result<(), CallbackFailure> {
        let root = self.this_for_organizer()?.root_task_for_launch_ticks().map_err(task_boundary)?;
        let target = concrete(target)?;
        if Arc::ptr_eq(&root, &target) { return Ok(()); }
        let (Some(AreaParent::TaskDisplayArea(parent)), Some(AreaParent::TaskDisplayArea(target_parent))) =
            (root.parent_for_ordering(), target.parent_for_ordering())
        else { return Ok(()); };
        if !std::sync::Weak::ptr_eq(&parent, &target_parent) { return Ok(()); }
        let Some(parent) = parent.upgrade() else { return Ok(()); };
        parent.move_root_task_behind(&root, &target)
    }
    fn organizer_resume_existing_recents(&self,
        options: &native_framework::native_activity_options::ActivityOptionsReference)
        -> Result<(), CallbackFailure> {
        let task = self.this_for_organizer()?;
        task.move_to_front_for_launch("startExistingRecents", None)?;
        // startExistingRecents invokes this Task's inherited TaskFragment
        // resume with the recursion flag already set.
        task.in_resume_top_activity.store(true, std::sync::atomic::Ordering::Relaxed);
        let result = task.resume_top_activity_fragment(None, Some(options), true);
        task.in_resume_top_activity.store(false, std::sync::atomic::Ordering::Relaxed);
        result.map(|_| ())
    }
    fn organizer_adjacent_task(&self) -> Result<Option<Arc<dyn WindowOrganizerTask>>, CallbackFailure> {
        Ok(self.adjacent_fragment_for_visibility()?.map(|task| task as Arc<dyn WindowOrganizerTask>))
    }
    fn organizer_set_adjacent_task(&self, other: Arc<dyn WindowOrganizerTask>) -> Result<(), CallbackFailure> {
        self.set_adjacent_for_organizer(Some(concrete(other)?))
    }
    fn organizer_set_launch_adjacent_root(&self, clear: bool) -> Result<(), CallbackFailure> {
        self.display_area_for_info().map_err(task_boundary)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_launch_adjacent_root(if clear { None } else { Some(self.this_for_organizer()?) });
        Ok(())
    }
}
impl Task {
    fn this_for_organizer(&self) -> Result<Arc<Self>, CallbackFailure> {
        self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn with_organizer_container<T>(&self, call: impl FnOnce(&mut WindowContainerState) -> T)
        -> Result<T, CallbackFailure> {
        let mut state = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(call(state.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?))
    }
    pub(in crate::window_manager) fn is_reparenting_for_task(&self) -> Result<bool, CallbackFailure> {
        self.with_organizer_container(|state| state.is_reparenting())
    }
    fn task_sync_state_for_reparent(&self) -> Result<i32, CallbackFailure> {
        self.with_organizer_container(|state| state.sync_state())
    }
    fn task_local_sync_for_reparent(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        self.with_organizer_container(|state| state.local_sync_transaction())
    }
    pub(super) fn reset_adjacent_for_organizer(&self) -> Result<(), CallbackFailure> {
        let adjacent = self.adjacent_fragment_for_visibility()?;
        if let Some(adjacent) = adjacent {
            let reciprocal = adjacent.adjacent_fragment_for_visibility()?.as_ref()
                .map_or(false, |other| std::ptr::eq(other.as_ref(), self));
            if reciprocal {
                let old = adjacent.adjacent_task_fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                drop(old);
                adjacent.delay_last_activity_removal.store(false, Ordering::Relaxed);
            }
        }
        let old = self.adjacent_task_fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(old);
        self.delay_last_activity_removal.store(false, Ordering::Relaxed);
        Ok(())
    }
    fn set_adjacent_for_organizer(&self, other: Option<Arc<Task>>) -> Result<(), CallbackFailure> {
        let current = self.adjacent_fragment_for_visibility()?;
        let equal = match (&current, &other) {
            (None, None) => true,
            (Some(first), Some(second)) => Arc::ptr_eq(first, second),
            _ => false,
        };
        if equal { return Ok(()); }
        self.reset_adjacent_for_organizer()?;
        if let Some(other) = other {
            *self.adjacent_task_fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::downgrade(&other));
            other.set_adjacent_for_organizer(Some(self.this_for_organizer()?))?;
        }
        Ok(())
    }
    pub(super) fn sync_reparent_for_task(&self, old: Option<&AreaParent>, new: Option<&AreaParent>)
        -> Result<(), CallbackFailure> {
        if self.task_sync_state_for_reparent()? != 0 {
            if let (Some(old), Some(new)) = (old, new) {
                if let (Some(old_display), Some(new_display)) = (parent_display(old)?, parent_display(new)?) {
                    if !Arc::ptr_eq(&old_display, &new_display) {
                        return Err(task_boundary("TransitionController positive cross-display setReady is not paired"));
                    }
                }
            }
        }
        if new.map(parent_sync_state).transpose()?.map_or(true, |state| state == 0) {
            if self.task_sync_state_for_reparent()? == 0 { return Ok(()); }
            if new.is_none() {
                let old = old.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let group = self.inherited_sync_group()?;
                if parent_sync_state(old)? != 0 {
                    let group = group.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let mut transaction = PendingTransactionLease::new(parent_transaction(old, true)?).map_err(task_boundary)?;
                    return self.finish_sync(transaction.transaction(), group.as_ref(), true);
                } else if let Some(group) = self.own_sync_group()? {
                    let mut transaction = PendingTransactionLease::new(
                        crate::window_manager::blast_sync_engine::BlastSyncEngine::orphan_transaction(group.as_ref())?).map_err(task_boundary)?;
                    return self.finish_sync(transaction.transaction(), group.as_ref(), true);
                } else {
                    let mut message: Vec<u16> = "This container is in sync mode without a sync group: ".to_utf16_vec();
                    message.extend(self.original_object_to_string()?);
                    return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
                }
            } else if self.own_sync_group()?.is_none() {
                let group = self.inherited_sync_group()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let mut transaction = PendingTransactionLease::new(self.pending_transaction()?).map_err(task_boundary)?;
                return self.finish_sync(transaction.transaction(), group.as_ref(), true);
            }
        }
        let controller = self.with_organizer_container(|state| state.transition_controller())?;
        if controller.is_shell_transitions_enabled() {
            self.with_organizer_container(WindowContainerState::restart_sync_on_reparent)?;
        }
        self.prepare_sync()?;
        Ok(())
    }
    fn add_reparented_task_child(self: &Arc<Self>, child: &Arc<Task>, position: i32)
        -> Result<(), CallbackFailure> {
        let object: Arc<dyn DisplayAreaObject> = child.clone();
        let position = self.adjusted_child_position(&object, position)?;
        self.top_running_activity_for_launch(false)?;
        {
            let mut fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fragment = fragment.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            fragment.cleared_task_for_reuse = false;
            fragment.cleared_task_for_pip = false;
            fragment.cleared_for_reorder_activity_to_front = false;
        }
        self.with_organizer_container(|state| state.insert_child(object, position))?;
        child.set_parent(AreaParent::Task(Arc::downgrade(self)))?;
        self.adjust_tree_weight(child.tree_weight()?)?;
        self.on_child_visible_requested_changed(Some(child.as_ref()))?;
        self.dispatch_task_info_changed_if_needed(false)?;
        self.root.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.invalidate_task_layers_for_launch()?;
        self.send_fragment_info_changed_for_finish()?;
        if native_framework::native_protolog_owner::wm_debug_add_remove_enabled() {
            native_framework::native_protolog_owner::verbose_wm_debug_add_remove_strings(
                1330804250, &[Some(&self.original_object_to_string()?)])?;
        }
        if self.same_organizer_reference().is_some() && self.created_by_organizer_for_registration() {
            self.display_area_for_info().map_err(task_boundary)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .add_root_task_reference_for_organizer(child)?;
        }
        self.root.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .update_uids_present_on_display().map_err(task_boundary)
    }
    fn reparent_for_organizer(self: &Arc<Self>, new: AreaParent, on_top: bool) -> Result<(), CallbackFailure> {
        let old = self.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if same_parent(&old, &new) {
            let mut message: Vec<u16> = "WC=".to_utf16_vec();
            message.extend(self.original_object_to_string()?);
            message.extend(" already child of ".encode_utf16());
            match &old {
                AreaParent::Task(parent) => message.extend(parent.upgrade()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.original_object_to_string()?),
                AreaParent::TaskDisplayArea(parent) => message.extend(parent.upgrade()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.object_to_string_for_remote_token()?),
                _ => return Err(task_boundary("Task reparent old parent concrete class is not selected")),
            }
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        if matches!(&new, AreaParent::Task(parent) if std::ptr::eq(parent.as_ptr(), Arc::as_ptr(self))) {
            let mut message: Vec<u16> = "Can not reparent to itself ".to_utf16_vec();
            message.extend(self.original_object_to_string()?);
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        let controller = self.with_organizer_container(|state| state.transition_controller())?;
        if controller.is_collecting() {
            return Err(task_boundary("Transition.collectReparentChange positive collecting owner is not paired"));
        }
        let old_display = parent_display(&old)?;
        let new_display = parent_display(&new)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.with_organizer_container(|state| state.set_reparenting(true))?;
        match &old {
            AreaParent::Task(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .remove_task_child_for_finish(self)?,
            AreaParent::TaskDisplayArea(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .remove_task_child_for_finish(self)?,
            _ => return Err(task_boundary("Task reparent old parent concrete class is not selected")),
        }
        let position = if on_top { i32::MAX } else { i32::MIN };
        match &new {
            AreaParent::Task(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .add_reparented_task_child(self, position)?,
            AreaParent::TaskDisplayArea(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .add_reparented_task_root(self, position)?,
            _ => return Err(task_boundary("Task reparent new parent concrete class is not selected")),
        }
        // Original has no finally: a prior remove/add failure retains mReparenting=true.
        self.with_organizer_container(|state| state.set_reparenting(false))?;
        new_display.set_layout_needed_for_task_reparent();
        if !old_display.as_ref().map_or(false, |old| Arc::ptr_eq(old, &new_display)) {
            self.on_display_changed(&new_display)?;
            if let Some(old) = &old_display { old.set_layout_needed_for_task_reparent(); }
        }
        self.on_parent_changed_for_organizer(&old, &new, &new_display)?;
        self.sync_reparent_for_task(Some(&old), Some(&new))
    }
    fn on_parent_changed_for_organizer(&self, old: &AreaParent, new: &AreaParent,
        display: &Arc<super::DisplayContent>) -> Result<(), CallbackFailure> {
        let previous_display_id = parent_display(old)?.as_ref().map_or(-1, |display| display.display_id_for_root());
        let assigned = {
            let mut storage = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(fields) = storage.as_mut() { fields.prev_display_id = previous_display_id; true } else { false }
        };
        if !assigned { return Err(native_throwable_sdk::null_pointer_failure()); }
        let display_rotation = config_tree::read_configuration(
            &config_tree::ConfigurationContainerMemberFields::new(display.as_ref(), TreeMember::Full),
            |fields| fields.window.rotation)?;
        self.tree_configuration_fields(TreeMember::Full).with_configuration_fields(
            &mut |fields| fields.window.rotation = display_rotation)?;
        if let Some(parent) = self.parent_for_ordering() {
            self.on_configuration_changed(&parent.configuration_source_for_tree(TreeMember::Full)?)?;
        }
        let surface = self.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let leash = self.layer_state()?.animator_leash.unwrap_or(surface);
        let mut transaction = PendingTransactionLease::new(self.sync_transaction_for_children()?).map_err(task_boundary)?;
        transaction.transaction().reparent_nullable(&leash, new.surface_for_child()?.as_deref())?;
        drop(transaction);
        let mut transaction = PendingTransactionLease::new(parent_transaction(new, false)?).map_err(task_boundary)?;
        new.assign_layers_after_area_migration(transaction.transaction())?;
        drop(transaction);
        self.update_task_organizer_state(false)?;
        if let AreaParent::Task(old_parent) = old {
            let old_parent = old_parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
                old_parent.cleanup_activity_references_for_finish(&activity)?;
            }
            if old_parent.windowing_mode_for_launch()? == 2
                && config_tree::read_configuration(&new.configuration_source_for_tree(TreeMember::Full)?,
                    |fields| fields.window.windowing_mode)? != 2 {
                return Err(task_boundary("Root positive notifyActivityPipModeChanged reparent is not paired"));
            }
        }
        if !self.created_by_organizer_for_registration() && !self.can_be_organized()? {
            let surface = self.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut transaction = PendingTransactionLease::new(self.sync_transaction_for_children()?).map_err(task_boundary)?;
            transaction.transaction().show(&surface)?;
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.voice_session.is_some() {
            return Err(task_boundary("VoiceSession positive taskStarted reparent is not paired"));
        }
        self.adjust_bounds_for_organizer_display_change(display)?;
        self.root.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .update_uids_present_on_display().map_err(task_boundary)?;
        let this = self.this_for_organizer()?;
        for activity in self.activities_top_to_bottom().map_err(task_boundary)? {
            activity.update_animating_activity_registry(Some(&this))?;
        }
        Ok(())
    }
    fn adjust_bounds_for_organizer_display_change(&self, display: &super::DisplayContent)
        -> Result<(), CallbackFailure> {
        if self.with_organizer_container(|state| state.requested_override_configuration().window.bounds.is_empty())? { return Ok(()); }
        let id = display.display_id_for_root();
        let rotation = display.display_info_for_policy().map_err(task_boundary)?.rotation;
        if id != self.last_rotation_display_id.load(Ordering::Relaxed) {
            self.last_rotation_display_id.store(id, Ordering::Relaxed);
            self.rotation.store(rotation, Ordering::Relaxed);
            return Ok(());
        }
        if self.rotation.load(Ordering::Relaxed) == rotation { return Ok(()); }
        Err(task_boundary("Task positive display-rotation bound adjustment is not paired"))
    }
}
