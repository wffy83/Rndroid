// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayContent's RootDisplayArea → Dimmable → DisplayArea → WindowContainer
//! superclass construction. This remains attached to the final DisplayContent
//! allocation before its own field initializers and constructor body run.

#[cfg(target_os = "android")]
use crate::window_manager::dimmer::{DimHost, DimmerState};
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::window_manager::root_window_container::configuration_container::{ConfigurationContainerFieldAccess,
    ConfigurationContainerMember,ConfigurationContainerMemberFields,ConfigurationTreeSource,
    save_previous_resolution,resolve_requested_override,commit_resolved_parent,
    apply_merged_parent,resolved_override_changed,read_configuration};
use native_framework::native_configuration::{ConfigurationFieldAccess,set_to_fields_original,diff_field_sources_original};
use crate::window_manager::display_content::DisplayContent;
#[path="diagnostics/display_area.rs"] mod anr_diagnostics;
pub(in crate::window_manager) use anr_diagnostics::{dump_root_display_area_anr,dump_child_display_areas_anr,dump_ime_display_area_anr,for_root_display_area_root_tasks_anr,for_root_display_area_task_areas};
#[path="display_area_root_task_info.rs"] mod root_task_info;
use crate::window_manager::activity_record::ActivityRecord;
use crate::window_manager::window_state::WindowState;
use crate::window_manager::root_window_container::{ConfigurationContainerState, RootWindowContainer, RootWindowState};
use crate::window_manager::task::Task;
use crate::window_manager::wms_instance::WindowManagerService;
use binder::SpIBinder;
use crate::native_activity_task_manager::{
    ActivityTaskDisplayAreaOrganizerController, ActivityTaskManagerAuthority,
    ActivityTaskTransitionController,
};
use native_framework::native_configuration::Configuration;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_magnification_spec::MagnificationSpec;
use native_framework::native_insets_source_client::InsetsSource;
use native_framework::InsetsState;
use native_framework::native_rect::Rect;
use native_framework::native_surface_control_client::{SurfaceControl, Transaction};
use native_framework::native_window_container_token_client::{RemoteToken, WindowContainerIdentity};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

// ActivityInfo orientation and DisplayAreaOrganizer feature constants.
const SCREEN_ORIENTATION_UNSET: i32 = -2;
const SCREEN_ORIENTATION_UNSPECIFIED: i32 = -1;
const FEATURE_ROOT: i32 = 0;
const FEATURE_IME: i32 = 8;

/// Original SparseArray allocation used for a WindowContainer's local sources.
/// Null and allocated-empty are distinct; elements retain their same Source.
pub(in crate::window_manager) type LocalInsetsSources = Arc<Mutex<BTreeMap<i32, InsetsSource>>>;
pub(in crate::window_manager) type ContainerInsetsProviders = Arc<Mutex<BTreeMap<i32,
    Arc<dyn crate::window_manager::insets_state_controller::InsetsVisibilityProvider>>>>;

/// Original createMergedSparseArray always creates a new array, even when both
/// inputs are null. The second array replaces matching IDs from the first.
pub(in crate::window_manager) fn merge_local_insets_sources(first: Option<LocalInsetsSources>,
    second: Option<LocalInsetsSources>) -> LocalInsetsSources {
    let merged = Arc::new(Mutex::new(BTreeMap::new()));
    for incoming in [first, second].into_iter().flatten() {
        let count = incoming.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in 0..count {
            let (id, source) = incoming.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter().nth(index).map(|(id, source)| (*id, source.clone()))
                .expect("the original Android owner preserves SparseArray size");
            let previous = merged.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(id, source);
            drop(previous);
        }
    }
    merged
}

pub(in crate::window_manager) fn local_insets_sources_equal(first: &LocalInsetsSources,
    second: &Option<LocalInsetsSources>) -> bool {
    let Some(second) = second else { return false; };
    if Arc::ptr_eq(first, second) { return true; }
    let first = first.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter().map(|(id, source)| (*id, source.clone())).collect::<Vec<_>>();
    let second = second.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter().map(|(id, source)| (*id, source.clone())).collect::<Vec<_>>();
    first.len() == second.len() && first.iter().zip(&second)
        .all(|((id, source), (other_id, other))| id == other_id && source.equals(other))
}

/// ArraySet<WindowState>'s same-object deduplication and signed hash ordering.
/// A change may add a window twice, but its one full escaping lease stays alive
/// through notify/rejection; hash collisions append to the collision run.
pub(in crate::window_manager) fn add_insets_changed_window(windows: &mut Vec<crate::window_manager::window_state::WindowStateReference>,
    window: crate::window_manager::window_state::WindowStateReference) {
    if windows.iter().any(|existing| Arc::ptr_eq(&existing.window, &window.window)) { return; }
    let hash = Arc::as_ptr(&window.window) as usize as i32;
    let index = windows.partition_point(|existing|
        (Arc::as_ptr(&existing.window) as usize as i32) <= hash);
    windows.insert(index, window);
}

/// The exact parent-class state created before DisplayContent field initializers.
/// Its separate Transactions must later be operated under WMS's original global
/// lock; the Mutexes only represent Rust interior mutability and may not wrap
/// any external call, callback, or final resource release.
pub(in crate::window_manager) struct RootDisplayAreaState {
    display_area: DisplayAreaState,
    dimmer: DimmerState,
    // RootDisplayArea's hierarchy fields are null until onHierarchyBuilt.
    hierarchy_built: bool,
    features: Vec<DisplayAreaFeatureDefinition>,
    area_for_layer: Vec<Option<Arc<dyn DisplayAreaObject>>>,
    feature_areas: BTreeMap<i32, Vec<Arc<DisplayAreaNode>>>,
}

pub(in crate::window_manager) struct DisplayAreaFeatureDefinition {
    pub(in crate::window_manager) name: String,
    pub(in crate::window_manager) id: i32,
    pub(in crate::window_manager) layers: Vec<bool>,
    pub(in crate::window_manager) dimmable: bool,
}

/// WindowContainer.mParent remains a weak back-reference in Native; mChildren
/// below is its sole strong child hierarchy. This preserves the same live
/// parent/child identity without a Java-GC-only reference cycle.
#[derive(Clone)]
pub(in crate::window_manager) enum AreaParent {
    DisplayContent(Weak<DisplayContent>),
    DisplayArea(Weak<DisplayAreaNode>),
    ImeContainer(Weak<crate::window_manager::display_content::ImeContainer>),
    TaskDisplayArea(Weak<TaskDisplayArea>),
    Task(Weak<Task>),
    ActivityRecord(Weak<ActivityRecord>),
    WindowToken(Weak<crate::window_manager::window_token::WindowToken>),
    WindowState(Weak<WindowState>),
}

impl AreaParent {
    /// Original parent link of this same selected WindowContainer.
    pub(in crate::window_manager) fn parent_for_input(&self)->Result<Option<Self>,CallbackFailure>{
        Ok(match self{
            Self::DisplayContent(_)=>None,
            Self::DisplayArea(value)=>value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.parent_for_ordering(),
            Self::ImeContainer(value)=>value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.parent_for_ordering(),
            Self::TaskDisplayArea(value)=>value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.parent_for_ordering(),
            Self::Task(value)=>value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.parent_for_ordering(),
            Self::ActivityRecord(value)=>value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.parent_for_ordering(),
            Self::WindowToken(value)=>value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.parent_for_ordering(),
            Self::WindowState(value)=>value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.parent_for_ordering(),
        })
    }

    pub(in crate::window_manager) fn configuration_source_for_tree(&self,member:ConfigurationContainerMember)->Result<ConfigurationTreeSource,CallbackFailure>{
        Ok(match self{
            Self::DisplayContent(owner)=>ConfigurationTreeSource::new(owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,member),
            Self::DisplayArea(owner)=>ConfigurationTreeSource::new(owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,member),
            Self::ImeContainer(owner)=>ConfigurationTreeSource::new(owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,member),
            Self::TaskDisplayArea(owner)=>ConfigurationTreeSource::new(owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,member),
            Self::Task(owner)=>ConfigurationTreeSource::new(owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,member),
            Self::ActivityRecord(owner)=>ConfigurationTreeSource::new(owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,member),
            Self::WindowToken(owner)=>ConfigurationTreeSource::new(owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,member),
            Self::WindowState(owner)=>{
                let parent=owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.reference();
                if matches!(member,ConfigurationContainerMember::Full){
                    return Err(ordering_failure("WindowState virtual parent getConfiguration source has no selected requested-override consumer"));
                }
                ConfigurationTreeSource::new(Arc::new(parent),member)
            },
        })
    }
    /// Only containers eligible to continue the animation-target walk. The
    /// actual DisplayContent parent cannot become a remote animation target;
    /// it is not cast to this tree's different DisplayAreaObject interface.
    pub(in crate::window_manager) fn app_transition_target_parent(&self)
        -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        if let Self::DisplayContent(value) = self {
            let _display = value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return Ok(None);
        }
        Ok(Some(match self {
            Self::DisplayContent(_) => unreachable!("DisplayContent handled above"),
            Self::DisplayArea(value) => value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            Self::ImeContainer(value) => value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            Self::TaskDisplayArea(value) => value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            Self::Task(value) => value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            Self::ActivityRecord(value) => value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            Self::WindowToken(value) => value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            Self::WindowState(value) => value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        }))
    }
    /// WindowContainer.getPrefixOrderIndex(child) on the same actual parent.
    /// DisplayContent retains its RootDisplayChild representation and real Root.
    fn prefix_order_index_for_child(&self, child: *const ()) -> Result<i32, CallbackFailure> {
        match self {
            Self::DisplayContent(value) => value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .prefix_order_index_for_child(child),
            _ => self.app_transition_target_parent()?.expect("non-display parent")
                .prefix_order_index_for_child(child),
        }
    }
    /// Dispatch to the same actual ancestor, not just its parent. Hiding must
    /// unfreeze each superclass before following the then-current parent.
    pub(in crate::window_manager) fn on_child_visibility_requested(&self, visible: bool) -> Result<(), CallbackFailure> {
        if visible { return self.propagate_visible_child_request(); }
        match self {
            Self::DisplayContent(parent) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_child_visibility_requested(visible),
            Self::DisplayArea(parent) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_child_visibility_requested(visible),
            Self::ImeContainer(parent) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_child_visibility_requested(visible),
            Self::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_child_visibility_requested(visible),
            Self::Task(parent) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_child_visibility_requested(visible),
            Self::ActivityRecord(parent) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_child_visibility_requested(visible),
            Self::WindowState(parent) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_child_visibility_requested(visible),
            Self::WindowToken(parent) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.on_child_visibility_requested(visible),
        }
    }
    pub(in crate::window_manager) fn inherited_sync_group(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>>, CallbackFailure> {
        match self {
            Self::DisplayContent(parent) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.inherited_sync_group_for_child(),
            Self::DisplayArea(parent) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.inherited_sync_group_for_child(),
            Self::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.own_sync_group_for_child(),
            Self::Task(parent) => {
                use crate::native_activity_task_manager::ActivityTaskSyncMember;
                parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.inherited_sync_group()
            }
            Self::ActivityRecord(parent) => {
                use crate::native_activity_task_manager::ActivityTaskSyncMember;
                parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.inherited_sync_group()
            }
            Self::WindowState(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .get_sync_group(),
            Self::WindowToken(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .get_sync_group(),
            Self::ImeContainer(parent) => {
                use crate::native_activity_task_manager::ActivityTaskSyncMember;
                parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.inherited_sync_group()
            }
        }
    }
    pub(in crate::window_manager) fn assign_layers_after_area_migration(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        match self {
            Self::DisplayContent(p) => p.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.assign_child_layers_for_display_area(transaction),
            Self::DisplayArea(p) => p.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.assign_child_layers(transaction),
            Self::TaskDisplayArea(p) => p.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.assign_child_layers(transaction),
            _ => Err(ordering_failure("TaskDisplayArea parent is not a DisplayArea hierarchy owner")),
        }
    }
    /// Original WindowContainer.getDisplayArea walks the current parent;
    /// DisplayArea and its subclasses return their own allocation's bounds.
    pub(in crate::window_manager) fn display_area_bounds(&self) -> Result<Option<Rect>, CallbackFailure> {
        let parent = match self {
            Self::DisplayContent(value) => return Ok(Some(value.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .configuration_pair_for_child().map_err(ordering_failure)?.0.window.bounds)),
            Self::DisplayArea(value) => return Ok(Some(value.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .configuration_pair().map_err(ordering_failure)?.0.window.bounds)),
            Self::ImeContainer(value) => return Ok(Some(value.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .configuration_pair().map_err(ordering_failure)?.0.window.bounds)),
            Self::TaskDisplayArea(value) => return Ok(Some(value.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .configuration_pair().map_err(ordering_failure)?.0.window.bounds)),
            Self::Task(value) => value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .parent_for_ordering(),
            Self::ActivityRecord(value) => value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .parent_for_ordering(),
            Self::WindowToken(value) => value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .parent_for_ordering(),
            Self::WindowState(value) => value.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .parent_for_ordering(),
        };
        parent.map_or(Ok(None), |parent| parent.display_area_bounds())
    }

    /// Read-only WindowContainer.handlesOrientationChangeFromDescendant virtual
    /// walk. This is not onDescendantOrientationChanged (which rotates/dispatches).
    pub(in crate::window_manager) fn handles_orientation_change(&self, orientation: i32)
        -> Result<bool, CallbackFailure> {
        match self {
            Self::DisplayContent(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayContent parent released"))?
                .handles_orientation_change(orientation),
            Self::DisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayArea parent released"))?
                .handles_orientation_change(orientation),
            Self::ImeContainer(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ImeContainer parent released"))?
                .handles_orientation_change(orientation),
            Self::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("TaskDisplayArea parent released"))?
                .handles_orientation_change(orientation),
            Self::Task(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("Task parent released"))?
                .handles_orientation_change(orientation),
            Self::ActivityRecord(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ActivityRecord parent released"))?
                .handles_orientation_change(orientation),
            Self::WindowState(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowState parent released"))?
                .handles_orientation_change(orientation),
            Self::WindowToken(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowToken parent released"))?
                .handles_orientation_change(orientation),
        }
    }
    /// WindowContainer.onChildVisibilityRequested(true) has no local mutation in any
    /// original ancestor of this Home tree; it still follows the then-current parent.
    pub(in crate::window_manager) fn propagate_visible_child_request(&self) -> Result<(), CallbackFailure> {
        let parent = match self {
            Self::DisplayContent(parent) => {
                // DisplayContent's parent is the original base Root, whose parent is null.
                let parent = parent.upgrade().ok_or_else(|| ordering_failure("DisplayContent parent released"))?;
                parent.root_for_visible_child_request()?;
                return Ok(());
            }
            Self::DisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayArea parent released"))?.parent_for_ordering(),
            Self::ImeContainer(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ImeContainer parent released"))?.parent_for_ordering(),
            Self::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("TaskDisplayArea parent released"))?.parent_for_ordering(),
            Self::Task(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("Task parent released"))?.parent_for_ordering(),
            Self::ActivityRecord(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ActivityRecord parent released"))?.parent_for_ordering(),
            Self::WindowState(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowState parent released"))?.parent_for_ordering(),
            Self::WindowToken(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowToken parent released"))?.parent_for_ordering(),
        };
        if let Some(parent) = parent { parent.propagate_visible_child_request()?; }
        Ok(())
    }
    pub(in crate::window_manager) fn root_orientation_differs_from_display(&self)
        -> Result<Option<bool>, CallbackFailure> {
        let parent = match self {
            Self::DisplayContent(parent) => return parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayContent parent released"))?
                .root_orientation_differs_from_display().map(Some),
            Self::DisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayArea parent released"))?.parent_for_ordering(),
            Self::ImeContainer(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ImeContainer parent released"))?.parent_for_ordering(),
            Self::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("TaskDisplayArea parent released"))?.parent_for_ordering(),
            Self::Task(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("Task parent released"))?.parent_for_ordering(),
            Self::ActivityRecord(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ActivityRecord parent released"))?.parent_for_ordering(),
            Self::WindowState(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowState parent released"))?.parent_for_ordering(),
            Self::WindowToken(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowToken parent released"))?.parent_for_ordering(),
        };
        match parent {
            Some(parent) => parent.root_orientation_differs_from_display(),
            None => Ok(None),
        }
    }
    pub(in crate::window_manager) fn on_descendant_orientation_changed(&self,
        requesting: Option<&Arc<ActivityRecord>>) -> Result<bool, CallbackFailure> {
        match self {
            Self::DisplayContent(parent) => parent.upgrade().ok_or_else(|| ordering_failure(
                "DisplayContent parent released"))?.on_descendant_orientation_changed(requesting),
            Self::DisplayArea(parent) => parent.upgrade().ok_or_else(|| ordering_failure(
                "DisplayArea parent released"))?.on_descendant_orientation_changed(requesting),
            Self::ImeContainer(parent) => parent.upgrade().ok_or_else(|| ordering_failure(
                "ImeContainer parent released"))?.on_descendant_orientation_changed(requesting),
            Self::TaskDisplayArea(parent) => parent.upgrade().ok_or_else(|| ordering_failure(
                "TaskDisplayArea parent released"))?.on_descendant_orientation_changed(requesting),
            Self::Task(parent) => parent.upgrade().ok_or_else(|| ordering_failure(
                "Task parent released"))?.on_descendant_orientation_changed(requesting),
            Self::ActivityRecord(parent) => parent.upgrade().ok_or_else(|| ordering_failure(
                "ActivityRecord parent released"))?.on_descendant_orientation_changed(requesting),
            Self::WindowState(parent) => parent.upgrade().ok_or_else(|| ordering_failure(
                "WindowState parent released"))?.on_descendant_orientation_changed(requesting),
            Self::WindowToken(parent) => parent.upgrade().ok_or_else(|| ordering_failure(
                "WindowToken parent released"))?.on_descendant_orientation_changed(requesting),
        }
    }
    pub(in crate::window_manager) fn adjust_tree_weight(&self, delta: i32) -> Result<(), CallbackFailure> {
        match self {
            Self::Task(parent) => parent.upgrade().ok_or_else(|| ordering_failure("Task parent released"))?
                .adjust_tree_weight(delta),
            Self::TaskDisplayArea(parent) => parent.upgrade().ok_or_else(|| ordering_failure("TDA parent released"))?
                .adjust_tree_weight(delta),
            Self::DisplayArea(parent) => parent.upgrade().ok_or_else(|| ordering_failure("DisplayArea parent released"))?
                .adjust_tree_weight(delta),
            Self::ImeContainer(parent) => parent.upgrade().ok_or_else(|| ordering_failure("ImeContainer parent released"))?
                .adjust_tree_weight(delta),
            Self::DisplayContent(parent) => parent.upgrade().ok_or_else(|| ordering_failure("DisplayContent parent released"))?
                .adjust_tree_weight_for_children(delta),
            Self::ActivityRecord(parent) => parent.upgrade().ok_or_else(|| ordering_failure("ActivityRecord parent released"))?
                .adjust_tree_weight(delta),
            Self::WindowState(parent) => parent.upgrade().ok_or_else(|| ordering_failure("WindowState parent released"))?
                .adjust_tree_weight(delta),
            Self::WindowToken(parent) => parent.upgrade().ok_or_else(|| ordering_failure("WindowToken parent released"))?
                .adjust_tree_weight(delta),
        }
    }
    fn animation_state_and_parent(&self, flags: i32, types: i32)
        -> Result<(bool, Option<Self>), CallbackFailure> {
        match self {
            Self::Task(parent) => {
                let parent = parent.upgrade().ok_or_else(|| ordering_failure("Task parent released"))?;
                Ok((parent.is_self_animating(flags, types)?, parent.parent_for_ordering()))
            }
            Self::TaskDisplayArea(parent) => {
                let parent = parent.upgrade().ok_or_else(|| ordering_failure("TDA parent released"))?;
                Ok((parent.is_self_animating(flags, types)?, parent.parent_for_ordering()))
            }
            Self::DisplayArea(parent) => {
                let parent = parent.upgrade().ok_or_else(|| ordering_failure("DisplayArea parent released"))?;
                Ok((parent.is_self_animating(flags, types)?, parent.parent_for_ordering()))
            }
            Self::ImeContainer(parent) => {
                let parent = parent.upgrade().ok_or_else(|| ordering_failure("ImeContainer parent released"))?;
                Ok((parent.is_self_animating(flags, types)?, parent.parent_for_ordering()))
            }
            Self::DisplayContent(parent) => {
                let parent = parent.upgrade().ok_or_else(|| ordering_failure("DisplayContent parent released"))?;
                Ok((parent.is_self_animating_for_container(types)?, None))
            }
            Self::ActivityRecord(parent) => {
                let parent = parent.upgrade().ok_or_else(|| ordering_failure("ActivityRecord parent released"))?;
                Ok((parent.is_self_animating(flags, types)?, parent.parent_for_ordering()))
            }
            Self::WindowState(parent) => {
                let parent = parent.upgrade().ok_or_else(|| ordering_failure("WindowState parent released"))?;
                Ok((parent.is_self_animating(flags, types)?, parent.parent_for_ordering()))
            }
            Self::WindowToken(parent) => {
                let parent = parent.upgrade().ok_or_else(|| ordering_failure("WindowToken parent released"))?;
                Ok((parent.is_self_animating(flags, types)?, parent.parent_for_ordering()))
            }
        }
    }

    /// Original WindowContainer.isOnTop follows the same parent and child ordering;
    /// RootWindowContainer alone overrides the answer to true.
    pub(in crate::window_manager) fn is_child_on_top(&self, child: &Arc<dyn DisplayAreaObject>)
        -> Result<bool, CallbackFailure> {
        let (children, parent, owner): (_, _, Option<Arc<dyn DisplayAreaObject>>) = match self {
            Self::Task(value) => {
                let value = value.upgrade().ok_or_else(|| ordering_failure("Task parent released"))?;
                (value.children_for_ordering()?, value.parent_for_ordering(), Some(value))
            }
            Self::TaskDisplayArea(value) => {
                let value = value.upgrade().ok_or_else(|| ordering_failure("TDA parent released"))?;
                (value.child_snapshot(), value.parent_for_ordering(), Some(value))
            }
            Self::DisplayArea(value) => {
                let value = value.upgrade().ok_or_else(|| ordering_failure("DisplayArea parent released"))?;
                (value.child_snapshot(), value.parent_for_ordering(), Some(value))
            }
            Self::ImeContainer(value) => {
                let value = value.upgrade().ok_or_else(|| ordering_failure("ImeContainer parent released"))?;
                (value.child_snapshot(), value.parent_for_ordering(), Some(value))
            }
            Self::DisplayContent(value) => {
                let value = value.upgrade().ok_or_else(|| ordering_failure("DisplayContent parent released"))?;
                if !value.policy_area_child_snapshot().last()
                    .map_or(false, |top| same_container(top, child)) { return Ok(false); }
                if !value.is_on_top_for_ordering()? { return Ok(false); }
                (value.policy_area_child_snapshot(), None, None)
            }
            Self::ActivityRecord(value) => {
                let value = value.upgrade().ok_or_else(|| ordering_failure("ActivityRecord parent released"))?;
                (value.animation_children()?, value.parent_for_ordering(), Some(value))
            }
            Self::WindowState(value) => {
                let value = value.upgrade().ok_or_else(|| ordering_failure("WindowState parent released"))?;
                (value.animation_children()?, value.parent_for_ordering(), Some(value))
            }
            Self::WindowToken(value) => {
                let value = value.upgrade().ok_or_else(|| ordering_failure("WindowToken parent released"))?;
                (value.animation_children()?, value.parent_for_ordering(), Some(value))
            }
        };
        if !children.last().map_or(false, |top| same_container(top, child)) { return Ok(false); }
        match (parent, owner) {
            (Some(parent), Some(owner)) => parent.is_child_on_top(&owner),
            _ => Ok(true),
        }
    }

    pub(in crate::window_manager) fn position_child(&self, child: Arc<dyn DisplayAreaObject>,
        position: i32, including_parents: bool) -> Result<(), CallbackFailure> {
        match self {
            Self::Task(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("Task parent released"))?
                .position_child_for_launch(child, position, including_parents),
            Self::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("TDA parent released"))?
                .position_child_for_launch(child, position, including_parents),
            Self::DisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayArea parent released"))?
                .position_child_for_launch(child, position, including_parents),
            Self::ImeContainer(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ImeContainer parent released"))?
                .position_child_for_launch(child, position, including_parents),
            Self::DisplayContent(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayContent parent released"))?
                .position_policy_child_for_launch(child, position, including_parents),
            Self::ActivityRecord(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ActivityRecord parent released"))?
                .position_window_child(child, position, including_parents),
            Self::WindowState(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowState parent released"))?
                .position_window_child(child, position, including_parents),
            Self::WindowToken(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowToken parent released"))?
                .position_window_child(child, position, including_parents),
        }
    }

    pub(in crate::window_manager) fn is_attached(&self) -> Result<bool, CallbackFailure> {
        match self {
            Self::DisplayContent(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayContent parent released"))?.is_attached(),
            Self::DisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayArea parent released"))?.is_attached(),
            Self::ImeContainer(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ImeContainer parent released"))?.is_attached(),
            Self::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("TaskDisplayArea parent released"))?.is_attached(),
            Self::Task(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("Task parent released"))?.is_attached(),
            Self::ActivityRecord(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ActivityRecord parent released"))?.is_attached(),
            Self::WindowState(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowState parent released"))?.is_attached(),
            Self::WindowToken(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowToken parent released"))?.is_attached(),
        }
    }

    pub(in crate::window_manager) fn update_overlay_insets_state(&self, original: &WindowState)
        -> Result<(), CallbackFailure> {
        match self {
            Self::DisplayContent(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayContent parent released"))?
                .update_overlay_insets_state(original),
            Self::DisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayArea parent released"))?
                .update_overlay_insets_state(original),
            Self::ImeContainer(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ImeContainer parent released"))?
                .update_overlay_insets_state(original),
            Self::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("TDA parent released"))?
                .update_overlay_insets_state(original),
            Self::Task(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("Task parent released"))?
                .update_overlay_insets_state(original),
            Self::ActivityRecord(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ActivityRecord parent released"))?
                .update_overlay_insets_state(original),
            Self::WindowState(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowState parent released"))?
                .update_overlay_insets_state(original),
            Self::WindowToken(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowToken parent released"))?
                .update_overlay_insets_state(original),
        }
    }

    pub(in crate::window_manager) fn is_focusable(&self) -> Result<bool, CallbackFailure> {
        match self {
            Self::DisplayContent(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayContent parent released"))?.is_focusable(),
            Self::DisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayArea parent released"))?.is_focusable(),
            Self::ImeContainer(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ImeContainer parent released"))?.is_focusable(),
            Self::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("TaskDisplayArea parent released"))?.is_focusable(),
            Self::Task(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("Task parent released"))?.container_is_focusable(),
            Self::ActivityRecord(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ActivityRecord parent released"))?.is_focusable(),
            Self::WindowState(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowState parent released"))?.is_focusable(),
            Self::WindowToken(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowToken parent released"))?.is_focusable(),
        }
    }

    pub(in crate::window_manager) fn on_child_visible_requested_changed(&self, child: Option<&dyn DisplayAreaObject>)
        -> Result<(), CallbackFailure> {
        match self {
            Self::DisplayContent(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayContent parent released"))?.on_child_visible_requested_changed(child),
            Self::DisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("DisplayArea parent released"))?.on_child_visible_requested_changed(child),
            Self::ImeContainer(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ImeContainer parent released"))?.on_child_visible_requested_changed(child),
            Self::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("TaskDisplayArea parent released"))?.on_child_visible_requested_changed(child),
            Self::Task(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("Task parent released"))?.on_child_visible_requested_changed(child),
            Self::ActivityRecord(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("ActivityRecord parent released"))?.on_child_visible_requested_changed(child),
            Self::WindowState(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowState parent released"))?.on_child_visible_requested_changed(child),
            Self::WindowToken(parent) => parent.upgrade()
                .ok_or_else(|| ordering_failure("WindowToken parent released"))?.on_child_visible_requested_changed(child),
        }
    }

    pub(in crate::window_manager) fn configuration_pair(&self) -> Result<(Configuration, Configuration), String> {
        match self {
            Self::DisplayContent(parent) => parent.upgrade()
                .ok_or("DisplayContent parent released")?.configuration_pair_for_child(),
            Self::DisplayArea(parent) => parent.upgrade()
                .ok_or("DisplayArea parent released")?.configuration_pair(),
            Self::ImeContainer(parent) => parent.upgrade()
                .ok_or("ImeContainer parent released")?.configuration_pair(),
            Self::TaskDisplayArea(parent) => parent.upgrade()
                .ok_or("TaskDisplayArea parent released")?.configuration_pair(),
            Self::Task(parent) => parent.upgrade()
                .ok_or("Task parent released")?.configuration_pair(),
            Self::ActivityRecord(parent) => parent.upgrade()
                .ok_or("ActivityRecord parent released")?.window_configuration_pair(),
            Self::WindowState(parent) => parent.upgrade()
                .ok_or("WindowState parent released")?.configuration_pair(),
            Self::WindowToken(parent) => parent.upgrade()
                .ok_or("WindowToken parent released")?.configuration_pair_for_parent(),
        }
    }

    pub(in crate::window_manager) fn surface_for_child(&self) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        Ok(match self {
            Self::DisplayContent(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.surface_for_magnification(),
            Self::DisplayArea(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.surface_for_magnification(),
            Self::ImeContainer(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.surface_for_magnification(),
            Self::TaskDisplayArea(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.surface_for_magnification(),
            Self::Task(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.surface_for_magnification(),
            Self::ActivityRecord(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.surface_for_magnification(),
            Self::WindowState(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.surface_for_magnification(),
            Self::WindowToken(parent) => parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.surface_for_magnification(),
        })
    }
}

/// The original WindowContainer magnification virtuals and its own fields. This
/// facet is also implemented by DisplayContent, whose RootDisplayArea superclass
/// is stored inside that same allocation rather than an extra DisplayAreaObject.
pub(in crate::window_manager) trait MagnificationContainer: WindowContainerIdentity {
    fn surface_for_magnification(&self) -> Option<Arc<SurfaceControl>>;
    fn magnification_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure>;
    /// Original superclass fields, read without holding the Rust field guard
    /// across the actual SurfaceControl or child virtual calls.
    fn magnification_state(&self)
        -> Result<((i32, i32), Option<Arc<MagnificationSpec>>), CallbackFailure>;
    fn replace_magnification_spec(&self, specification: Option<Arc<MagnificationSpec>>)
        -> Result<Option<Arc<MagnificationSpec>>, CallbackFailure>;
    fn should_magnify(&self) -> Result<bool, CallbackFailure> {
        if self.surface_for_magnification().is_none() { return Ok(false); }
        let mut index = 0;
        loop {
            let children = self.magnification_children()?;
            if index >= children.len() { return Ok(true); }
            let child = Arc::clone(&children[index]);
            drop(children);
            if !child.should_magnify()? { return Ok(false); }
            index += 1;
        }
    }
    /// WindowContainer.applyMagnificationSpec. The virtual predicate decides
    /// whether this node or its live children receive the same specification.
    fn apply_magnification_spec(&self, transaction: &mut Transaction,
        specification: &Arc<MagnificationSpec>) -> Result<(), CallbackFailure> {
        if self.should_magnify()? {
            let surface = self.surface_for_magnification().ok_or_else(null_magnification_surface)?;
            transaction.set_diagonal_matrix(&surface, specification.scale(), specification.scale())?;
            let (position, _) = self.magnification_state()?;
            transaction.set_position(&surface, specification.offset_x() + position.0 as f32,
                specification.offset_y() + position.1 as f32)?;
            let previous = self.replace_magnification_spec(Some(Arc::clone(specification)))?;
            drop(previous);
        } else {
            self.clear_magnification_spec(transaction)?;
            let mut index = 0;
            loop {
                let children = self.magnification_children()?;
                if index >= children.len() { break; }
                let child = Arc::clone(&children[index]);
                drop(children);
                child.apply_magnification_spec(transaction, specification)?;
                index += 1;
            }
        }
        Ok(())
    }
    fn clear_magnification_spec(&self, transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        if self.magnification_state()?.1.is_some() {
            let surface = self.surface_for_magnification().ok_or_else(null_magnification_surface)?;
            transaction.set_diagonal_matrix(&surface, 1.0, 1.0)?;
            let (position, _) = self.magnification_state()?;
            transaction.set_position(&surface, position.0 as f32, position.1 as f32)?;
        }
        let previous = self.replace_magnification_spec(None)?;
        drop(previous);
        let mut index = 0;
        loop {
            let children = self.magnification_children()?;
            if index >= children.len() { break; }
            let child = Arc::clone(&children[index]);
            drop(children);
            child.clear_magnification_spec(transaction)?;
            index += 1;
        }
        Ok(())
    }
}

/// Temporary strong links for WindowContainer.compareTo's original parent
/// chains. DC/Root are the same allocations, not copied tree/order authority.
#[derive(Clone)]
enum OrderingContainer {
    Container(Arc<dyn DisplayAreaObject>),
    Display(Arc<DisplayContent>),
    Root(Arc<crate::window_manager::root_window_container::RootWindowContainer>),
}
impl OrderingContainer {
    fn identity(&self) -> *const () {
        match self {
            Self::Container(value) => Arc::as_ptr(value).cast::<()>(),
            Self::Display(value) => Arc::as_ptr(value).cast::<()>(),
            Self::Root(value) => Arc::as_ptr(value).cast::<()>(),
        }
    }
    fn parent(&self) -> Result<Option<Self>, CallbackFailure> {
        let parent = match self {
            Self::Root(_) => return Ok(None),
            Self::Display(display) => return display.root_for_visible_child_request()
                .map(|root| root.map(Self::Root)),
            Self::Container(value) => value.parent_for_ordering(),
        };
        parent.map(|parent| match parent {
            AreaParent::DisplayContent(value) => Ok(Self::Display(value.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?)),
            AreaParent::DisplayArea(value) => Ok(Self::Container(value.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?)),
            AreaParent::ImeContainer(value) => Ok(Self::Container(value.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?)),
            AreaParent::TaskDisplayArea(value) => Ok(Self::Container(value.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?)),
            AreaParent::Task(value) => Ok(Self::Container(value.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?)),
            AreaParent::ActivityRecord(value) => Ok(Self::Container(value.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?)),
            AreaParent::WindowState(value) => Ok(Self::Container(value.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?)),
            AreaParent::WindowToken(value) => Ok(Self::Container(value.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?)),
        }).transpose()
    }
    fn child_index(&self, child: &Self) -> Result<i32, CallbackFailure> {
        let identity = child.identity();
        let index = match self {
            Self::Container(value) => value.animation_children()?.iter()
                .position(|child| Arc::as_ptr(child).cast::<()>() == identity),
            Self::Display(value) => value.policy_area_child_snapshot().iter()
                .position(|child| Arc::as_ptr(child).cast::<()>() == identity),
            Self::Root(value) => return value.display_index_for_container_order(identity),
        };
        Ok(index.map_or(-1, |index| index as i32))
    }
    fn parent_chain(&self) -> Result<Vec<Self>, CallbackFailure> {
        let mut chain = Vec::new();
        let mut current = Some(self.clone());
        while let Some(value) = current {
            chain.push(value.clone());
            current = value.parent()?;
        }
        Ok(chain)
    }
}

pub(in crate::window_manager) fn compare_window_containers(first: Arc<dyn DisplayAreaObject>,
    other: Arc<dyn DisplayAreaObject>) -> Result<i32, CallbackFailure> {
    let first = OrderingContainer::Container(first);
    let other = OrderingContainer::Container(other);
    if first.identity() == other.identity() { return Ok(0); }
    let parent = first.parent()?;
    if let Some(parent) = parent {
        if other.parent()?.as_ref().map_or(false,|other| other.identity() == parent.identity()) {
            return Ok(if parent.child_index(&first)? > parent.child_index(&other)? { 1 } else { -1 });
        }
    }
    let mut first_chain = first.parent_chain()?;
    let mut other_chain = other.parent_chain()?;
    let mut common = None;
    while let (Some(first), Some(other)) = (first_chain.last(), other_chain.last()) {
        if first.identity() != other.identity() { break; }
        common = first_chain.pop();
        other_chain.pop();
    }
    let common = common.ok_or_else(|| ordering_failure(
        "WindowContainer unequal-hierarchy original chain formatter is not paired"))?;
    if common.identity() == first.identity() { return Ok(-1); }
    if common.identity() == other.identity() { return Ok(1); }
    let first = first_chain.last().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let other = other_chain.last().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(if common.child_index(first)? > common.child_index(other)? { 1 } else { -1 })
}

pub(in crate::window_manager) trait DisplayAreaObject: MagnificationContainer {
    /// Original WindowContainer.java831-854. Detached containers return zero;
    /// an absent child is not rejected, and Java int addition wraps at each sum.
    fn prefix_order_index(&self) -> Result<i32, CallbackFailure> {
        match self.parent_for_ordering() {
            Some(parent) => parent.prefix_order_index_for_child(self as *const Self as *const ()),
            None => Ok(0),
        }
    }
    fn prefix_order_index_for_child(&self, child: *const ()) -> Result<i32, CallbackFailure> {
        let mut order = 0_i32;
        for sibling in self.animation_children()? {
            if Arc::as_ptr(&sibling).cast::<()>() == child { break; }
            order = order.wrapping_add(sibling.tree_weight()?);
        }
        Ok(order.wrapping_add(self.prefix_order_index()?).wrapping_add(1))
    }
    /// Original WindowContainer.isVisible; concrete Activity/Window leaves
    /// return their committed visibility rather than visibleRequested.
    fn app_transition_visible(&self) -> Result<bool, CallbackFailure> {
        if let Some(window) = self.as_window_state() {
            return Ok(window.retained_window_reference().window.is_visible());
        }
        let count = self.animation_children()?.len();
        for index in (0..count).rev() {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if child.app_transition_visible()? { return Ok(true); }
        }
        Ok(false)
    }
    /// Default WindowContainer cannot become a remote/app animation target.
    fn can_create_app_transition_target(&self) -> bool { false }
    /// Actual SurfaceAnimator adapter, not isAnimating(TRANSITION)'s pending set.
    fn app_transition_animation(&self)
        -> Result<Option<Arc<dyn SurfaceAnimationAdapter>>, CallbackFailure> {
        if self.is_self_animating(0, 1)? {
            return Err(ordering_failure("WindowContainer actual app animation reader is not paired"));
        }
        Ok(None)
    }
    fn app_transition_has_source(&self, _activity: &ActivityRecord) -> Result<bool, CallbackFailure> {
        if self.app_transition_animation()?.is_some() {
            return Err(ordering_failure("WindowContainer actual app animation source reader is not paired"));
        }
        Ok(false)
    }
    fn app_animation_transit(&self) -> Result<(i32, i32), CallbackFailure> {
        Err(ordering_failure("WindowContainer active animation transit reader is not paired"))
    }
    /// Original WindowContainer superclass; only Task/TaskFragment overrides
    /// the closing-resize predicate (all other classes have asTaskFragment()==null).
    fn keep_closing_changing_start_bounds(&self) -> Result<bool, CallbackFailure> { Ok(false) }
    fn unfreeze_for_child_visibility(&self) -> Result<(), CallbackFailure> {
        Err(ordering_failure("WindowContainer concrete hidden-child freezer receiver is not paired"))
    }
    fn on_child_visibility_requested(&self, visible: bool) -> Result<(), CallbackFailure> {
        if !visible && !self.keep_closing_changing_start_bounds()? {
            self.unfreeze_for_child_visibility()?;
        }
        if let Some(parent) = self.parent_for_ordering() {
            parent.on_child_visibility_requested(visible)?;
        }
        Ok(())
    }
    /// Virtual delivery to an actual source of a container's SurfaceAnimator.
    /// Positive adapters for other concrete container types remain unpaired.
    fn on_animation_finished(&self, _animation_type: i32,
        _animation: Option<&dyn SurfaceAnimationAdapter>) -> Result<(), CallbackFailure> {
        Err(ordering_failure("WindowContainer concrete animation-finished receiver is not paired"))
    }
    fn reset_drag_resizing_change_reported(&self) -> Result<(), CallbackFailure> {
        let count = self.animation_children()?.len();
        for index in (0..count).rev() {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            child.reset_drag_resizing_change_reported()?;
        }
        Ok(())
    }
    /// Original inherited WindowContainer method; Task overrides after super.
    fn update_overlay_insets_state(&self, original: &WindowState) -> Result<(), CallbackFailure> {
        if let Some(parent) = self.parent_for_ordering() {
            parent.update_overlay_insets_state(original)?;
        }
        Ok(())
    }
    fn local_insets_sources(&self) -> Result<Option<LocalInsetsSources>, CallbackFailure>;
    /// Original WindowContainer updateAboveInsetsState: same local array merge,
    /// initial reverse count followed by live child reads and virtual calls.
    fn update_above_insets_state(&self, above: &Arc<Mutex<InsetsState>>,
        from_parent: Option<LocalInsetsSources>,
        changed: &mut Vec<crate::window_manager::window_state::WindowStateReference>) -> Result<(), CallbackFailure> {
        update_above_insets_state_superclass(self, above, from_parent, changed)
    }
    fn check_app_windows_ready_to_show(&self) -> Result<(), CallbackFailure> {
        // Original WindowContainer superclass virtual dispatch, preserving child z-order.
        for child in self.animation_children()?.into_iter().rev() {
            child.check_app_windows_ready_to_show()?;
        }
        Ok(())
    }
    /// Original WindowContainer transition-done superclass, with live reverse
    /// child reads. Never turn a real SurfaceFreezer leash into a null lease.
    fn on_app_transition_done(&self) -> Result<(), CallbackFailure> {
        if self.layer_state()?.freezer_leash.is_some() {
            return Err(ordering_failure("WindowContainer transition-done SurfaceFreezer unfreeze receiver is not paired"));
        }
        let count = self.animation_children()?.len();
        for index in (0..count).rev() {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            child.on_app_transition_done()?;
        }
        Ok(())
    }
    fn tree_weight(&self) -> Result<i32, CallbackFailure>;
    fn adjust_local_tree_weight(&self, delta: i32) -> Result<(), CallbackFailure>;
    fn adjust_tree_weight(&self, delta: i32) -> Result<(), CallbackFailure> {
        self.adjust_local_tree_weight(delta)?;
        if let Some(parent) = self.parent_for_ordering() { parent.adjust_tree_weight(delta)?; }
        Ok(())
    }
    fn layer_state(&self) -> Result<ContainerLayerState, CallbackFailure>;
    fn commit_layer(&self, layer: i32) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure>;
    fn needs_z_boost(&self) -> Result<bool, CallbackFailure> {
        if self.layer_state()?.needs_z_boost { return Ok(true); }
        for child in self.animation_children()? {
            if child.needs_z_boost()? { return Ok(true); }
        }
        Ok(false)
    }
    fn assign_layer(&self, transaction: &mut Transaction, layer: i32)
        -> Result<(), CallbackFailure> {
        assign_container_layer(self, transaction, layer)
    }
    fn commit_relative_layer(&self, _layer: i32, _relative: Arc<SurfaceControl>)
        -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        Err(ordering_failure("WindowContainer concrete relative-layer field receiver is not paired"))
    }
    fn assign_child_layers(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        assign_container_child_layers(|| self.animation_children(),
            || Ok(self.layer_state()?.overlay), transaction)
    }
    fn is_self_animating(&self, flags: i32, types: i32) -> Result<bool, CallbackFailure>;
    fn animation_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure>;
    /// One live mChildren read: the child at `index` (if any) and the current size, without
    /// copying the list (`usize::MAX` reads only the size).
    fn animation_child_at(&self, index: usize)
        -> Result<(Option<Arc<dyn DisplayAreaObject>>, usize), CallbackFailure>;
    /// Original WindowContainer.handleCompleteDeferredRemoval; true while a removal is
    /// still deferred. ActivityRecord, Task and WindowState add their original overrides.
    fn handle_complete_deferred_removal(self: Arc<Self>) -> Result<bool, CallbackFailure> {
        complete_children_deferred_removal(&|index| self.animation_child_at(index))
    }
    fn has_content_to_display(&self) -> Result<bool, CallbackFailure> {
        container_has_content_to_display(self)
    }
    /// Original getAnimatingContainer: self, parent chain, then ascending children.
    fn is_animating(&self, flags: i32, types: i32) -> Result<bool, CallbackFailure> {
        if self.is_self_animating(flags, types)? { return Ok(true); }
        if flags & 2 != 0 {
            let mut parent = self.parent_for_ordering();
            while let Some(current) = parent {
                let (animating, next) = current.animation_state_and_parent(flags, types)?;
                if animating { return Ok(true); }
                parent = next;
            }
        }
        if flags & 4 != 0 {
            for child in self.animation_children()? {
                if child.is_animating(flags & !2, types)? { return Ok(true); }
            }
        }
        Ok(false)
    }
    fn prepare_surfaces(&self) -> Result<(), CallbackFailure>;
    /// Original WindowContainer superclass dispatch; WindowState's leaf override
    /// must deliver its own client's current token visibility when that class is added.
    fn send_app_visibility_to_clients(&self) -> Result<(), CallbackFailure> {
        let count = self.animation_children()?.len();
        for index in (0..count).rev() {
            let child = self.animation_children()?.get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            child.send_app_visibility_to_clients()?;
        }
        Ok(())
    }
    fn for_all_windows_top_to_bottom(&self,
        callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
            -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure>;
    fn for_all_windows_bottom_to_top(&self,
        callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
            -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
        let mut index = 0;
        loop {
            let children = self.animation_children()?;
            if index >= children.len() { break; }
            let child = Arc::clone(&children[index]);
            drop(children);
            if child.for_all_windows_bottom_to_top(callback)? { return Ok(true); }
            index += 1;
        }
        Ok(false)
    }
    fn is_attached(&self) -> Result<bool, CallbackFailure>;
    fn is_focusable(&self) -> Result<bool, CallbackFailure>;
    /// The concrete child's original getOrientation(candidate) override.
    fn orientation_for_parent(&self, candidate: i32) -> Result<i32, CallbackFailure>;
    /// WindowContainer.providesOrientation, evaluated after that child's virtual read.
    fn provides_orientation_for_parent(&self) -> Result<bool, CallbackFailure>;
    /// Original WindowContainer default is the same nullable parent's virtual
    /// predicate. DisplayArea/Task/ActivityRecord override their own gates below.
    fn handles_orientation_change(&self, orientation: i32) -> Result<bool, CallbackFailure> {
        self.parent_for_ordering().map_or(Ok(false), |parent|
            parent.handles_orientation_change(orientation))
    }
    /// Keeps the same source allocation live while recursively reading its source.
    fn last_orientation_source(self: Arc<Self>)
        -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure>;
    fn show_wallpaper(&self) -> Result<bool, String> {
        Err("WindowContainer.showWallpaper child receiver is not paired".into())
    }
    /// The original stored WindowContainer.mVisibleRequested, not committed visibility.
    fn visible_requested(&self) -> Result<bool, String> {
        Err("WindowContainer visibleRequested reader is not paired for this child type".into())
    }
    /// A Task child remains the very same WindowContainer child used by Root,
    /// Supervisor and configuration traversal; no parallel Activity registry.
    fn as_activity_record(self: Arc<Self>) -> Option<Arc<ActivityRecord>> { None }
    /// Original WindowToken identity for the non-Activity concrete subclass.
    fn as_non_activity_window_token(self: Arc<Self>) -> Option<Arc<crate::window_manager::window_token::WindowToken>> { None }
    /// Original WindowContainer.asWindowState default; the concrete WindowState must
    /// override this with a borrow of itself, not an allocation or Root lookup.
    fn as_window_state(&self) -> Option<&dyn crate::window_manager::root_window_container::RootWindowState> { None }
    /// Original WindowContainer.asTask identity; never constructs a second Task value.
    fn as_task(self: Arc<Self>) -> Option<Arc<crate::window_manager::task::Task>> { None }
    fn as_task_display_area(self: Arc<Self>) -> Option<Arc<TaskDisplayArea>> { None }
    fn as_display_area(self: Arc<Self>) -> Option<Arc<DisplayAreaNode>> { None }
    fn as_ime_container(self: Arc<Self>) -> Option<Arc<crate::window_manager::display_content::ImeContainer>> { None }
    /// Original WindowContainer.getName, including arbitrary WindowState title units.
    fn area_name(&self) -> Vec<u16>;
    /// DisplayArea.Type.typeOf, not a fabricated type for other WindowContainers.
    fn area_type(&self) -> Result<DisplayAreaType, CallbackFailure>;
    fn surface_control(&self) -> Option<Arc<SurfaceControl>>;
    fn pending_transaction(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure>;
    fn set_surface_control(&self, surface: Arc<SurfaceControl>);
    fn has_parent(&self) -> bool;
    fn parent_for_ordering(&self) -> Option<AreaParent>;
    fn window_configuration_for_ordering(&self)
        -> Result<native_framework::WindowConfiguration, CallbackFailure>;
    fn set_parent(&self, parent: AreaParent) -> Result<(), CallbackFailure>;
    fn on_display_changed(&self, display: &Arc<DisplayContent>) -> Result<(), CallbackFailure>;
    fn update_organizers(&self) -> Result<(), CallbackFailure>;
    fn on_configuration_changed(&self, parent_full: &dyn ConfigurationFieldAccess) -> Result<(), CallbackFailure>;
    /// Separate ConfigurationContainer merged pass, before full child dispatch.
    fn on_merged_configuration_for_parent(&self) -> Result<(), CallbackFailure> {
        Err(ordering_failure("WindowContainer child merged configuration receiver is not paired"))
    }
    /// ActivityRecord's predicate when Root visits the same Task child list for a
    /// QUERY_PACKAGE_RESTART. Non-Activity children must not be silently skipped.
    fn matches_force_stop_activity(&self, _package_name: Option<&str>,
        _even_persistent: bool, _user_id: i32) -> Result<bool, String> {
        Err("Root activity traversal reached a non-ActivityRecord child".into())
    }
}

/// Original WindowContainer.assignLayer superclass body, shared with WindowState's
/// override after its starting/IME predicates. The original controller distinguishes
/// WindowStates from other containers when building finish layers.
pub(in crate::window_manager) fn assign_container_layer<C: DisplayAreaObject + ?Sized>(container: &C,
    transaction: &mut Transaction, layer: i32) -> Result<(), CallbackFailure> {
    let state = container.layer_state()?;
    let can_assign = if container.as_window_state().is_some() {
        state.controller.can_assign_window_layers()
    } else { state.controller.can_assign_non_window_layers() };
    if !can_assign { return Ok(()); }
    if layer == state.last_layer && state.relative_to.is_none() { return Ok(()); }
    let Some(surface) = container.surface_control() else { return Ok(()); };
    let target = state.freezer_leash.or(state.animator_leash).unwrap_or(surface);
    transaction.set_layer(&target, layer)?;
    let previous = container.commit_layer(layer)?;
    drop(previous);
    Ok(())
}

/// Original assignRelativeLayer: unlike assignLayer it has no transition
/// canAssignLayers gate. Wrapper identity, not same-native-surface, is compared.
pub(in crate::window_manager) fn assign_container_relative_layer<C: DisplayAreaObject + ?Sized>(container: &C,
    transaction: &mut Transaction, relative: Arc<SurfaceControl>, layer: i32, force: bool)
    -> Result<(), CallbackFailure> {
    let state = container.layer_state()?;
    let changed = layer != state.last_layer || !state.relative_to.as_ref()
        .map_or(false, |previous| Arc::ptr_eq(previous, &relative));
    if let Some(surface) = container.surface_control() {
        if changed || force {
            let target = state.freezer_leash.or(state.animator_leash).unwrap_or(surface);
            transaction.set_relative_layer(&target, &relative, layer)?;
            let retired = container.commit_relative_layer(layer, relative)?;
            drop(retired);
        }
    }
    Ok(())
}

pub(in crate::window_manager) fn assign_container_child_layers(
    mut children: impl FnMut() -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure>,
    mut overlay: impl FnMut() -> Result<Option<Arc<dyn ContainerOverlay>>, CallbackFailure>,
    transaction: &mut Transaction) -> Result<(), CallbackFailure> {
    let mut layer: i32 = 0;
    for boosted in [false, true] {
        let mut index = 0;
        loop {
            let current = children()?;
            if index >= current.len() { break; }
            let child = Arc::clone(&current[index]);
            drop(current);
            if !boosted { child.assign_child_layers(transaction)?; }
            if child.needs_z_boost()? == boosted {
                child.assign_layer(transaction, layer)?;
                layer = layer.wrapping_add(1);
            }
            index += 1;
        }
    }
    if let Some(overlay) = overlay()? { overlay.set_layer(transaction, layer)?; }
    Ok(())
}

/// The one WindowContainer superclass body, also called by ImeContainer after
/// its own original skip predicate. No traversal state is retained here.
pub(in crate::window_manager) fn update_above_insets_state_superclass<C: DisplayAreaObject + ?Sized>(
    container: &C, above: &Arc<Mutex<InsetsState>>, from_parent: Option<LocalInsetsSources>,
    changed: &mut Vec<crate::window_manager::window_state::WindowStateReference>) -> Result<(), CallbackFailure> {
    let merged = merge_local_insets_sources(from_parent, container.local_insets_sources()?);
    let count = container.animation_children()?.len();
    for index in (0..count).rev() {
        let child = container.animation_children()?.get(index).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        child.update_above_insets_state(above, Some(Arc::clone(&merged)), changed)?;
    }
    Ok(())
}

/// WindowContainer's child traversal. Each child keeps its original virtual traversal;
/// WindowState supplies its own sublayer ordering when actual windows are inserted.
pub(in crate::window_manager) fn visit_windows_top_to_bottom(children: Vec<Arc<dyn DisplayAreaObject>>,
    callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
        -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
    for child in children.into_iter().rev() {
        if child.for_all_windows_top_to_bottom(callback)? { return Ok(true); }
    }
    Ok(false)
}

pub(in crate::window_manager) fn ordering_failure(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message.into()))
}

fn null_magnification_surface() -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&
        "Attempt to invoke direct method 'void android.view.SurfaceControl.checkNotReleased()' on a null object reference"
            .to_utf16_vec()))
}

pub(in crate::window_manager) fn same_container(first: &Arc<dyn DisplayAreaObject>,
    second: &Arc<dyn DisplayAreaObject>) -> bool {
    std::ptr::eq(Arc::as_ptr(first) as *const (), Arc::as_ptr(second) as *const ())
}

/// Original getAnimatingContainer(PARENTS, types), retaining each same container
/// while reading its actual SurfaceAnimator. Pending transition membership is not
/// substituted for an active adapter.
pub(in crate::window_manager) enum AppTransitionAnimatingContainer {
    Window(Arc<dyn DisplayAreaObject>),
    Display(Arc<DisplayContent>),
}
impl AppTransitionAnimatingContainer {
    pub(in crate::window_manager) fn is_animating(&self, flags: i32, types: i32) -> Result<bool, CallbackFailure> {
        match self {
            Self::Window(container) => container.is_animating(flags, types),
            Self::Display(display) => display.is_self_animating_for_container(types),
        }
    }
    pub(in crate::window_manager) fn app_animation_transit(&self) -> Result<(i32, i32), CallbackFailure> {
        match self {
            Self::Window(container) => container.app_animation_transit(),
            Self::Display(display) => display.app_animation_transit(),
        }
    }
    pub(in crate::window_manager) fn app_transition_animation(&self) -> Result<Option<Arc<dyn SurfaceAnimationAdapter>>, CallbackFailure> {
        match self {
            Self::Window(container) => container.app_transition_animation(),
            Self::Display(display) => display.app_transition_animation(),
        }
    }
    pub(in crate::window_manager) fn app_transition_has_source(&self, activity: &ActivityRecord) -> Result<bool, CallbackFailure> {
        match self {
            Self::Window(container) => container.app_transition_has_source(activity),
            Self::Display(display) => display.app_transition_has_source(activity),
        }
    }
}
/// Original WindowContainer.handleCompleteDeferredRemoval child loop: last to first over the
/// live list (mChildren.get(i)); once a descendant's removal emptied this level, nothing
/// here is still deferred.
pub(in crate::window_manager) fn complete_children_deferred_removal(
    child_at: &dyn Fn(usize) -> Result<(Option<Arc<dyn DisplayAreaObject>>, usize), CallbackFailure>)
    -> Result<bool, CallbackFailure> {
    let mut still_deferring = false;
    let mut index = child_at(usize::MAX)?.1;
    while index > 0 {
        index -= 1;
        let child = child_at(index)?.0.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        still_deferring |= child.handle_complete_deferred_removal()?;
        if child_at(usize::MAX)?.1 == 0 { return Ok(false); }
    }
    Ok(still_deferring)
}
/// The indexed live read behind animation_child_at.
pub(in crate::window_manager) fn child_at(children: &[Arc<dyn DisplayAreaObject>], index: usize)
    -> (Option<Arc<dyn DisplayAreaObject>>, usize) {
    (children.get(index).cloned(), children.len())
}

pub(in crate::window_manager) fn app_transition_animating_container(mut container: Arc<dyn DisplayAreaObject>, types: i32)
    -> Result<Option<AppTransitionAnimatingContainer>, CallbackFailure> {
    loop {
        if container.is_self_animating(0, types)? { return Ok(Some(AppTransitionAnimatingContainer::Window(container))); }
        let Some(parent) = container.parent_for_ordering() else { return Ok(None); };
        if let AreaParent::DisplayContent(display) = &parent {
            let display = display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return Ok(if display.is_self_animating_for_container(types)? {
                Some(AppTransitionAnimatingContainer::Display(display))
            } else { None });
        }
        container = parent.app_transition_target_parent()?.expect("non-display ancestor");
    }
}

pub(in crate::window_manager) fn unknown_display_area_container(description: &[u16]) -> CallbackFailure {
    let mut message: Vec<u16> = "Unknown container: ".to_utf16_vec();
    message.extend_from_slice(description);
    native_throwable_sdk::illegal_argument_message(Some(&message))
}

pub(in crate::window_manager) fn container_always_on_top(child: &Arc<dyn DisplayAreaObject>)
    -> Result<bool, CallbackFailure> {
    if let Some(task) = Arc::clone(child).as_task() { return task.is_always_on_top_for_ordering(); }
    let window = child.window_configuration_for_ordering()?;
    Ok(window_always_on_top(&window))
}

pub(in crate::window_manager) fn window_always_on_top(window: &native_framework::WindowConfiguration)
    -> bool {
    window.windowing_mode == 2 || window.activity_type == 5
        || window.always_on_top == 1 && matches!(window.windowing_mode, 5 | 6)
}

/// DisplayArea.findPositionForChildDisplayArea, on the same mutable child list.
/// All field reads complete before the caller takes its mutation mutex.
pub(in crate::window_manager) fn display_area_child_position(children: &[Arc<dyn DisplayAreaObject>],
    child: &Arc<dyn DisplayAreaObject>, requested: i32) -> Result<i32, CallbackFailure> {
    if Arc::clone(child).as_task().is_some() { return Ok(requested); }
    if !children.iter().any(|value| same_container(value, child)) {
        let mut message: Vec<u16> = "positionChildAt: ".to_utf16_vec();
        message.extend(child.area_name());
        message.extend(" is not a child".encode_utf16());
        return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
    }
    let kind = child.area_type()?;
    let mut max = 0;
    for index in (1..children.len()).rev() {
        if children[index].area_type()? == kind { max = index as i32; break; }
    }
    let mut min = 0;
    for (index, value) in children.iter().enumerate() {
        if value.area_type()? == kind { min = index as i32; break; }
    }
    let mut always = 0;
    for index in min..=max {
        if container_always_on_top(&children[index as usize])? { always += 1; }
    }
    let (min, max) = if container_always_on_top(child)? {
        (max - always + 1, max)
    } else { (min, max - always) };
    Ok(requested.min(max).max(min))
}

pub(in crate::window_manager) fn check_display_area_child_order(kind: DisplayAreaType,
    children: &[Arc<dyn DisplayAreaObject>], child: &Arc<dyn DisplayAreaObject>)
    -> Result<(), CallbackFailure> {
    let child_kind = child.area_type()?;
    let message = match kind {
        DisplayAreaType::AboveTasks if child_kind != kind => Some("ABOVE_TASKS can only contain ABOVE_TASKS"),
        DisplayAreaType::BelowTasks if child_kind != kind => Some("BELOW_TASKS can only contain BELOW_TASKS"),
        _ => None,
    };
    if let Some(message) = message {
        return Err(native_throwable_sdk::illegal_state_message(
            Some(&message.to_utf16_vec())));
    }
    if Arc::clone(child).as_task().is_some() { return Ok(()); }
    for pair in children.windows(2) {
        if !same_container(&pair[0], child) && !same_container(&pair[1], child) { continue; }
        let bottom = pair[0].area_type()?;
        let top = pair[1].area_type()?;
        let type_name = |kind| match kind {
            DisplayAreaType::AboveTasks => "ABOVE_TASKS",
            DisplayAreaType::BelowTasks => "BELOW_TASKS",
            DisplayAreaType::Any => "ANY",
        };
        if bottom != DisplayAreaType::BelowTasks && top == DisplayAreaType::BelowTasks {
            return Err(native_throwable_sdk::illegal_state_message(
                Some(&format!("{} must be above BELOW_TASKS", type_name(bottom))
                    .to_utf16_vec())));
        }
        if bottom == DisplayAreaType::AboveTasks && top != DisplayAreaType::AboveTasks {
            return Err(native_throwable_sdk::illegal_state_message(
                Some(&format!("{} must be below ABOVE_TASKS", type_name(top))
                    .to_utf16_vec())));
        }
    }
    Ok(())
}

/// The original nullable orientation-source link; only self representation differs from Java.
#[derive(Clone)]
pub(in crate::window_manager) enum ContainerOrientationSource {
    SelfContainer,
    Child(Arc<dyn DisplayAreaObject>),
}

/// WindowContainer.getOrientation. The short accessor represents only Rust's
/// field borrowing; no child virtual call or retirement runs under that borrow.
pub(in crate::window_manager) fn container_orientation(
    mut candidate: i32,
    provides_orientation: impl FnOnce() -> Result<bool, CallbackFailure>,
    with_container: impl Fn(&mut dyn FnMut(&mut WindowContainerState)) -> Result<(), CallbackFailure>,
) -> Result<i32, CallbackFailure> {
    let mut former = None;
    with_container(&mut |container| former = container.replace_orientation_source(None))?;
    drop(former.take());
    if !provides_orientation()? { return Ok(SCREEN_ORIENTATION_UNSET); }
    let mut override_orientation = SCREEN_ORIENTATION_UNSPECIFIED;
    with_container(&mut |container| override_orientation = container.override_orientation())?;
    if override_orientation != SCREEN_ORIENTATION_UNSET
        && override_orientation != SCREEN_ORIENTATION_UNSPECIFIED {
        with_container(&mut |container| former = container.replace_orientation_source(
            Some(ContainerOrientationSource::SelfContainer)))?;
        drop(former.take());
        return Ok(override_orientation);
    }
    let mut count = 0;
    with_container(&mut |container| count = container.children.len())?;
    for index in (0..count).rev() {
        // Original getChildAt observes the live list after each previous virtual call.
        let mut child = None;
        with_container(&mut |container| child = container.children.get(index).cloned())?;
        let child = child.ok_or_else(|| ordering_failure(
            "WindowContainer orientation child index changed; original bounds error is not paired"))?;
        let orientation = child.orientation_for_parent(if candidate == 3 { 3 }
            else { SCREEN_ORIENTATION_UNSET })?;
        if orientation == 3 {
            candidate = orientation;
            with_container(&mut |container| former = container.replace_orientation_source(
                Some(ContainerOrientationSource::Child(child.clone()))))?;
            drop(former.take());
            continue;
        }
        if orientation == SCREEN_ORIENTATION_UNSET { continue; }
        if child.provides_orientation_for_parent()?
            || orientation != SCREEN_ORIENTATION_UNSPECIFIED {
            with_container(&mut |container| former = container.replace_orientation_source(
                Some(ContainerOrientationSource::Child(child.clone()))))?;
            drop(former.take());
            return Ok(orientation);
        }
    }
    Ok(candidate)
}

/// getLastOrientationSource recursively follows actual allocations after field borrowing ends.
pub(in crate::window_manager) fn deepest_orientation_source(
    this: Arc<dyn DisplayAreaObject>, source: Option<ContainerOrientationSource>,
) -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
    match source {
        None => Ok(None),
        Some(ContainerOrientationSource::SelfContainer) => Ok(Some(this)),
        Some(ContainerOrientationSource::Child(child)) => {
            match Arc::clone(&child).last_orientation_source()? {
                Some(source) => Ok(Some(source)),
                None => Ok(Some(child)),
            }
        }
    }
}

/// Original forAllActivities traversal, retaining each actual child across its callback.
pub(in crate::window_manager) fn visit_activities_top_to_bottom(
    children: impl Fn() -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure>,
    callback: &mut dyn FnMut(&Arc<ActivityRecord>) -> Result<bool, CallbackFailure>)
    -> Result<bool, CallbackFailure> {
    let count = children()?.len();
    for index in (0..count).rev() {
        let child = children()?.get(index).cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        if let Some(record) = child.clone().as_activity_record() {
            if callback(&record)? { return Ok(true); }
        } else if visit_activities_top_to_bottom(|| child.animation_children(), callback)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// WindowContainer.getActivity(predicate, boundary, false, true). Every recursive
/// lookup keeps the selected child alive and re-reads later siblings after its predicate.
/// The borrowed supplier has one recursive Rust type; it still queries live children
/// at each original access and does not capture a hierarchy snapshot or extra state.
pub(in crate::window_manager) fn orientation_defining_activity_from_boundary(
    children: &dyn Fn() -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure>,
    boundary: &ActivityRecord, boundary_found: &mut bool,
) -> Result<Option<Arc<ActivityRecord>>, CallbackFailure> {
    let count = children()?.len();
    for index in (0..count).rev() {
        let child = children()?.get(index).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        if let Some(record) = Arc::clone(&child).as_activity_record() {
            if std::ptr::eq(record.as_ref(), boundary) { *boundary_found = true; continue; }
            if *boundary_found {
                if record.is_finishing() { continue; }
                let orientation = record.override_orientation_for_parent()?;
                if orientation != -2 && orientation != 3 { return Ok(Some(record)); }
            }
        } else if let Some(found) = orientation_defining_activity_from_boundary(
            &|| child.animation_children(), boundary, boundary_found)? { return Ok(Some(found)); }
    }
    Ok(None)
}

/// WindowContainer.getTask(predicate, true): live reverse children, then the Task itself.
pub(in crate::window_manager) fn first_fullscreen_task(
    children: &dyn Fn() -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure>,
) -> Result<Option<Arc<crate::window_manager::task::Task>>, CallbackFailure> {
    let count = children()?.len();
    for index in (0..count).rev() {
        let child = children()?.get(index).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        if let Some(found) = first_fullscreen_task(&|| child.animation_children())? { return Ok(Some(found)); }
        if let Some(task) = Arc::clone(&child).as_task() {
            if task.windowing_mode_for_launch()? == 1 { return Ok(Some(task)); }
        }
    }
    Ok(None)
}

/// The original top-to-bottom reduce visits nested TDAs before each TDA itself.
/// Task children are not DisplayAreas and therefore are not visited here.
fn reduce_descendant_task_display_area_orientation(
    children: Vec<Arc<dyn DisplayAreaObject>>, candidate: i32, mut orientation: i32,
) -> Result<i32, CallbackFailure> {
    for child in children.into_iter().rev() {
        if let Some(area) = Arc::clone(&child).as_task_display_area() {
            orientation = reduce_descendant_task_display_area_orientation(
                area.child_snapshot(), candidate, orientation)?;
            if orientation == SCREEN_ORIENTATION_UNSET {
                orientation = area.orientation_for_parent(candidate)?;
            }
        } else if let Some(area) = child.as_display_area() {
            if area.area_type()? == DisplayAreaType::Any {
                orientation = reduce_descendant_task_display_area_orientation(
                    area.child_snapshot(), candidate, orientation)?;
            }
        }
    }
    Ok(orientation)
}

/// DisplayArea.Tokens.getOrientation's actual WindowState predicate and source write.
/// Accessors only borrow local fields; the window visitor and policy calls run outside them.
pub(in crate::window_manager) fn tokens_orientation(
    candidate: i32,
    with_container: impl Fn(&mut dyn FnMut(&mut WindowContainerState)) -> Result<(), CallbackFailure>,
    mut visit: impl FnMut(&mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
        -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure>,
    last_keyguard_orientation: impl Fn(Option<i32>) -> Result<i32, CallbackFailure>,
) -> Result<i32, CallbackFailure> {
    let mut previous = None;
    with_container(&mut |container| previous = container.replace_orientation_source(None))?;
    drop(previous.take());
    let mut selected = None;
    visit(&mut |window| {
        if !window.is_visible() || !window.legacy_policy_visibility_after_animation() {
            return Ok(false);
        }
        let mut display = Ok(None);
        with_container(&mut |container| display = container.display_content())?;
        let display = display.map_err(ordering_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !display.is_orienting_visible_window_for_tokens(window)? { return Ok(false); }
        selected = Some(window.retained_window_reference());
        Ok(true)
    })?;
    let Some(window) = selected else { return Ok(candidate); };
    let mut requested = window.requested_screen_orientation();
    if window.window_type() == 2040 {
        if !matches!(requested, SCREEN_ORIENTATION_UNSET | SCREEN_ORIENTATION_UNSPECIFIED) {
            last_keyguard_orientation(Some(requested))?;
        } else { requested = last_keyguard_orientation(None)?; }
    }
    let source = window.orientation_container_reference();
    with_container(&mut |container| previous = container.replace_orientation_source(
        Some(ContainerOrientationSource::Child(Arc::clone(&source)))))?;
    drop(previous);
    Ok(requested)
}

/// Original WindowContainer.setOrientation(orientation, requestingActivity).
/// The ActivityClient caller holds the original ATMS/WMS global monitor; each
/// concrete field projection ends before configuration or ancestor callbacks.
pub(in crate::window_manager) fn set_orientation_for_activity(record: &Arc<ActivityRecord>, orientation: i32)
    -> Result<(), CallbackFailure> {
    if record.override_orientation_for_parent()? == orientation { return Ok(()); }
    record.with_container_for_removal(|container| container.override_orientation = orientation)?;
    if let Some(parent) = record.parent_for_ordering() {
        // Java's local parent stays strong even if a configuration callback detaches it.
        let _parent_source = match &parent {
            AreaParent::DisplayContent(parent) => (Some(parent.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?), None),
            _ => (None, parent.app_transition_target_parent()?),
        };
        let current = record.with_container_for_removal(|container|
            container.full_configuration().orientation)?;
        if current != record.requested_configuration_orientation_for_launch(false)? {
            let mode = record.windowing_mode_for_visibility().map_err(ordering_failure)?;
            if (mode != 0 && mode != 1) || !record.handles_orientation_change(orientation)? {
                let full=parent.configuration_source_for_tree(ConfigurationContainerMember::Full)?;
                record.on_configuration_changed(&full)?;
            }
        }
        record.on_descendant_orientation_changed(Some(record))?;
    }
    Ok(())
}

pub(in crate::window_manager) struct WindowContainerState {
    waiting_for_drawn: crate::window_manager::root_window_container::DrawnWindowWaitState,
    service: Weak<WindowManagerService>,
    tree_weight: i32,
    configuration: ConfigurationContainerState,
    is_focusable: bool,
    visible_requested: bool,
    reparenting: bool,
    children: Vec<Arc<dyn DisplayAreaObject>>,
    local_insets_sources: Option<LocalInsetsSources>,
    insets_source_providers: Option<ContainerInsetsProviders>,
    display_content: Option<Weak<DisplayContent>>,
    override_orientation: i32,
    // Original mLastOrientationSource. A self marker avoids a Rust self-cycle;
    // child references retain the same actual child allocation, not a token lookup.
    last_orientation_source: Option<ContainerOrientationSource>,
    transition_controller: Arc<ActivityTaskTransitionController>,
    pending_transaction: Arc<Mutex<Option<Transaction>>>,
    sync_transaction: Arc<Mutex<Option<Transaction>>>,
    animator: SurfaceAnimatorState,
    freezer: SurfaceFreezerState,
    committed_reparent_to_animation_leash: bool,
    animation_leash: Option<Arc<SurfaceControl>>,
    sync_state: i32,
    sync_group: Option<Weak<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>>,
    sync_method_override: i32,
    sync_transaction_commit_callback_depth: i32,
    needs_z_boost: bool,
    needs_animation_bounds_layer: bool,
    launch_task_behind: bool,
    // Original WindowContainer's ordered ArraySet, populated by the admitted
    // LocalAnimationAdapter producer. A new container still starts empty.
    surface_animation_sources: Vec<Arc<dyn DisplayAreaObject>>,
    #[allow(dead_code)] // Legacy transition producer is not yet paired.
    transit: i32,
    #[allow(dead_code)] // Same inherited mTransitFlags; reset by ActivityRecord.
    transit_flags: i32,
    last_layer: i32,
    last_relative_to_layer: Option<Arc<SurfaceControl>>,
    last_surface_position: (i32, i32),
    last_delta_rotation: i32,
    overlay: Option<Arc<dyn ContainerOverlay>>,
    last_magnification_spec: Option<Arc<MagnificationSpec>>,
}

/// A short projection of WindowContainer.getPendingTransaction/getSyncTransaction.
/// Resolving the attached display happens after the concrete container field borrow;
/// this does not copy a transaction or move it out of its original owner.
pub(in crate::window_manager) enum ContainerTransactionReference {
    Local(Arc<Mutex<Option<Transaction>>>),
    Display(Weak<DisplayContent>),
}

impl ContainerTransactionReference {
    pub(in crate::window_manager) fn owner(self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        match self {
            Self::Local(owner) => Ok(owner),
            Self::Display(display) => display.upgrade()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .pending_transaction_for_container(),
        }
    }
}

pub(in crate::window_manager) trait ContainerOverlay: Send + Sync {
    fn set_parent(&self, transaction: &mut Transaction, parent: &Arc<SurfaceControl>)
        -> Result<(), CallbackFailure>;
    fn set_layer(&self, transaction: &mut Transaction, layer: i32) -> Result<(), CallbackFailure>;
    fn set_visibility(&self, transaction: &mut Transaction, visible: bool) -> Result<(), CallbackFailure>;
    fn release(&self) -> Result<(), CallbackFailure>;
    /// Original TrustedOverlayHost dispatch to its actual registered overlays.
    fn dispatch_configuration_changed(&self, configuration: &dyn ConfigurationFieldAccess)
        -> Result<(), CallbackFailure>;
    /// Original TrustedOverlayHost notification to its actual registered overlays.
    fn dispatch_insets_changed(&self, state: Arc<Mutex<InsetsState>>, bounds: Rect)
        -> Result<(), CallbackFailure>;
}

/// The original WindowContainerListener removal callback. A real registration
/// retains its own listener; construction never installs a success placeholder.
pub(in crate::window_manager) trait WindowContainerRemovalListener:
    crate::window_manager::root_window_container::ConfigurationContainerListener {
    fn on_removed(&self) -> Result<(), CallbackFailure>;
    fn on_display_changed(&self, _display: Option<&Arc<DisplayContent>>)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original WindowContainerListener default method is empty. Registered
    /// listeners with a visibility consumer override it on the same object.
    fn on_visible_requested_changed(&self, _visible: bool) -> Result<(), CallbackFailure> {
        Ok(())
    }
}

pub(in crate::window_manager) struct ContainerLayerState {
    controller: Arc<ActivityTaskTransitionController>,
    needs_z_boost: bool,
    last_layer: i32,
    relative_to: Option<Arc<SurfaceControl>>,
    pub(in crate::window_manager) animator_leash: Option<Arc<SurfaceControl>>,
    pub(in crate::window_manager) freezer_leash: Option<Arc<SurfaceControl>>,
    pub(in crate::window_manager) overlay: Option<Arc<dyn ContainerOverlay>>,
}

impl ContainerLayerState {
    pub(in crate::window_manager) fn has_animator_leash(&self) -> bool { self.animator_leash.is_some() }
    pub(in crate::window_manager) fn last_layer(&self) -> i32 { self.last_layer }
}

impl WindowContainerState {
    pub(in crate::window_manager) fn window_manager_service(&self) -> Option<Arc<WindowManagerService>> {
        self.service.upgrade()
    }
    pub(in crate::window_manager) fn local_insets_sources(&self) -> Option<LocalInsetsSources> {
        self.local_insets_sources.clone()
    }
    pub(in crate::window_manager) fn insets_source_providers(&self) -> Option<ContainerInsetsProviders> {
        self.insets_source_providers.clone()
    }
    pub(in crate::window_manager) fn get_or_create_insets_source_providers(&mut self) -> ContainerInsetsProviders {
        self.insets_source_providers.get_or_insert_with(|| Arc::new(Mutex::new(BTreeMap::new()))).clone()
    }
    pub(in crate::window_manager) fn configuration_container_fields(&mut self)->&mut ConfigurationContainerState{&mut self.configuration}
    pub(in crate::window_manager) fn has_requested_override_configuration(&self)->bool{self.configuration.has_requested_override()}
    pub(in crate::window_manager) fn requested_override_configuration(&self) -> &Configuration {
        self.configuration.requested_override()
    }
    pub(in crate::window_manager) fn requested_override_configuration_mut(&mut self) -> &mut Configuration {
        self.configuration.requested_override_mut()
    }
    pub(in crate::window_manager) fn tree_weight(&self) -> i32 { self.tree_weight }
    pub(in crate::window_manager) fn is_reparenting(&self) -> bool { self.reparenting }
    pub(in crate::window_manager) fn set_reparenting(&mut self, value: bool) { self.reparenting = value; }
    pub(in crate::window_manager) fn adjust_tree_weight(&mut self, delta: i32) {
        self.tree_weight = self.tree_weight.wrapping_add(delta);
    }
    pub(in crate::window_manager) fn clear_display_content(&mut self) { self.display_content = None; }
    /// Original onDisplayChanged clears the existing SparseArray, not the
    /// nullable field. Return its retired Sources past the container borrow.
    pub(in crate::window_manager) fn clear_local_insets_sources(&mut self) -> Vec<InsetsSource> {
        let Some(sources) = &self.local_insets_sources else { return Vec::new(); };
        std::mem::take(&mut *sources.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
            .into_values().collect()
    }
    pub(in crate::window_manager) fn layer_state(&self) -> ContainerLayerState {
        ContainerLayerState {
            controller: self.transition_controller(), needs_z_boost: self.needs_z_boost,
            last_layer: self.last_layer, relative_to: self.last_relative_to_layer.clone(),
            animator_leash: self.animator.leash.clone(), freezer_leash: self.freezer.leash.clone(),
            overlay: self.overlay.clone(),
        }
    }
    pub(in crate::window_manager) fn commit_layer(&mut self, layer: i32) -> Option<Arc<SurfaceControl>> {
        self.last_layer = layer;
        self.last_relative_to_layer.take()
    }
    pub(in crate::window_manager) fn commit_relative_layer(&mut self, layer: i32, relative: Arc<SurfaceControl>)
        -> Option<Arc<SurfaceControl>> {
        self.last_layer = layer;
        self.last_relative_to_layer.replace(relative)
    }
    pub(in crate::window_manager) fn last_layer_for_relative(&self) -> i32 { self.last_layer }
    pub(in crate::window_manager) fn last_relative_layer_for_relative(&self) -> Option<Arc<SurfaceControl>> {
        self.last_relative_to_layer.clone()
    }
    pub(in crate::window_manager) fn set_needs_z_boost(&mut self, boost: bool) { self.needs_z_boost = boost; }
    pub(in crate::window_manager) fn set_app_animation_bounds_layer(&mut self, needed: bool) {
        self.needs_animation_bounds_layer = needed;
    }
    pub(in crate::window_manager) fn launch_task_behind_for_app_animation(&self) -> bool { self.launch_task_behind }
    pub(in crate::window_manager) fn animation_source_at(&self, index: usize) -> Option<Arc<dyn DisplayAreaObject>> {
        self.surface_animation_sources.get(index).cloned()
    }
    pub(in crate::window_manager) fn animation_for_finished_log(&self) -> Option<Arc<dyn SurfaceAnimationAdapter>> {
        self.animator.animation.clone()
    }
    pub(in crate::window_manager) fn app_animation_transit(&self) -> (i32, i32) {
        (self.transit, self.transit_flags)
    }
    pub(in crate::window_manager) fn clear_animation_sources(&mut self) -> Vec<Arc<dyn DisplayAreaObject>> {
        std::mem::take(&mut self.surface_animation_sources)
    }
    pub(in crate::window_manager) fn reset_app_transition(&mut self) {
        self.transit = -1; // TRANSIT_OLD_UNSET
        self.transit_flags = 0;
    }
    pub(in crate::window_manager) fn surface_position_state(&self) -> ((i32, i32), i32, bool) {
        (self.last_surface_position, self.last_delta_rotation,
            self.animator.leash.is_some() || self.freezer.leash.is_some())
    }
    pub(in crate::window_manager) fn commit_surface_position(&mut self, x: i32, y: i32) {
        self.last_surface_position = (x, y);
    }
    pub(in crate::window_manager) fn commit_delta_rotation(&mut self, rotation: i32) { self.last_delta_rotation = rotation; }
    pub(in crate::window_manager) fn reset_removed_surface_position(&mut self) {
        self.last_surface_position = (0, 0);
        self.last_delta_rotation = 0;
    }
    pub(in crate::window_manager) fn take_overlay(&mut self) -> Option<Arc<dyn ContainerOverlay>> { self.overlay.take() }
    pub(in crate::window_manager) fn configuration_overlay(&self) -> Option<Arc<dyn ContainerOverlay>> {
        self.overlay.clone()
    }
    pub(in crate::window_manager) fn animation_cancel_values(&self) -> AnimationCancelValues {
        AnimationCancelValues {
            leash: self.animator.leash.clone(), animation: self.animator.animation.clone(),
            animation_type: self.animator.animation_type,
            finished: self.animator.surface_finished_callback.clone(),
            cancelled: self.animator.cancelled_callback.clone(), snapshot: self.animator.snapshot.clone(),
        }
    }
    pub(in crate::window_manager) fn current_animation_leash(&self) -> Option<Arc<SurfaceControl>> { self.animation_leash.clone() }
    pub(in crate::window_manager) fn set_current_animation_leash(&mut self, leash: Arc<SurfaceControl>) {
        self.animation_leash = Some(leash);
    }
    pub(in crate::window_manager) fn begin_animation(&mut self, kind: i32, animation: Arc<dyn SurfaceAnimationAdapter>,
        finished: Option<Arc<dyn AnimationFinishedCallback>>,
        cancelled: Option<Arc<dyn AnimationCancelledCallback>>)
        -> (Option<Arc<dyn SurfaceAnimationAdapter>>, Option<Arc<dyn AnimationFinishedCallback>>,
            Option<Arc<dyn AnimationCancelledCallback>>) {
        let retired_animation = self.animator.animation.replace(animation);
        self.animator.animation_type = kind;
        let retired_finished = std::mem::replace(&mut self.animator.surface_finished_callback, finished);
        let retired_cancelled = std::mem::replace(&mut self.animator.cancelled_callback, cancelled);
        (retired_animation, retired_finished, retired_cancelled)
    }
    pub(in crate::window_manager) fn add_app_animation_sources(&mut self, sources: &[Arc<dyn DisplayAreaObject>]) {
        for source in sources {
            if !self.surface_animation_sources.iter().any(|present| same_container(present, source)) {
                let hash = Arc::as_ptr(source).cast::<()>() as usize as i32;
                let index = self.surface_animation_sources.partition_point(|present|
                    Arc::as_ptr(present).cast::<()>() as usize as i32 <= hash);
                self.surface_animation_sources.insert(index, source.clone());
            }
        }
    }
    pub(in crate::window_manager) fn set_app_animation_transit(&mut self, transit: i32, flags: i32, boost: bool) {
        self.transit = transit; self.transit_flags = flags; self.needs_z_boost = boost;
    }
    pub(in crate::window_manager) fn set_animator_leash(&mut self, leash: Arc<SurfaceControl>) {
        self.animator.leash = Some(leash);
    }
    pub(in crate::window_manager) fn invalidate_animation_layer(&mut self) { self.last_layer = -1; }
    pub(in crate::window_manager) fn take_current_animation_leash(&mut self) -> Option<Arc<SurfaceControl>> {
        self.animation_leash.take()
    }
    pub(in crate::window_manager) fn reset_animation_fields(&mut self)
        -> (Option<Arc<dyn SurfaceAnimationAdapter>>, Option<Arc<dyn AnimationFinishedCallback>>,
            Option<Arc<Mutex<AnimationSnapshot>>>) {
        let animation = self.animator.animation.take();
        let finished = self.animator.surface_finished_callback.take();
        self.animator.animation_type = 0;
        let snapshot = self.animator.snapshot.take();
        (animation, finished, snapshot)
    }
    pub(in crate::window_manager) fn take_animation_leash(&mut self) -> Option<Arc<SurfaceControl>> { self.animator.leash.take() }
    pub(in crate::window_manager) fn set_animation_finished(&mut self, finished: bool) { self.animator.animation_finished = finished; }
    pub(in crate::window_manager) fn animation_start_delayed(&self) -> bool { self.animator.animation_start_delayed }
    pub(in crate::window_manager) fn set_animation_start_delayed(&mut self, delayed: bool) { self.animator.animation_start_delayed = delayed; }
    pub(in crate::window_manager) fn freezer_snapshot(&self) -> Option<Arc<Mutex<AnimationSnapshot>>> { self.freezer.snapshot.clone() }
    pub(in crate::window_manager) fn take_freezer_snapshot(&mut self) -> Option<Arc<Mutex<AnimationSnapshot>>> { self.freezer.snapshot.take() }
    pub(in crate::window_manager) fn take_freezer_leash(&mut self) -> Option<Arc<SurfaceControl>> { self.freezer.leash.take() }
    pub(in crate::window_manager) fn freezer_bounds(&self) -> Rect { self.freezer.freeze_bounds }
    pub(in crate::window_manager) fn freezer_container(&self) -> Option<Arc<dyn WindowContainerIdentity>> {
        self.freezer.container.upgrade()
    }
    pub(in crate::window_manager) fn last_magnification_spec(&self) -> Option<Arc<MagnificationSpec>> {
        self.last_magnification_spec.clone()
    }
    pub(in crate::window_manager) fn magnification_state(&self) -> ((i32, i32), Option<Arc<MagnificationSpec>>) {
        (self.last_surface_position, self.last_magnification_spec())
    }
    pub(in crate::window_manager) fn replace_magnification_spec(&mut self, specification: Option<Arc<MagnificationSpec>>)
        -> Option<Arc<MagnificationSpec>> {
        std::mem::replace(&mut self.last_magnification_spec, specification)
    }
    pub(in crate::window_manager) fn is_surface_animating(&self, types: i32) -> bool {
        self.animator.animation.is_some() && self.animator.animation_type & types > 0
    }
    /// Original superclass prepareSurfaces commits the current leash fact before
    /// traversing children. Callers retire this field borrow before child callbacks.
    pub(in crate::window_manager) fn prepare_surface_children(&mut self) -> Vec<Arc<dyn DisplayAreaObject>> {
        self.commit_prepare_surfaces();
        self.children.clone()
    }
    pub(in crate::window_manager) fn commit_prepare_surfaces(&mut self) {
        self.committed_reparent_to_animation_leash = self.animator.leash.is_some();
    }

    pub(in crate::window_manager) fn pending_transaction_reference(&self) -> ContainerTransactionReference {
        if let Some(display) = &self.display_content {
            // DisplayContent.getDisplayContent()==this must keep its own pending
            // transaction. Both weak references name the original allocation.
            if display.as_ptr().cast::<()>() != self.animator.container.as_ptr().cast::<()>() {
                return ContainerTransactionReference::Display(display.clone());
            }
        }
        ContainerTransactionReference::Local(Arc::clone(&self.pending_transaction))
    }
    pub(in crate::window_manager) fn sync_transaction_reference(&self) -> ContainerTransactionReference {
        if self.sync_transaction_commit_callback_depth > 0 || self.sync_state != 0 {
            return ContainerTransactionReference::Local(Arc::clone(&self.sync_transaction));
        }
        self.pending_transaction_reference()
    }
    pub(in crate::window_manager) fn sync_state(&self) -> i32 { self.sync_state }
    pub(in crate::window_manager) fn own_sync_group(&self)
        -> Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>> {
        self.sync_group.as_ref().and_then(Weak::upgrade)
    }
    pub(in crate::window_manager) fn replace_sync_group(&mut self,
        group: Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>) {
        self.sync_group = Some(Arc::downgrade(&group));
    }
    pub(in crate::window_manager) fn prepare_sync_ready(&mut self) { self.sync_state = 2; }
    pub(in crate::window_manager) fn wait_for_sync_drawing(&mut self) { self.sync_state = 1; }
    pub(in crate::window_manager) fn sync_method_override(&self) -> i32 { self.sync_method_override }
    pub(in crate::window_manager) fn restart_sync_on_reparent(&mut self) {
        self.sync_state = 0;
        self.sync_method_override = -1;
        // Original onSyncReparent keeps the direct group while resetting only draw state.
    }
    pub(in crate::window_manager) fn finish_sync_fields(&mut self) {
        self.sync_state = 0;
        self.sync_method_override = -1;
        self.sync_group = None;
    }
    pub(in crate::window_manager) fn add_sync_commit_depth(&mut self) {
        self.sync_transaction_commit_callback_depth =
            self.sync_transaction_commit_callback_depth.wrapping_add(1);
    }
    pub(in crate::window_manager) fn retire_sync_commit_depth(&mut self) -> bool {
        self.sync_transaction_commit_callback_depth =
            self.sync_transaction_commit_callback_depth.wrapping_sub(1);
        self.sync_transaction_commit_callback_depth <= 0 && self.sync_state == 0
    }
    pub(in crate::window_manager) fn on_sync_finished_drawing(&mut self) -> bool {
        if self.sync_state == 0 { return false; }
        self.sync_state = 2; // WindowContainer.SYNC_STATE_READY.
        self.sync_method_override = -1; // BLASTSyncEngine.METHOD_UNDEFINED.
        true
    }
    pub(in crate::window_manager) fn transition_controller(&self) -> Arc<ActivityTaskTransitionController> {
        Arc::clone(&self.transition_controller)
    }

    pub(in crate::window_manager) fn local_is_focusable(&self) -> bool { self.is_focusable }

    pub(in crate::window_manager) fn set_focusable(&mut self, focusable: bool) -> bool {
        if self.is_focusable == focusable { return false; }
        self.is_focusable = focusable;
        true
    }

    pub(in crate::window_manager) fn visible_requested(&self) -> bool { self.visible_requested }

    pub(in crate::window_manager) fn set_visible_requested(&mut self, visible: bool) -> bool {
        let changed = self.visible_requested != visible;
        self.visible_requested = visible;
        changed
    }

    pub(in crate::window_manager) fn animation_service(&self) -> Result<Arc<WindowManagerService>, String> {
        self.animator.service.upgrade().ok_or("WindowContainer WMS released".into())
    }

    /// WindowContainer.computeScreenLayout keeps the WMS width/height projection here and
    /// delegates only Configuration.reduceScreenLayout to its Framework value owner.
    pub(in crate::window_manager) fn compute_screen_layout(source: i32, width_dp: i32, height_dp: i32) -> i32 {
        const LONG_MASK: i32 = 0x30;
        const SIZE_MASK: i32 = 0x0f;
        let source = source & (LONG_MASK | SIZE_MASK);
        Configuration::reduce_screen_layout(source, width_dp.max(height_dp),
            width_dp.min(height_dp))
    }

    /// Common WindowContainer superclass shared by DisplayArea and TaskFragment.
    /// Each concrete Arc receives its own transactions and animator/freezer identities.
    pub(in crate::window_manager) fn new<T: WindowContainerIdentity>(
        container: &Arc<T>, service: &Arc<WindowManagerService>,
        atm: &ActivityTaskManagerAuthority,
    ) -> Self {
        let identity: Arc<dyn WindowContainerIdentity> = container.clone();
        let weak = Arc::downgrade(&identity);
        Self {
            service: Arc::downgrade(service),
            waiting_for_drawn: crate::window_manager::root_window_container::DrawnWindowWaitState::new(),
            tree_weight: 1,
            configuration: ConfigurationContainerState::default(),
            is_focusable: true,
            visible_requested: false,
            reparenting: false,
            children: Vec::new(),
            local_insets_sources: None,
            insets_source_providers: None,
            display_content: None,
            override_orientation: SCREEN_ORIENTATION_UNSPECIFIED,
            last_orientation_source: None,
            transition_controller: atm.get_transition_controller(),
            pending_transaction: Arc::new(Mutex::new(Some(Transaction::new()))),
            sync_transaction: Arc::new(Mutex::new(Some(Transaction::new()))),
            animator: SurfaceAnimatorState {
                container: weak.clone(), service: Arc::downgrade(service), leash: None,
                animation: None, animation_type: 0,
                surface_finished_callback: None, cancelled_callback: None,
                snapshot: None, animation_start_delayed: false, animation_finished: false,
            },
            freezer: SurfaceFreezerState {
                container: weak, service: Arc::downgrade(service), leash: None, snapshot: None,
                freeze_bounds: Rect::default(),
            },
            committed_reparent_to_animation_leash: false,
            animation_leash: None,
            sync_state: 0,
            sync_group: None,
            sync_method_override: -1,
            sync_transaction_commit_callback_depth: 0,
            needs_z_boost: false, needs_animation_bounds_layer: false, launch_task_behind: false,
            last_layer: 0, last_relative_to_layer: None,
            surface_animation_sources: Vec::new(), transit: 0, transit_flags: 0,
            last_surface_position: (0, 0), last_delta_rotation: 0, overlay: None,
            last_magnification_spec: None,
        }
    }

    pub(in crate::window_manager) fn pending_transaction(&self) -> Arc<Mutex<Option<Transaction>>> {
        // Original mPendingTransaction field, NOT getPendingTransaction. Used
        // for onDisplayChanged's local→display merge and by DisplayContent itself.
        // Surface consumers select pending_transaction_reference outside their
        // concrete field borrow instead.
        Arc::clone(&self.pending_transaction)
    }

    /// The original final mSyncTransaction field, not the getSyncTransaction selector.
    pub(in crate::window_manager) fn local_sync_transaction(&self) -> Arc<Mutex<Option<Transaction>>> {
        Arc::clone(&self.sync_transaction)
    }

    /// TaskFragment.getOrientation's initial empty-child check uses this same superclass list.
    pub(in crate::window_manager) fn has_orientation_child_or_override(&self) -> bool {
        !self.children.is_empty() || self.override_orientation != SCREEN_ORIENTATION_UNSPECIFIED
    }

    /// ActivityRecord's constructor calls setOrientation before it has a Task parent. In that
    /// branch WindowContainer only changes the override; no parent configuration or descendant
    /// callback runs until Task.addChild later attaches the record.
    pub(in crate::window_manager) fn set_unparented_orientation(&mut self, orientation: i32)
        -> Result<(), &'static str> {
        if self.display_content.is_some() {
            return Err("set_unparented_orientation reached an attached WindowContainer");
        }
        self.override_orientation = orientation;
        Ok(())
    }

    pub(in crate::window_manager) fn children(&self) -> &[Arc<dyn DisplayAreaObject>] {
        &self.children
    }

    pub(in crate::window_manager) fn add_child(&mut self, child: Arc<dyn DisplayAreaObject>) {
        self.children.push(child);
    }

    pub(in crate::window_manager) fn insert_child(&mut self, child: Arc<dyn DisplayAreaObject>, position: i32) {
        let index = if position >= self.children.len() as i32 { self.children.len() }
            else { position.max(0) as usize };
        self.children.insert(index, child);
    }

    pub(in crate::window_manager) fn remove_child(&mut self, child: &dyn DisplayAreaObject)
        -> Option<Arc<dyn DisplayAreaObject>> {
        self.children.iter().position(|entry| std::ptr::eq(Arc::as_ptr(entry).cast::<()>(), (child as *const dyn DisplayAreaObject).cast::<()>()))
            .map(|index| self.children.remove(index))
    }

    /// WindowContainer.positionChildAt's mutation only. Parent walking and ordered
    /// callbacks occur after this extra Rust field mutex has been released.
    pub(in crate::window_manager) fn position_child(&mut self, child: &Arc<dyn DisplayAreaObject>, position: i32)
        -> Result<(bool, Option<i32>), CallbackFailure> {
        let index = self.children.iter().position(|value| same_container(value, child))
            .ok_or_else(|| ordering_failure("positionChildAt child has a different parent"))?;
        let (destination, parent_position) = if position >= self.children.len() as i32 - 1 {
            (self.children.len() - 1, Some(i32::MAX))
        } else if position <= 0 { (0, Some(i32::MIN)) }
        else { (position as usize, None) };
        if destination == index { return Ok((false, parent_position)); }
        let same_child = self.children.remove(index);
        self.children.insert(destination, same_child);
        Ok((true, parent_position))
    }

    /// Original WindowContainer.mWaitingForDrawn on this superclass allocation.
    pub(in crate::window_manager) fn waiting_for_drawn(&mut self) -> &mut crate::window_manager::root_window_container::DrawnWindowWaitState {
        &mut self.waiting_for_drawn
    }






    pub(in crate::window_manager) fn resolved_override_configuration_mut(&mut self) -> &mut Configuration {
        self.configuration.resolved_override_mut()
    }



    pub(in crate::window_manager) fn change_listener_count(&self) -> usize {
        self.configuration.change_listener_count()
    }
    pub(in crate::window_manager) fn add_configuration_listener(&mut self,
        listener: Arc<dyn crate::window_manager::root_window_container::ConfigurationContainerListener>) {
        self.configuration.add_change_listener(listener);
    }
    pub(in crate::window_manager) fn remove_configuration_listener(&mut self, identity: *const ())
        -> Option<Arc<dyn crate::window_manager::root_window_container::ConfigurationContainerListener>> {
        self.configuration.remove_change_listener(identity)
    }
    pub(in crate::window_manager) fn change_listener_at(&self, index: usize)
        -> Option<Arc<dyn crate::window_manager::root_window_container::ConfigurationContainerListener>> {
        self.configuration.change_listener_at(index)
    }

    pub(in crate::window_manager) fn request_windowing_mode(&mut self, mode: i32) {
        self.configuration.request_windowing_mode(mode);
    }

    pub(in crate::window_manager) fn set_display_content(&mut self, display: &Arc<DisplayContent>) {
        self.display_content = Some(Arc::downgrade(display));
    }

    /// Borrows this same WindowContainer's original nullable display relationship.
    pub(in crate::window_manager) fn display_content(&self) -> Result<Option<Arc<DisplayContent>>, String> {
        self.display_content.as_ref().map(|display| display.upgrade()
            .ok_or_else(|| "WindowContainer DisplayContent released".to_owned())).transpose()
    }

    pub(in crate::window_manager) fn full_configuration(&self) -> Configuration {
        self.configuration.full()
    }

    pub(in crate::window_manager) fn committed_reparent_to_animation_leash(&self) -> bool {
        self.committed_reparent_to_animation_leash
    }

    pub(in crate::window_manager) fn full_configuration_reference(&self)
        -> native_framework::native_configuration::ConfigurationReference {
        self.configuration.full_reference()
    }

    /// Task.resolveLeafTaskOnlyOverrideConfigs publishes mode before minimum-bounds queries.
    pub(in crate::window_manager) fn set_leaf_resolution_windowing_mode(&mut self, mode: i32) {
        self.configuration.full_reference().with_fields_mut(|full| full.window.windowing_mode = mode);
    }

    pub(in crate::window_manager) fn resolved_override_configuration(&self) -> &Configuration {
        self.configuration.resolved_override()
    }

    pub(in crate::window_manager) fn override_orientation(&self) -> i32 { self.override_orientation }

    pub(in crate::window_manager) fn orientation_source(&self) -> Option<ContainerOrientationSource> {
        self.last_orientation_source.clone()
    }

    pub(in crate::window_manager) fn replace_orientation_source(&mut self, source: Option<ContainerOrientationSource>)
        -> Option<ContainerOrientationSource> {
        std::mem::replace(&mut self.last_orientation_source, source)
    }

    pub(in crate::window_manager) fn merged_override_configuration(&self) -> &Configuration {
        self.configuration.merged_override()
    }
    pub(in crate::window_manager) fn merged_override_configuration_mut(&mut self)->&mut Configuration{
        self.configuration.merged_override_mut()
    }


}

struct SurfaceAnimatorState {
    container: Weak<dyn WindowContainerIdentity>,
    service: Weak<WindowManagerService>,
    leash: Option<Arc<SurfaceControl>>,
    // Original mAnimation nullable object, separate from its leash and type.
    animation: Option<Arc<dyn SurfaceAnimationAdapter>>,
    animation_type: i32,
    surface_finished_callback: Option<Arc<dyn AnimationFinishedCallback>>,
    cancelled_callback: Option<Arc<dyn AnimationCancelledCallback>>,
    snapshot: Option<Arc<Mutex<AnimationSnapshot>>>,
    animation_start_delayed: bool,
    animation_finished: bool,
}

pub(in crate::window_manager) trait AnimationFinishedCallback: Send + Sync {
    fn on_animation_finished(&self, animation_type: i32, animation: &dyn SurfaceAnimationAdapter)
        -> Result<(), CallbackFailure>;
}
pub(in crate::window_manager) trait AnimationCancelledCallback: Send + Sync {
    fn run(&self) -> Result<(), CallbackFailure>;
}
pub(in crate::window_manager) struct AnimationCancelValues {
    pub(in crate::window_manager) leash: Option<Arc<SurfaceControl>>,
    pub(in crate::window_manager) animation: Option<Arc<dyn SurfaceAnimationAdapter>>,
    pub(in crate::window_manager) animation_type: i32,
    pub(in crate::window_manager) finished: Option<Arc<dyn AnimationFinishedCallback>>,
    pub(in crate::window_manager) cancelled: Option<Arc<dyn AnimationCancelledCallback>>,
    pub(in crate::window_manager) snapshot: Option<Arc<Mutex<AnimationSnapshot>>>,
}

/// SurfaceFreezer.Snapshot's original surface and animation. No snapshot is
/// constructed by the default WindowContainer path.
pub(in crate::window_manager) struct AnimationSnapshot {
    surface: Option<Arc<SurfaceControl>>,
    animation: Option<Arc<dyn SurfaceAnimationAdapter>>,
}
impl AnimationSnapshot {
    pub(in crate::window_manager) fn cancel(snapshot: &Arc<Mutex<Self>>, transaction: &mut Transaction, restarting: bool)
        -> Result<(), CallbackFailure> {
        let (animation, surface) = {
            let mut fields = snapshot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.animation.take(), fields.surface.clone())
        };
        if let Some(animation) = animation { animation.on_animation_cancelled(surface.as_deref())?; }
        if !restarting {
            let surface = snapshot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface.clone();
            if let Some(surface) = surface {
                transaction.remove(&surface)?;
                let removed = snapshot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface.take();
                drop(removed);
            }
        }
        Ok(())
    }
}

/// The original AnimationAdapter cancellation callback on its retained object.
/// No adapter is produced by WindowContainer construction; actual non-null
/// animation producers must provide this capability before starting an animation.
pub(in crate::window_manager) trait SurfaceAnimationAdapter: Send + Sync {
    fn duration_hint(&self) -> i64 { 0 }
    fn show_wallpaper(&self) -> bool;
    fn description_for_dump(&self) -> String;
    fn dump(&self, writer: &native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix: &[u16]) -> Result<(), CallbackFailure>;
    fn start_local_animation(self: Arc<Self>, _leash: Arc<SurfaceControl>, _transaction: &mut Transaction,
        _finished: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>)
        -> Result<(), CallbackFailure> {
        Err(ordering_failure("AnimationAdapter is not a LocalAnimationAdapter"))
    }
    fn status_bar_transition_start_time(&self) -> Result<i64, CallbackFailure> {
        Err(ordering_failure("actual app AnimationAdapter status-bar start-time reader is not paired"))
    }
    fn should_defer_animation_finish(&self) -> bool { false }
    fn start_insets_control(&self, _leash: Arc<SurfaceControl>, _transaction: &mut Transaction)
        -> Result<(), CallbackFailure> {
        Err(ordering_failure("AnimationAdapter is not an InsetsSourceProvider ControlAdapter"))
    }
    fn on_animation_cancelled(&self, leash: Option<&SurfaceControl>)
        -> Result<(), CallbackFailure>;
}

/// Original WindowContainer.hasContentToDisplay, with each reverse child fetched
/// from the live list after the previous child's virtual call returns.
pub(in crate::window_manager) fn container_has_content_to_display<T: DisplayAreaObject + ?Sized>(container: &T)
    -> Result<bool, CallbackFailure> {
    let count = container.animation_children()?.len();
    for index in (0..count).rev() {
        let child = container.animation_children()?.get(index).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        if child.has_content_to_display()? { return Ok(true); }
    }
    Ok(false)
}

/// Original WindowContainer.onChildVisibleRequestedChanged. Only local field reads
/// enter the supplied borrow; every child virtual call runs after that borrow ends.
/// The current parent flag is read after the changed child's virtual getter, and
/// reverse traversal fetches each child from the live list at its original index.
pub(in crate::window_manager) fn visibility_after_child_change(child: Option<&dyn DisplayAreaObject>,
    mut read: impl FnMut(&mut dyn FnMut(&WindowContainerState)) -> Result<(), CallbackFailure>)
    -> Result<bool, CallbackFailure> {
    let child_requested = match child {
        Some(child) => child.visible_requested().map_err(ordering_failure)?,
        None => false,
    };
    let mut old = false;
    read(&mut |container| old = container.visible_requested())?;
    if child_requested && !old { return Ok(true); }
    if !child_requested && old {
        let mut count = 0;
        read(&mut |container| count = container.children().len())?;
        for index in (0..count).rev() {
            let mut entry = None;
            read(&mut |container| entry = container.children().get(index).cloned())?;
            let entry = entry.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let is_changed_child = child.map_or(false,|child| std::ptr::eq(
                Arc::as_ptr(&entry).cast::<()>(), (child as *const dyn DisplayAreaObject).cast::<()>()));
            if !is_changed_child && entry.visible_requested().map_err(ordering_failure)? {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    Ok(old)
}

struct SurfaceFreezerState {
    container: Weak<dyn WindowContainerIdentity>,
    service: Weak<WindowManagerService>,
    leash: Option<Arc<SurfaceControl>>,
    snapshot: Option<Arc<Mutex<AnimationSnapshot>>>,
    freeze_bounds: Rect,
}

/// SurfaceFreezer.unfreeze(getSyncTransaction()) on the original superclass.
/// The supplied projection lends fields only; no loan spans cancel, transaction
/// operations, onUnfrozen, or a final Arc release. Positive legacy leash removal
/// remains explicit rather than treating an unpaired animation producer as null.
pub(in crate::window_manager) fn unfreeze_for_child_visibility(
    mut fields: impl FnMut(&mut dyn FnMut(&mut WindowContainerState)) -> Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    let mut reference = None;
    fields(&mut |state| reference = Some(state.sync_transaction_reference()))?;
    let mut transaction = PendingTransactionLease::new(reference
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?.owner()?).map_err(ordering_failure)?;
    let mut snapshot = None;
    fields(&mut |state| snapshot = state.freezer_snapshot())?;
    if let Some(snapshot) = snapshot {
        AnimationSnapshot::cancel(&snapshot, transaction.transaction(), false)?;
        let mut retired = None;
        fields(&mut |state| retired = state.take_freezer_snapshot())?;
        drop(retired);
    }
    let mut leash = None;
    fields(&mut |state| leash = state.take_freezer_leash())?;
    if leash.is_some() {
        return Err(ordering_failure("SurfaceFreezer nonnull legacy removeLeash receiver is not paired"));
    }
    // onUnfrozen executes even with no leash, and reads the current display only now.
    let mut display = None;
    fields(&mut |state| display = state.display_content.clone())?;
    if let Some(display) = display {
        let display = display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut identity = None;
        fields(&mut |state| identity = state.freezer.container.upgrade())?;
        let identity = identity.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        display.container_unfrozen(identity.as_ref())?;
    }
    Ok(())
}

pub(in crate::window_manager) struct DisplayAreaState {
    window_container: WindowContainerState,
    // DisplayArea's mTmpConfiguration field initializer runs before its body.
    tmp_configuration: Configuration,
    area_type: DisplayAreaType,
    name: String,
    feature_id: i32,
    remote_token: RemoteToken,
    organizer_controller: Arc<ActivityTaskDisplayAreaOrganizerController>,
    organizer: Option<native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerReference>,
    // Original mSetIgnoreOrientationRequest; distinct from the global WMS policy.
    set_ignore_orientation_request: bool,
}

/// A field-only borrow of DisplayArea's original orientation policy. All virtual
/// Activity/Task/display reads happen after the caller's storage guard has ended.
pub(in crate::window_manager) struct AreaOrientationPolicy {
    set_ignore: bool,
    service: Weak<WindowManagerService>,
    display: Option<Weak<DisplayContent>>,
}

impl AreaOrientationPolicy {
    pub(in crate::window_manager) fn ignores_requests(&self) -> Result<bool, CallbackFailure> {
        if !self.set_ignore { return Ok(false); }
        let service = self.service.upgrade().ok_or_else(|| ordering_failure("WMS released"))?;
        Ok(!service.is_ignore_orientation_request_disabled()?)
    }
    pub(in crate::window_manager) fn should_ignore(&self, orientation: i32) -> Result<bool, CallbackFailure> {
        if matches!(orientation, 14 | 5) || !self.set_ignore { return Ok(false); }
        let service = self.service.upgrade().ok_or_else(|| ordering_failure("WMS released"))?;
        if service.is_ignore_orientation_request_disabled()? { return Ok(false); }
        let display = self.display.as_ref().map(|display| display.upgrade()
            .ok_or_else(|| ordering_failure("DisplayArea DisplayContent released"))).transpose()?;
        let Some(display) = display else { return Ok(true); };
        let activity = display.top_running_activity_for_orientation(true)?;
        Ok(!activity.map(|activity| activity.respects_orientation_request_for_display_area())
            .transpose()?.unwrap_or(false))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::window_manager) enum DisplayAreaType {
    BelowTasks,
    AboveTasks,
    Any,
}

/// Temporarily borrows the original WindowContainer.mPendingTransaction out of
/// its storage. libgui mutations/apply never run while a Rust state mutex is
/// held; the WMS global lock still serializes the Java-equivalent caller path.
/// WindowContainer.updateSurfaceRotation and its fixed buffer transform hint.
/// Surface geometry goes to the selected sync transaction. The hint belongs
/// to pending because the producer needs it before drawing the next buffer.
pub(in crate::window_manager) struct RelativeSurfaceRotation {
    pub(in crate::window_manager) delta: i32,
    pub(in crate::window_manager) display_rotation: i32,
    pub(in crate::window_manager) parent_bounds: Rect,
}

impl RelativeSurfaceRotation {
    pub(in crate::window_manager) fn apply(&self, transaction: &mut Transaction, surface: &SurfaceControl,
        position: (i32, i32), sync: &Arc<Mutex<Option<Transaction>>>,
        pending: impl FnOnce() -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        use native_framework::{rotate_point, rotate_surface};

        rotate_surface(Some(transaction), Some(surface), self.delta)?;
        if self.delta != 0 {
            let mut point = native_framework::native_graphics_point_client::Point::new(position.0, position.1);
            let (width, height) = if self.delta % 2 != 0 {
                (self.parent_bounds.height(), self.parent_bounds.width())
            } else {
                (self.parent_bounds.width(), self.parent_bounds.height())
            };
            rotate_point(Some(&mut point), self.delta, width, height)?;
            transaction.set_position(surface, point.x as f32, point.y as f32)?;
        }
        let pending = pending()?;
        let mut separate = if Arc::ptr_eq(sync, &pending) { None } else {
            Some(PendingTransactionLease::new(pending).map_err(ordering_failure)?)
        };
        let hint_transaction = separate.as_mut().map_or(transaction, PendingTransactionLease::transaction);
        if self.delta == 0 { hint_transaction.unset_fixed_transform_hint(surface)?; }
        else { hint_transaction.set_fixed_transform_hint(surface, self.display_rotation)?; }
        Ok(())
    }
}

/// The same Transaction object is restored even when construction unwinds.
pub(in crate::window_manager) struct PendingTransactionLease {
    owner: Arc<Mutex<Option<Transaction>>>,
    transaction: Option<Transaction>,
}

impl PendingTransactionLease {
    pub(in crate::window_manager) fn new(owner: Arc<Mutex<Option<Transaction>>>) -> Result<Self, &'static str> {
        let transaction = owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .take().ok_or("WindowContainer pending Transaction already borrowed")?;
        Ok(Self { owner, transaction: Some(transaction) })
    }

    pub(in crate::window_manager) fn transaction(&mut self) -> &mut Transaction {
        self.transaction.as_mut().expect("pending Transaction lease assigned")
    }
}

impl Drop for PendingTransactionLease {
    fn drop(&mut self) {
        let transaction = self.transaction.take();
        let mut slot = self.owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        debug_assert!(slot.is_none());
        *slot = transaction;
    }
}

impl DisplayAreaState {
    pub(in crate::window_manager) fn orientation_policy(&self) -> AreaOrientationPolicy {
        AreaOrientationPolicy {
            set_ignore: self.set_ignore_orientation_request,
            service: self.window_container.animator.service.clone(),
            display: self.window_container.display_content.clone(),
        }
    }
    pub(in crate::window_manager) fn prepare_surface_children(&mut self) -> Vec<Arc<dyn DisplayAreaObject>> {
        self.window_container.prepare_surface_children()
    }
    pub(in crate::window_manager) fn name(&self) -> &str { &self.name }

    pub(in crate::window_manager) fn area_type(&self) -> DisplayAreaType { self.area_type }

    pub(in crate::window_manager) fn add_child(&mut self, child: Arc<dyn DisplayAreaObject>) -> usize {
        self.window_container.children.push(child);
        self.window_container.children.len() - 1
    }

    pub(in crate::window_manager) fn children(&self) -> &[Arc<dyn DisplayAreaObject>] {
        &self.window_container.children
    }

    pub(in crate::window_manager) fn configuration(&self) -> Configuration {
        self.window_container.configuration.full()
    }

    pub(in crate::window_manager) fn merged_override_configuration(&self) -> Configuration {
        self.window_container.configuration.merged_override().clone()
    }

    fn configuration_transition_controller(&self) -> Arc<ActivityTaskTransitionController> {
        Arc::clone(&self.window_container.transition_controller)
    }



    pub(in crate::window_manager) fn set_display_content(&mut self, display: &Arc<DisplayContent>) {
        self.window_container.display_content = Some(Arc::downgrade(display));
    }

    pub(in crate::window_manager) fn pending_transaction(&self) -> Arc<Mutex<Option<Transaction>>> {
        Arc::clone(&self.window_container.pending_transaction)
    }
    pub(in crate::window_manager) fn pending_transaction_reference(&self) -> ContainerTransactionReference {
        self.window_container.pending_transaction_reference()
    }

    pub(in crate::window_manager) fn organizer_candidate(
        &self,
    ) -> Option<(Arc<ActivityTaskDisplayAreaOrganizerController>, i32)> {
        self.organizer.is_none().then(||
            (Arc::clone(&self.organizer_controller), self.feature_id))
    }

    pub(in crate::window_manager) fn query_existing_organizer(
        candidate: Option<(Arc<ActivityTaskDisplayAreaOrganizerController>, i32)>,
    ) -> Result<(), String> {
        let Some((controller, feature_id)) = candidate else { return Ok(()); };
        if controller.organizer_for_feature(feature_id)?.is_some() {
            // setOrganizer must attach the real organizer Binder and dispatch
            // appeared callbacks. No organizer can preexist at current boot;
            // keep the future registered branch explicitly non-publishable.
            return Err("DisplayArea.setOrganizer is unfinished for a registered organizer".into());
        }
        Ok(())
    }

    /// Runs ConfigurationContainer, WindowContainer and DisplayArea construction
    /// on the final concrete container Arc, including its one weak Binder token.
    fn new<T: WindowContainerIdentity>(
        container: &Arc<T>,
        service: &Arc<WindowManagerService>,
        atm: &ActivityTaskManagerAuthority,
        area_type: DisplayAreaType,
        name: &str,
        feature_id: i32,
    ) -> Self {
        // ConfigurationContainer field initializers, then WindowContainer's
        // empty child list and constructor calls in their Java source order.
        let mut window_container = WindowContainerState::new(container, service, atm);

        // DisplayArea field initializer, then constructor body. RemoteToken
        // weakly names the *same* final container allocation, and the
        // organizer is ATMS's already-constructed controller Arc.
        let tmp_configuration = Configuration::default();
        window_container.override_orientation = SCREEN_ORIENTATION_UNSET;
        let remote_token = RemoteToken::new(container);
        let organizer_controller = atm.get_display_area_organizer_controller();
        Self {
            window_container,
            tmp_configuration,
            area_type,
            name: name.to_owned(),
            feature_id,
            remote_token,
            organizer_controller,
            organizer: None,
            set_ignore_orientation_request: false,
        }
    }
}

// WindowContainer's inherited migration/position body; TaskDisplayArea only
// overrides the initial layer kind and its original tail after this base body.
fn set_display_area_organizer<T>(
    area: &T, slot: &Mutex<Option<DisplayAreaState>>,
    next: Option<native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerReference>,
    skip: bool, migrate: impl FnOnce() -> Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure>
where T: crate::native_activity_task_manager::OrganizedDisplayArea {

        let old = area.organizer();
        let equal = match (&old,&next) { (None,None) => true, (Some(a),Some(b)) => a.binder() == b.binder(), _ => false };
        if equal { return Ok(()); }
        if !area.trusted()? { return Err(native_throwable_sdk::illegal_state_message(Some(
            &"Don't organize or trigger events for unavailable or untrusted display.".to_utf16_vec()))); }
        let (controller, retired) = { let mut g = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let s = g.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let retired = std::mem::replace(&mut s.organizer,next); (s.organizer_controller.clone(), retired) };
        drop(retired);
        if let Some(old) = old { migrate()?; controller.vanished(&old,area)?; }
        if !skip { if let Some(current) = area.organizer() { controller.appeared(&current,area)?; } }
        Ok(())
    }

struct MigratedDisplayAreaSurface {
    surface: Arc<SurfaceControl>,
    sync: Arc<Mutex<Option<Transaction>>>,
    pending: Arc<Mutex<Option<Transaction>>>,
    service: Arc<WindowManagerService>,
}
fn migrate_organized_display_area_surface<T>(area: &T,
    slot: &Mutex<Option<DisplayAreaState>>, effect_layer: bool)
    -> Result<MigratedDisplayAreaSurface, CallbackFailure>
where T: DisplayAreaObject + MagnificationContainer +
    crate::native_activity_task_manager::OrganizedDisplayArea + WindowContainerIdentity {

        let old = area.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (sync,pending,service) = { let g = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let s = g.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (s.window_container.sync_transaction_reference(),s.pending_transaction(),s.window_container.animation_service().map_err(ordering_failure)?) };
        let sync = sync.owner()?;
        { let mut t = PendingTransactionLease::new(sync.clone()).map_err(ordering_failure)?; t.transaction().remove(&old)?; }
        slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.window_container.reset_removed_surface_position();
        let mut builder = service.make_surface_builder(None).map_err(|e| e.into_callback_failure())?;
        builder.set_container_layer().set_name_utf16(&area.area_name());
        if effect_layer { builder.set_effect_layer(); }
        let surface = builder.set_callsite("WindowContainer.setInitialSurfaceControlProperties")
            .build().map_err(|error| error.into_callback_failure())?;
        area.set_surface_control(surface.clone());
        { let mut t = PendingTransactionLease::new(sync.clone()).map_err(ordering_failure)?; t.transaction().show(&surface)?; }
        update_organized_display_area_surface_position(area, slot)?;
        let (spec,relative,layer,overlay) = { let g = slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let c = &g.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.window_container;
            (c.last_magnification_spec(),c.last_relative_layer_for_relative(),c.last_layer_for_relative(),c.configuration_overlay()) };
        if let Some(spec) = spec { let mut t = PendingTransactionLease::new(sync.clone()).map_err(ordering_failure)?;
            MagnificationContainer::apply_magnification_spec(area,t.transaction(),&spec)?; }
        let parent = area.parent_for_ordering();
        let parent_surface = parent.as_ref().map(AreaParent::surface_for_child).transpose()?.flatten();
        { let mut t = PendingTransactionLease::new(sync.clone()).map_err(ordering_failure)?;
            t.transaction().reparent_nullable(&surface,parent_surface.as_deref())?;
            if let Some(relative) = relative { t.transaction().set_relative_layer(&surface,&relative,layer)?; }
            else { t.transaction().set_layer(&surface,layer)?; } }
        let mut index = 0;
        loop { let children = area.animation_children()?;
            let Some(child) = children.get(index).cloned() else { break; }; index += 1; drop(children);
            if let Some(sc) = child.surface_control() { let mut t = PendingTransactionLease::new(sync.clone()).map_err(ordering_failure)?;
                t.transaction().reparent(&sc,&surface)?; } }
        if let Some(overlay) = overlay { let mut t = PendingTransactionLease::new(sync.clone()).map_err(ordering_failure)?;
            overlay.set_parent(t.transaction(),&surface)?; }
        service.schedule_animation_locked()?;
        Ok(MigratedDisplayAreaSurface { surface, sync, pending, service })
}
fn update_organized_display_area_surface_position<T>(area:&T,slot:&Mutex<Option<DisplayAreaState>>)->Result<(),CallbackFailure>
where T:DisplayAreaObject+crate::native_activity_task_manager::OrganizedDisplayArea+WindowContainerIdentity{
    update_area_surface_position(area,&DisplayAreaConfigurationFields::Area(slot),
        &mut||area.surface_control(),&mut||area.parent_for_ordering()
            .map(|parent|parent.configuration_source_for_tree(ConfigurationContainerMember::Full)).transpose())
}
/// The same WindowContainer.updateSurfacePositionNonOrganized body over actual
/// DisplayArea, RootDisplayArea and ImeContainer storage. No field loan spans a
/// Surface/transaction operation, parent getter, Throwable or final retirement.
pub(in crate::window_manager) fn update_area_surface_position(owner:&dyn WindowContainerIdentity,area:&DisplayAreaConfigurationFields<'_>,
    surface:&mut dyn FnMut()->Option<Arc<SurfaceControl>>,
    parent:&mut dyn FnMut()->Result<Option<ConfigurationTreeSource>,CallbackFailure>)->Result<(),CallbackFailure>{
    if area.read(|area|area.organizer.is_some())?{return Ok(());}
    // Java evaluates getSyncTransaction before updateSurfacePosition's null gate.
    let reference=area.read(|area|area.window_container.sync_transaction_reference())?;
    let sync=reference.owner()?;
    let Some(surface)=surface()else{return Ok(());};
    if area.read(|area|area.window_container.surface_position_state().2)?{return Ok(());}
    let config=ConfigurationContainerMemberFields::new(area,ConfigurationContainerMember::Full);
    let display=area.read(|area|area.window_container.display_content())?.map_err(ordering_failure)?;
    let bounds=match display{
        Some(display)=>match display.closing_changing_bounds_for_container(owner)?{
            Some(bounds)=>bounds,None=>read_configuration(&config,|fields|fields.window.bounds)?,
        },None=>read_configuration(&config,|fields|fields.window.bounds)?,
    };
    let position_parent=parent()?;
    let (x,y)=match position_parent.as_ref(){
        Some(parent)=>{let bounds_parent=read_configuration(parent,|fields|fields.window.bounds)?;
            (bounds.left.wrapping_sub(bounds_parent.left),bounds.top.wrapping_sub(bounds_parent.top))},
        None=>(bounds.left,bounds.top),
    };
    let rotation_parent=parent()?;
    let rotation=match rotation_parent.as_ref(){
        Some(parent)=>{let own=read_configuration(&config,|fields|fields.window.display_rotation)?;
            let parent=read_configuration(parent,|fields|fields.window.display_rotation)?;
            native_framework::delta_rotation(own,parent)},
        None=>0,
    };
    let (last,previous_rotation,_)=area.read(|area|area.window_container.surface_position_state())?;
    if last==(x,y)&&previous_rotation==rotation{return Ok(());}
    {let mut transaction=PendingTransactionLease::new(sync.clone()).map_err(ordering_failure)?;
        transaction.transaction().set_position(&surface,x as f32,y as f32)?;}
    area.read(|area|area.window_container.commit_surface_position(x,y))?;
    let controller=area.read(|area|area.window_container.transition_controller())?;
    if controller.is_shell_transitions_enabled()&&!controller.use_shell_transitions_rotation(){
        if rotation!=0{
            if matches!(rotation,1..=3){let mut transaction=PendingTransactionLease::new(sync.clone()).map_err(ordering_failure)?;
                native_framework::rotate_surface(
                    Some(transaction.transaction()),Some(&surface),rotation)?;}
            let (last,_,_)=area.read(|area|area.window_container.surface_position_state())?;
            let rotation_parent=parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let bounds=read_configuration(&rotation_parent,|fields|fields.window.bounds)?;
            let (width,height)=if rotation%2!=0{(bounds.height(),bounds.width())}else{(bounds.width(),bounds.height())};
            let mut point=native_framework::native_graphics_point_client::Point::new(last.0,last.1);
            native_framework::rotate_point(
                Some(&mut point),rotation,width,height)?;
            {let mut transaction=PendingTransactionLease::new(sync).map_err(ordering_failure)?;
                transaction.transaction().set_position(&surface,point.x as f32,point.y as f32)?;}
            let pending=area.read(|area|area.window_container.pending_transaction_reference())?.owner()?;
            let mut transaction=PendingTransactionLease::new(pending).map_err(ordering_failure)?;
            transaction.transaction().set_fixed_transform_hint(&surface,read_configuration(&config,|fields|fields.window.display_rotation)?)?;
        }else if rotation!=previous_rotation{
            {let mut transaction=PendingTransactionLease::new(sync).map_err(ordering_failure)?;
                transaction.transaction().set_matrix(&surface,1.0,0.0,0.0,1.0)?;}
            let pending=area.read(|area|area.window_container.pending_transaction_reference())?.owner()?;
            let mut transaction=PendingTransactionLease::new(pending).map_err(ordering_failure)?;
            transaction.transaction().unset_fixed_transform_hint(&surface)?;
        }
    }
    area.read(|area|area.window_container.commit_delta_rotation(rotation))?;Ok(())
}
pub(in crate::window_manager) fn dispatch_area_configuration_overlay(area:&DisplayAreaConfigurationFields<'_>)->Result<(),CallbackFailure>{
    let overlay=area.read(|area|area.window_container.configuration_overlay())?;
    if let Some(overlay)=overlay{
        overlay.dispatch_configuration_changed(&ConfigurationContainerMemberFields::new(area,ConfigurationContainerMember::Full))?;
    }Ok(())
}

/// Finite short field loans for the actual DisplayArea superclass variants.
/// A visit never escapes a borrow or performs Configuration/foreign operations.
pub(in crate::window_manager) enum DisplayAreaConfigurationFields<'a>{
    Root(&'a Mutex<Option<RootDisplayAreaState>>),
    Area(&'a Mutex<Option<DisplayAreaState>>),
    Ime(&'a Mutex<Option<ImeContainerState>>),
}
impl DisplayAreaConfigurationFields<'_>{
    pub(in crate::window_manager) fn read<T>(&self,mut read:impl FnMut(&mut DisplayAreaState)->T)->Result<T,CallbackFailure>{
        let value=match self{
            Self::Root(slot)=>{let mut fields=slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);fields.as_mut().map(|fields|read(&mut fields.display_area))},
            Self::Area(slot)=>{let mut fields=slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);fields.as_mut().map(&mut read)},
            Self::Ime(slot)=>{let mut fields=slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);fields.as_mut().map(|fields|read(&mut fields.display_area))},
        };value.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
impl ConfigurationContainerFieldAccess for DisplayAreaConfigurationFields<'_>{
    fn with_configuration_container_fields(&self,visit:&mut dyn FnMut(&mut ConfigurationContainerState))->Result<(),CallbackFailure>{
        self.read(|area|visit(area.window_container.configuration_container_fields()))
    }
}
struct DisplayAreaPreviousConfigurationFields<'a,'b>(&'a DisplayAreaConfigurationFields<'b>);
impl ConfigurationFieldAccess for DisplayAreaPreviousConfigurationFields<'_,'_>{
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))->Result<(),CallbackFailure>{self.0.read(|area|visit(&mut area.tmp_configuration))}
}
pub(in crate::window_manager) fn merge_area_configuration(area:&DisplayAreaConfigurationFields<'_>,parent:Option<&ConfigurationTreeSource>)->Result<(),CallbackFailure>{
    apply_merged_parent(area,parent.map(|parent|parent as &dyn ConfigurationFieldAccess))?;
    let count=area.read(|area|area.window_container.children.len())?;
    for index in (0..count).rev(){
        let child=area.read(|area|area.window_container.children.get(index).cloned())?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        child.on_merged_configuration_for_parent()?;
    }Ok(())
}
/// DisplayArea's virtual resolveOverrideConfiguration after the shared default.
fn resolve_area_configuration(area:&DisplayAreaConfigurationFields<'_>,parent:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
    resolve_requested_override(area)?;
    let resolved=ConfigurationContainerMemberFields::new(area,ConfigurationContainerMember::Resolved);
    let bounds=read_configuration(&resolved,|fields|fields.window.bounds)?;
    let app_bounds=read_configuration(&resolved,|fields|fields.window.app_bounds)?;
    let parent_app=read_configuration(parent,|fields|fields.window.app_bounds)?;
    if !bounds.is_empty()&&app_bounds.map_or(true,|bounds|bounds.is_empty())&&parent_app.map_or(false,|bounds|!bounds.is_empty()){
        let mut app=bounds;app.intersect(parent_app.expect("parent app bounds checked"));
        read_configuration(&resolved,|fields|fields.window.app_bounds=Some(app))?;
    }Ok(())
}
pub(in crate::window_manager) fn propagate_area_configuration_base(
    area:&DisplayAreaConfigurationFields<'_>,parent_full:&dyn ConfigurationFieldAccess,
    identity: usize,
    mut parent:impl FnMut()->Result<Option<ConfigurationTreeSource>,CallbackFailure>,
)->Result<(),CallbackFailure>{
    let controller = area.read(|area| area.configuration_transition_controller())?;
    controller.collect_for_display_area_change(identity, |transition| {
        let children = area.read(|area| area.window_container.children().to_vec())?;
        let mut tasks = Vec::new();
        collect_leaf_tasks_in_display_areas(children, &mut tasks).map_err(ordering_failure)?;
        for task in tasks {
            if task.is_visible_for_system_bars()? {
                transition.collect_display_area_descendant(task)?;
            }
        }
        if matches!(area, DisplayAreaConfigurationFields::Root(_)) {
            let display = area.read(|area| area.window_container.display_content())?
                .map_err(ordering_failure)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            display.collect_visible_non_app_windows_for_transition(transition)?;
        }
        Ok(())
    })?;
    let full=ConfigurationContainerMemberFields::new(area,ConfigurationContainerMember::Full);
    let previous=DisplayAreaPreviousConfigurationFields(area);
    set_to_fields_original(&previous,&full)?;
    save_previous_resolution(area)?;
    resolve_area_configuration(area,parent_full)?;
    commit_resolved_parent(area,parent_full)?;
    let parent=parent()?;
    merge_area_configuration(area,parent.as_ref())?;
    if resolved_override_changed(area)?{
        let count=area.read(|area|area.window_container.change_listener_count())?;
        for index in (0..count).rev(){
            let listener=area.read(|area|area.window_container.change_listener_at(index))?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            listener.on_requested_override_configuration_changed(&ConfigurationContainerMemberFields::new(area,ConfigurationContainerMember::Resolved))?;
        }
    }
    let count=area.read(|area|area.window_container.change_listener_count())?;
    for index in (0..count).rev(){
        let listener=area.read(|area|area.window_container.change_listener_at(index))?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        listener.on_merged_override_configuration_changed(&ConfigurationContainerMemberFields::new(area,ConfigurationContainerMember::Merged))?;
    }
    let count=area.read(|area|area.window_container.children.len())?;
    for index in (0..count).rev(){
        let child=area.read(|area|area.window_container.children.get(index).cloned())?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        child.on_configuration_changed(&full)?;
    }
    Ok(())
}

pub(in crate::window_manager) fn collect_leaf_tasks_in_display_areas(children: Vec<Arc<dyn DisplayAreaObject>>,
    tasks: &mut Vec<Arc<Task>>) -> Result<(), String> {
    for child in children.into_iter().rev() {
        if let Some(area) = Arc::clone(&child).as_task_display_area() {
            tasks.extend(area.leaf_tasks_top_down()?);
        } else if let Some(task) = Arc::clone(&child).as_task() {
            tasks.extend(task.leaf_task_fragments_top_down()?);
        } else if let Some(area) = child.as_display_area() {
            collect_leaf_tasks_in_display_areas(area.child_snapshot(), tasks)?;
        }
    }
    Ok(())
}

pub(in crate::window_manager) fn propagate_area_configuration(
    area:&DisplayAreaConfigurationFields<'_>,parent_full:&dyn ConfigurationFieldAccess,
    identity: usize,
    parent:impl FnMut()->Result<Option<ConfigurationTreeSource>,CallbackFailure>,
    recipient:Option<&dyn crate::native_activity_task_manager::OrganizedDisplayArea>,
    update_position:impl FnOnce()->Result<(),CallbackFailure>,
)->Result<(),CallbackFailure>{
    propagate_area_configuration_base(area,parent_full,identity,parent)?;
    update_position()?;
    let service=area.read(|area|area.window_container.animation_service())?.map_err(ordering_failure)?;
    service.schedule_animation_locked()?;
    dispatch_area_configuration_overlay(area)?;
    notify_area_configuration_if_changed(area,recipient)
}
pub(in crate::window_manager) fn notify_area_configuration_if_changed(area:&DisplayAreaConfigurationFields<'_>,recipient:Option<&dyn crate::native_activity_task_manager::OrganizedDisplayArea>)->Result<(),CallbackFailure>{
    let full=ConfigurationContainerMemberFields::new(area,ConfigurationContainerMember::Full);
    let previous=DisplayAreaPreviousConfigurationFields(area);
    if area.read(|area|area.organizer.is_some())?&&diff_field_sources_original(&full,&previous,false,false)?!=0{
        let recipient=recipient.ok_or_else(||ordering_failure("Non-TDA DisplayArea organizer configuration consumer is not paired"))?;
        let (controller,organizer)=area.read(|area|(area.organizer_controller.clone(),area.organizer.clone()))?;
        if let Some(organizer)=organizer{controller.changed(&organizer,recipient)?;}
    }Ok(())
}

impl RootDisplayAreaState {
    pub(in crate::window_manager) fn transition_token(&self) -> Arc<native_framework::native_window_container_token_client::WindowContainerToken> {
        self.display_area.remote_token.to_window_container_token()
    }
    pub(in crate::window_manager) fn feature_id(&self) -> i32 { self.display_area.feature_id }
    pub(in crate::window_manager) fn organizer(&self)
        -> Option<native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerReference> {
        self.display_area.organizer.clone()
    }
    pub(in crate::window_manager) fn replace_organizer(&mut self,
        next: Option<native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerReference>)
        -> (Arc<ActivityTaskDisplayAreaOrganizerController>,
            Option<native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerReference>) {
        (self.display_area.organizer_controller.clone(),
            std::mem::replace(&mut self.display_area.organizer, next))
    }
    pub(in crate::window_manager) fn info_for_organizer(&self, display_id: i32)
        -> Arc<native_framework::native_display_area_info::DisplayAreaInfo> {
        let info = native_framework::native_display_area_info::DisplayAreaInfo::new(
            self.display_area.remote_token.to_window_container_token(), display_id, self.feature_id());
        *info.root_display_area_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = self.feature_id();
        info.configuration.set_to(&self.display_area.configuration());
        info
    }
    pub(in crate::window_manager) fn changed_organizer(&self)
        -> Option<(Arc<ActivityTaskDisplayAreaOrganizerController>,
            native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerReference)> {
        if self.display_area.configuration().diff(&self.display_area.tmp_configuration) == 0 { return None; }
        self.display_area.organizer.as_ref().map(|organizer|
            (self.display_area.organizer_controller.clone(), organizer.clone()))
    }
    pub(in crate::window_manager) fn magnification_state(&self) -> ((i32, i32), Option<Arc<MagnificationSpec>>) {
        self.display_area.window_container.magnification_state()
    }
    pub(in crate::window_manager) fn replace_magnification_spec(&mut self, specification: Option<Arc<MagnificationSpec>>)
        -> Option<Arc<MagnificationSpec>> {
        self.display_area.window_container.replace_magnification_spec(specification)
    }
    /// Original RootDisplayArea (not RootDisplayAreaGroup) has this virtual constant.
    pub(in crate::window_manager) fn is_orientation_different_from_display(&self) -> bool { false }
    pub(in crate::window_manager) fn orientation_container(&mut self) -> &mut WindowContainerState {
        &mut self.display_area.window_container
    }
    pub(in crate::window_manager) fn orientation_policy(&self) -> AreaOrientationPolicy {
        self.display_area.orientation_policy()
    }
    pub(in crate::window_manager) fn orientation_source(&self) -> Option<ContainerOrientationSource> {
        self.display_area.window_container.orientation_source()
    }
    pub(in crate::window_manager) fn raw_ignore_orientation_request(&self) -> bool {
        self.display_area.set_ignore_orientation_request
    }
    /// Project the same WMS weak field inherited from this original WindowContainer.
    pub(in crate::window_manager) fn animation_service(&self) -> Result<Arc<WindowManagerService>, String> {
        self.display_area.window_container.animation_service()
    }

    pub(in crate::window_manager) fn tree_weight(&self) -> i32 { self.display_area.window_container.tree_weight() }
    pub(in crate::window_manager) fn adjust_tree_weight(&mut self, delta: i32) {
        self.display_area.window_container.adjust_tree_weight(delta);
    }
    pub(in crate::window_manager) fn is_surface_animating(&self, types: i32) -> bool {
        self.display_area.window_container.is_surface_animating(types)
    }
    pub(in crate::window_manager) fn prepare_surface_children(&mut self) -> Vec<Arc<dyn DisplayAreaObject>> {
        self.dimmer.reset_dim_states();
        self.display_area.prepare_surface_children()
    }
    pub(super) fn dimmer(&mut self) -> &mut DimmerState {
        &mut self.dimmer
    }
    pub(in crate::window_manager) fn position_child_for_launch(&mut self, child: &Arc<dyn DisplayAreaObject>, position: i32)
        -> Result<bool, CallbackFailure> {
        let (changed, _) = self.display_area.window_container.position_child(child, position)?;
        Ok(changed)
    }
    pub(in crate::window_manager) fn local_is_focusable(&self) -> bool {
        self.display_area.window_container.local_is_focusable()
    }

    pub(in crate::window_manager) fn read_visibility_container(&self, read: &mut dyn FnMut(&WindowContainerState)) {
        read(&self.display_area.window_container);
    }
    pub(in crate::window_manager) fn visible_requested(&self) -> bool {
        self.display_area.window_container.visible_requested()
    }

    pub(in crate::window_manager) fn set_visible_requested(&mut self, visible: bool) -> bool {
        self.display_area.window_container.set_visible_requested(visible)
    }

    pub(in crate::window_manager) fn requested_override_configuration(&self) -> Configuration {
        self.display_area.window_container.configuration.requested_override().clone()
    }

    pub(in crate::window_manager) fn configuration(&self) -> Configuration {
        self.display_area.window_container.configuration.full()
    }

    pub(in crate::window_manager) fn configuration_reference(&self)
        -> native_framework::native_configuration::ConfigurationReference {
        self.display_area.window_container.full_configuration_reference()
    }

    pub(in crate::window_manager) fn configuration_pair(&self) -> (Configuration, Configuration) {
        (self.configuration(), self.display_area.window_container
            .configuration.merged_override().clone())
    }

    pub(in crate::window_manager) fn is_organized_for_anr(&self)->bool { self.display_area.organizer.is_some() }


    pub(in crate::window_manager) fn configuration_transition_controller(&self) -> Arc<ActivityTaskTransitionController> {
        self.display_area.configuration_transition_controller()
    }

    /// DisplayContent has no Root parent until Root.setWindowManager adds this child.
    pub(in crate::window_manager) fn on_hierarchy_built(
        &mut self,
        features: Vec<DisplayAreaFeatureDefinition>,
        area_for_layer: Vec<Option<Arc<dyn DisplayAreaObject>>>,
        feature_areas: BTreeMap<i32, Vec<Arc<DisplayAreaNode>>>,
    ) -> Result<(), &'static str> {
        if self.hierarchy_built {
            return Err("Root should only build the hierarchy once");
        }
        self.hierarchy_built = true;
        self.features = features;
        self.area_for_layer = area_for_layer;
        self.feature_areas = feature_areas;
        Ok(())
    }

    /// RootDisplayArea's original layer table; hierarchy leaves are the same
    /// DisplayArea.Tokens allocations registered by HierarchyBuilder.
    pub(in crate::window_manager) fn window_token_area_for_layer(&self, layer: i32)
        -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.area_for_layer.get(layer as usize).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }

    pub(in crate::window_manager) fn display_areas_for_feature(&self, feature_id: i32)
        -> Vec<Arc<DisplayAreaNode>> {
        self.feature_areas.get(&feature_id).cloned().unwrap_or_default()
    }

    pub(in crate::window_manager) fn pending_transaction(&self) -> Arc<Mutex<Option<Transaction>>> {
        self.display_area.pending_transaction()
    }

    pub(in crate::window_manager) fn set_display_content(&mut self, display: &Arc<DisplayContent>) {
        self.display_area.set_display_content(display);
    }

    pub(in crate::window_manager) fn organizer_candidate(&self)
        -> Option<(Arc<ActivityTaskDisplayAreaOrganizerController>, i32)> {
        self.display_area.organizer_candidate()
    }

    pub(in crate::window_manager) fn add_child(&mut self, child: Arc<dyn DisplayAreaObject>) -> usize {
        self.display_area.add_child(child)
    }

    pub(in crate::window_manager) fn children(&self) -> &[Arc<dyn DisplayAreaObject>] {
        self.display_area.children()
    }

    /// The retained DisplayArea superclass name used by DisplayContent.configureSurfaces.
    pub(in crate::window_manager) fn name(&self) -> &str {
        &self.display_area.name
    }

    /// Returns the original WindowContainer superclass's retained transition
    /// controller, rather than querying or constructing another controller.
    pub(in crate::window_manager) fn transition_controller(&self) -> Arc<ActivityTaskTransitionController> {
        Arc::clone(&self.display_area.window_container.transition_controller)
    }

    /// Runs the original superclass/field-initializer order on the final Arc:
    /// ConfigurationContainer, WindowContainer, DisplayArea, Dimmable,
    /// RootDisplayArea. `DisplayContent` must then initialize its own fields.
    pub(in crate::window_manager) fn new_for_display_content<T: WindowContainerIdentity>(
        container: &Arc<T>,
        service: &Arc<WindowManagerService>,
        atm: &ActivityTaskManagerAuthority,
    ) -> Self {
        let display_area = DisplayAreaState::new(
            container,
            service,
            atm,
            DisplayAreaType::Any,
            "DisplayContent",
            FEATURE_ROOT,
        );
        // Dimmable's field initializer follows DisplayArea's constructor.
        let dimmer = DimmerState::default();
        Self {
            display_area,
            dimmer,
            hierarchy_built: false,
            features: Vec::new(),
            area_for_layer: Vec::new(),
            feature_areas: BTreeMap::new(),
        }
    }
}

/// DisplayContent's first active field initializer: the separate ImeContainer
/// subclass of DisplayArea.Tokens. Its WindowContainer and RemoteToken name
/// the ImeContainer, never the enclosing DisplayContent.
pub(in crate::window_manager) struct ImeContainerState {
    display_area: DisplayAreaState,
    last_keyguard_forced_orientation: i32,
    comparator: WindowTokenLayerComparator,
    orienting_predicate: TokensOrientingWindowPredicate,
    needs_layer: bool,
}

struct WindowTokenLayerComparator;
struct TokensOrientingWindowPredicate {
    tokens: Weak<dyn WindowContainerIdentity>,
}

impl ImeContainerState {
    pub(in crate::window_manager) fn children(&self)->&[Arc<dyn DisplayAreaObject>]{self.display_area.children()}
    pub(in crate::window_manager) fn is_organized(&self) -> bool { self.display_area.organizer.is_some() }
    pub(in crate::window_manager) fn needs_layer(&self) -> bool { self.needs_layer }
    pub(in crate::window_manager) fn set_needs_layer(&mut self, value: bool) { self.needs_layer = value; }
    pub(in crate::window_manager) fn orientation_policy(&self) -> AreaOrientationPolicy {
        self.display_area.orientation_policy()
    }
    pub(in crate::window_manager) fn orientation_container(&mut self) -> &mut WindowContainerState {
        &mut self.display_area.window_container
    }
    pub(in crate::window_manager) fn orientation_source(&self) -> Option<ContainerOrientationSource> {
        self.display_area.window_container.orientation_source()
    }
    pub(in crate::window_manager) fn last_keyguard_orientation(&mut self, value: Option<i32>) -> i32 {
        if let Some(value) = value { self.last_keyguard_forced_orientation = value; }
        self.last_keyguard_forced_orientation
    }
    pub(in crate::window_manager) fn magnification_state(&self) -> ((i32, i32), Option<Arc<MagnificationSpec>>) {
        self.display_area.window_container.magnification_state()
    }
    pub(in crate::window_manager) fn replace_magnification_spec(&mut self, specification: Option<Arc<MagnificationSpec>>)
        -> Option<Arc<MagnificationSpec>> {
        self.display_area.window_container.replace_magnification_spec(specification)
    }
    pub(in crate::window_manager) fn tree_weight(&self) -> i32 { self.display_area.window_container.tree_weight() }
    pub(in crate::window_manager) fn adjust_tree_weight(&mut self, delta: i32) {
        self.display_area.window_container.adjust_tree_weight(delta);
    }
    pub(in crate::window_manager) fn layer_state(&self) -> ContainerLayerState { self.display_area.window_container.layer_state() }
    pub(in crate::window_manager) fn commit_layer(&mut self, layer: i32) -> Option<Arc<SurfaceControl>> {
        self.display_area.window_container.commit_layer(layer)
    }
    pub(in crate::window_manager) fn is_surface_animating(&self, types: i32) -> bool {
        self.display_area.window_container.is_surface_animating(types)
    }
    pub(in crate::window_manager) fn prepare_surface_children(&mut self) -> Vec<Arc<dyn DisplayAreaObject>> {
        self.display_area.prepare_surface_children()
    }
    pub(in crate::window_manager) fn child_snapshot(&self) -> Vec<Arc<dyn DisplayAreaObject>> {
        self.display_area.window_container.children().to_vec()
    }
    pub(in crate::window_manager) fn window_configuration_for_ordering(&self)
        -> native_framework::WindowConfiguration {
        self.display_area.configuration().window
    }
    pub(in crate::window_manager) fn local_is_focusable(&self) -> bool {
        self.display_area.window_container.local_is_focusable()
    }

    pub(in crate::window_manager) fn name(&self) -> &str { self.display_area.name() }

    pub(in crate::window_manager) fn visible_requested(&self) -> bool {
        self.display_area.window_container.visible_requested()
    }

    pub(in crate::window_manager) fn animation_service(&self) -> Result<Arc<WindowManagerService>, String> {
        self.display_area.window_container.animation_service()
    }



    pub(in crate::window_manager) fn set_display_content(&mut self, display: &Arc<DisplayContent>) {
        self.display_area.set_display_content(display);
    }

    pub(in crate::window_manager) fn pending_transaction(&self) -> Arc<Mutex<Option<Transaction>>> {
        self.display_area.pending_transaction()
    }


    pub(in crate::window_manager) fn organizer_candidate(&self)
        -> Option<(Arc<ActivityTaskDisplayAreaOrganizerController>, i32)> {
        self.display_area.organizer_candidate()
    }

    /// Constructs DisplayArea.Tokens then ImeContainer's initially false layer
    /// flag, before any later DisplayContent field initializer is evaluated.
    pub(in crate::window_manager) fn new<T: WindowContainerIdentity>(
        container: &Arc<T>,
        service: &Arc<WindowManagerService>,
        atm: &ActivityTaskManagerAuthority,
    ) -> Self {
        let display_area = DisplayAreaState::new(
            container,
            service,
            atm,
            DisplayAreaType::AboveTasks,
            "ImeContainer",
            FEATURE_IME,
        );
        let identity: Arc<dyn WindowContainerIdentity> = container.clone();
        Self {
            display_area,
            last_keyguard_forced_orientation: SCREEN_ORIENTATION_UNSPECIFIED,
            comparator: WindowTokenLayerComparator,
            orienting_predicate: TokensOrientingWindowPredicate {
                tokens: Arc::downgrade(&identity),
            },
            needs_layer: false,
        }
    }
}

/// A Task allocated under this TDA is retained both by WindowContainer.mChildren
/// and by the HOME/PINNED cache as the same Arc, as in the original Java owner.
/// The concrete Task constructor supplies this projection when its synchronous
/// ATMS/AMS callbacks have been connected.
pub(in crate::window_manager) trait TaskDisplayAreaTask: DisplayAreaObject {
    fn configuration_source_for_tree(self:Arc<Self>,member:ConfigurationContainerMember)->ConfigurationTreeSource;
    fn task_id(&self) -> i32;
    fn activity_type(&self) -> i32;
    fn remote_token_binder(&self) -> Result<SpIBinder, String>;
    fn is_focusable_and_visible(&self) -> Result<bool, String>;
    fn has_initial_empty_orientation(&self) -> Result<bool, String>;
    fn has_force_stop_matching_activity(&self, package_name: Option<&str>,
        even_persistent: bool, user_id: i32) -> Result<bool, String>;
    #[cfg(target_os = "android")]
    fn as_configuration_root_task(self: Arc<Self>)
        -> Arc<dyn crate::native_activity_task_manager::ActivityTaskConfigurationRootTask>;
}

/// DisplayAreaPolicy.DefaultProvider's one default TaskDisplayArea allocation.
/// It is constructed before the policy's feature tree and passed into that tree
/// as an existing area; neither a Root Task nor a second TDA is fabricated here.
#[allow(dead_code)]
pub(in crate::window_manager) struct TaskDisplayArea {
    sync_owner: Weak<Self>,
    object_hash: std::sync::atomic::AtomicI32,
    display_area: Mutex<Option<DisplayAreaState>>,
    parent: Mutex<Option<AreaParent>>,
    surface_control: Mutex<Option<Arc<SurfaceControl>>>,
    // Same WindowContainer.mListeners as its ConfigurationContainer registration,
    // separate from TaskDisplayArea's root-task-order listeners.
    window_context_listeners: Mutex<Vec<Arc<crate::window_manager::window_context_listener_controller::WindowContextListener>>>,
    display: Weak<DisplayContent>,
    root: Weak<RootWindowContainer>,
    atm: Weak<ActivityTaskManagerAuthority>,
    background_color: std::sync::atomic::AtomicI32,
    color_layer_counter: std::sync::atomic::AtomicI32,
    root_home_task: Mutex<Option<Arc<dyn TaskDisplayAreaTask>>>,
    root_pinned_task: Mutex<Option<Arc<dyn TaskDisplayAreaTask>>>,
    preferred_top_focusable_root_task: Mutex<Option<Arc<Task>>>,
    launch_adjacent_flag_root_task: Mutex<Option<Arc<Task>>>,
    launch_root_tasks: Mutex<Vec<LaunchRootTaskDef>>,
    created_by_organizer: bool,
    can_host_home_task: bool,
    removed: std::sync::atomic::AtomicBool,
    // Java field initializer is zero; INVALID_TASK_ID is written only by removal/back.
    last_leaf_task_to_front_id: Mutex<i32>,
    last_focused_root_task: Mutex<Option<Arc<Task>>>,
    root_task_order_changed_listeners: Mutex<Vec<Arc<dyn RootTaskOrderChangedListener>>>,
    temp_configuration: Mutex<Configuration>,
}

/// The original TaskDisplayArea ordered native listener, not an APP callback capability.
pub(in crate::window_manager) trait RootTaskOrderChangedListener: Send + Sync {
    fn on_root_task_order_changed(&self, root_task: &Arc<Task>) -> Result<(), CallbackFailure>;
}

struct LaunchRootTaskDef {
    task: Arc<dyn TaskDisplayAreaTask>,
    windowing_modes: Vec<i32>,
    activity_types: Vec<i32>,
}

impl crate::window_manager::window_container_sync::ContainerSync for TaskDisplayArea {
    fn with_sync_container<T>(&self, body: impl FnOnce(&mut WindowContainerState) -> T)
        -> Result<T, CallbackFailure> {
        let mut fields = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let area = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(body(&mut area.window_container))
    }

    fn sync_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.animation_children()
    }

    fn sync_parent(&self) -> Option<AreaParent> {
        self.parent_for_ordering()
    }

    fn retained_sync_member(&self) -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncMember>, CallbackFailure> {
        Ok(self.sync_owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
}

impl crate::window_manager::window_container_sync::InheritedContainerSync for TaskDisplayArea {
    fn inherited_sync_identity_hash(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }
    fn inherited_sync_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.object_to_string_for_remote_token()
    }
    fn inherited_sync_visibility(&self) -> Result<bool, CallbackFailure> {
        self.visible_requested().map_err(ordering_failure)
    }
    fn inherited_sync_fills_parent(&self) -> bool { true }
}

impl WindowContainerIdentity for TaskDisplayArea {
    fn object_to_string_for_remote_token(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{}@{}", self.name(), native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)).to_utf16_vec())
    }
}

impl crate::native_activity_task_manager::OrganizedDisplayArea for TaskDisplayArea {
    fn feature_id(&self) -> Result<i32, CallbackFailure> { TaskDisplayArea::feature_id(self).map_err(ordering_failure) }
    fn display_id(&self) -> Result<i32, CallbackFailure> { self.display_id_for_options() }
    fn organizer(&self) -> Option<native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerReference> {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().and_then(|s| s.organizer.clone())
    }
    fn set_organizer(&self, next: Option<native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerReference>, skip: bool) -> Result<(), CallbackFailure> {
        set_display_area_organizer(self, &self.display_area, next, skip,
            || self.migrate_display_area_surface())
    }
    fn info(&self) -> Result<Arc<native_framework::native_display_area_info::DisplayAreaInfo>, CallbackFailure> {
        let (token,feature,display,config) = { let g = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let s = g.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (s.remote_token.to_window_container_token(),s.feature_id,
                s.window_container.display_content().map_err(ordering_failure)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?,s.configuration()) };
        let info = native_framework::native_display_area_info::DisplayAreaInfo::new(token,display.display_id_for_root(),feature);
        *info.root_display_area_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = display.root_display_area_feature_id()?;
        info.configuration.set_to(&config); Ok(info)
    }
    fn leash(&self, callsite: &str) -> Result<Arc<SurfaceControl>, CallbackFailure> {
        let surface = self.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        SurfaceControl::copy_of(surface.as_ref(),callsite)
    }
    fn trusted(&self) -> Result<bool, CallbackFailure> {
        let display = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.window_container.display_content().map_err(ordering_failure)?;
        display.map_or(Ok(false),|display| display.is_trusted().map_err(ordering_failure))
    }
    fn name(&self) -> Vec<u16> { TaskDisplayArea::name(self).to_utf16_vec() }
}
impl TaskDisplayArea {
    pub(in crate::window_manager) fn display_for_window_context(&self)
        -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.display_content().map_err(ordering_failure)
    }
    pub(in crate::window_manager) fn configuration_reference_for_window_context(&self)
        -> Result<native_framework::native_configuration::ConfigurationReference, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.full_configuration_reference())
    }
    pub(in crate::window_manager) fn register_window_context_listener(&self,
        listener: Arc<crate::window_manager::window_context_listener_controller::WindowContextListener>, dispatch: bool)
        -> Result<(), CallbackFailure> {
        {
            let mut listeners = self.window_context_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if listeners.iter().any(|entry| Arc::ptr_eq(entry, &listener)) { return Ok(()); }
            listeners.push(listener.clone());
        }
        {
            let mut state = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .window_container.add_configuration_listener(listener.clone());
        }
        if dispatch {
            listener.on_requested_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Resolved));
            listener.on_merged_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Merged))?;
            listener.on_display_changed()?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn unregister_window_context_listener(&self,
        listener: &Arc<crate::window_manager::window_context_listener_controller::WindowContextListener>)
        -> Result<(), CallbackFailure> {
        let retired = {
            let mut listeners = self.window_context_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            listeners.iter().position(|entry| Arc::ptr_eq(entry, listener))
                .map(|index| listeners.remove(index))
        };
        let configuration = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.remove_configuration_listener(Arc::as_ptr(listener).cast::<()>());
        // Actual listener/code retirement is outside both storage borrows.
        drop(retired);
        drop(configuration);
        Ok(())
    }
    pub(in crate::window_manager) fn set_animation_background_color(&self, color: i32, restore: bool)
        -> Result<(), CallbackFailure> {
        use std::sync::atomic::Ordering::Relaxed;
        self.background_color.store(color, Relaxed);
        let value = color as u32;
        let rgb = [((value >> 16) & 255) as f32 / 255.0,
            ((value >> 8) & 255) as f32 / 255.0, (value & 255) as f32 / 255.0];
        if !restore { self.color_layer_counter.fetch_add(1, Relaxed); }
        if let Some(surface) = self.surface_control() {
            let pending = self.pending_transaction()?;
            let mut transaction = PendingTransactionLease::new(pending).map_err(ordering_failure)?;
            transaction.transaction().set_color(&surface, rgb)?;
            drop(transaction);
            let service = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .window_container.window_manager_service().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            service.schedule_animation_locked()?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn clear_animation_background_color(&self) -> Result<(), CallbackFailure> {
        use std::sync::atomic::Ordering::Relaxed;
        let counter = self.color_layer_counter.fetch_sub(1, Relaxed).wrapping_sub(1);
        if counter == 0 {
            if let Some(surface) = self.surface_control() {
                let mut transaction = PendingTransactionLease::new(self.pending_transaction()?).map_err(ordering_failure)?;
                transaction.transaction().unset_color(&surface)?;
                drop(transaction);
                let service = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .window_container.window_manager_service().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                service.schedule_animation_locked()?;
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn own_sync_group_for_child(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>>, CallbackFailure> {
        let own = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.window_container.own_sync_group();
        if own.is_some() { return Ok(own); }
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        parent.map_or(Ok(None), |parent| parent.inherited_sync_group())
    }
    fn migrate_display_area_surface(&self) -> Result<(), CallbackFailure> {
        let MigratedDisplayAreaSurface { surface: _surface, sync, pending: _pending, service } =
            migrate_organized_display_area_surface(self, &self.display_area, true)?;
        // TaskDisplayArea.migrateToNewSurfaceControl override after super.
        if self.color_layer_counter.load(std::sync::atomic::Ordering::Relaxed) > 0 {
            self.set_animation_background_color(self.background_color.load(std::sync::atomic::Ordering::Relaxed), true)?;
        }
        // Original override reads its CURRENT parent only after super and the
        // color-layer update; those earlier owner calls may change this field.
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(parent) = parent { let mut t = PendingTransactionLease::new(sync).map_err(ordering_failure)?;
            parent.assign_layers_after_area_migration(t.transaction())?; }
        service.schedule_animation_locked()?; Ok(())
    }
    fn update_display_area_surface_position(&self) -> Result<(), CallbackFailure> {
        update_organized_display_area_surface_position(self, &self.display_area)
    }
}

impl TaskDisplayArea {
    /// Original removeLaunchRootTask removes only this exact root's definition.
    pub(in crate::window_manager) fn remove_launch_root_task(&self, task: &Task) {
        let removed = {
            let mut roots = self.launch_root_tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            roots.iter().position(|definition| {
                std::ptr::eq(definition.task.as_ref() as *const dyn TaskDisplayAreaTask as *const (),
                    task as *const Task as *const ())
            }).map(|at| roots.remove(at))
        };
        drop(removed);
    }
    pub(in crate::window_manager) fn can_specify_orientation(&self, orientation: i32)
        -> Result<bool, CallbackFailure> {
        if !self.display_for_launch()?.is_orientation_requesting_task_display_area(self) {
            return Ok(false);
        }
        let policy = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .orientation_policy();
        Ok(!policy.should_ignore(orientation)?)
    }
    /// ConfigurationContainer.matchParentBounds reads the actual resolved override,
    /// not equality between full bounds and the parent's current full bounds.
    pub(in crate::window_manager) fn match_parent_bounds(&self) -> Result<bool, CallbackFailure> {
        let guard = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let area = guard.as_ref().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?;
        Ok(area.window_container.resolved_override_configuration().window.bounds.is_empty())
    }
    pub(in crate::window_manager) fn on_descendant_orientation_changed(&self,
        requesting: Option<&Arc<ActivityRecord>>) -> Result<bool, CallbackFailure> {
        let orientation = requesting.map_or(Ok(SCREEN_ORIENTATION_UNSET), |record|
            record.override_orientation_for_parent())?;
        let policy = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?.orientation_policy();
        if policy.should_ignore(orientation)? { return Ok(false); }
        self.parent_for_ordering().map_or(Ok(false), |parent|
            parent.on_descendant_orientation_changed(requesting))
    }
    pub(in crate::window_manager) fn has_pinned_task(&self) -> bool {
        self.root_pinned_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    pub(in crate::window_manager) fn remove_task_child_for_finish(self: &Arc<Self>, task: &Arc<Task>)
        -> Result<(), CallbackFailure> {
        let child: Arc<dyn DisplayAreaObject> = task.clone();
        let removed = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .window_container.remove_child(child.as_ref());
        let removed = removed.ok_or_else(|| {
            let mut message: Vec<u16> = "removeChild: container=".to_utf16_vec();
            message.extend(child.area_name());
            message.extend(" is not a child of container=".encode_utf16());
            message.extend(self.name().encode_utf16());
            native_throwable_sdk::illegal_argument_message(Some(&message))
        })?;
        self.adjust_tree_weight(child.tree_weight()?.wrapping_neg())?;
        let mut visible = false;
        for child in self.child_snapshot().iter().rev() {
            if child.visible_requested().map_err(ordering_failure)? { visible = true; break; }
        }
        let changed = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .window_container.set_visible_requested(visible);
        if changed {
            if let Some(parent) = self.parent_for_ordering() {
                parent.on_child_visible_requested_changed(Some(self.as_ref()))?;
            }
        }
        self.root_for_launch()?.invalidate_task_layers_for_launch()?;
        if !task.is_reparenting_for_task()? {
            task.detach_parent_for_finish(AreaParent::TaskDisplayArea(Arc::downgrade(self)))?;
        }
        drop(removed);
        for field in [&self.preferred_top_focusable_root_task, &self.launch_adjacent_flag_root_task] {
            let old = {
                let mut field = field.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if field.as_ref().map_or(false, |value| Arc::ptr_eq(value, task)) { field.take() } else { None }
            };
            drop(old);
        }
        self.display_for_launch()?.release_self_if_needed_for_finish()?;
        self.on_root_task_order_changed(task)?;
        self.atm.upgrade().ok_or_else(|| ordering_failure("TDA ATMS released"))?
            .update_sleep_if_needed_locked().map_err(|error| error.into_callback_failure())?;
        self.remove_root_task_reference_for_finish(task)
    }

    pub(in crate::window_manager) fn remove_root_task_reference_for_finish(&self, task: &Arc<Task>)
        -> Result<(), CallbackFailure> {
        let pointer = Arc::as_ptr(task) as *const ();
        let home = {
            let mut field = self.root_home_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if field.as_ref().map_or(false, |value| std::ptr::eq(Arc::as_ptr(value).cast::<()>(), pointer)) {
                Some(field.take())
            } else { None }
        };
        if let Some(home) = home { drop(home); return Ok(()); }
        let pinned = {
            let mut field = self.root_pinned_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if field.as_ref().map_or(false, |value| std::ptr::eq(Arc::as_ptr(value).cast::<()>(), pointer)) {
                field.take()
            } else { None }
        };
        drop(pinned);
        Ok(())
    }

    pub(in crate::window_manager) fn is_root_pinned_task(&self, task: &Task) -> Result<bool, CallbackFailure> {
        Ok(self.root_pinned_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map_or(false, |pinned| std::ptr::eq(Arc::as_ptr(pinned).cast::<()>(),
                (task as *const Task).cast::<()>())))
    }
    pub(in crate::window_manager) fn add_root_task_reference_for_organizer(&self, task: &Arc<Task>)
        -> Result<(), CallbackFailure> {
        if task.activity_type() == 2 {
            let home = self.root_home_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(home) = home {
                let mut candidate = Some(task.clone());
                let mut descendant = false;
                while let Some(current) = candidate {
                    if std::ptr::eq(Arc::as_ptr(&current).cast::<()>(), Arc::as_ptr(&home).cast::<()>()) {
                        descendant = true; break;
                    }
                    candidate = match current.parent_for_ordering() {
                        Some(AreaParent::Task(parent)) => Some(parent.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?),
                        _ => None,
                    };
                }
                if !descendant {
                    let mut message: Vec<u16> = "addRootTaskReferenceIfNeeded: root home task=".to_utf16_vec();
                    message.extend(home.object_to_string_for_remote_token()?);
                    message.extend(" already exist on display=".encode_utf16());
                    message.extend(self.object_to_string_for_remote_token()?);
                    message.extend(" rootTask=".encode_utf16());
                    message.extend(task.original_object_to_string()?);
                    return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
                }
            } else {
                *self.root_home_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(task.clone());
            }
        }
        if matches!(task.parent_for_ordering(), Some(AreaParent::Task(_))) { return Ok(()); }
        if task.windowing_mode_for_launch()? == 2 {
            if let Some(pinned) = self.root_pinned_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
                let mut message: Vec<u16> = "addRootTaskReferenceIfNeeded: root pinned task=".to_utf16_vec();
                message.extend(pinned.object_to_string_for_remote_token()?);
                message.extend(" already exist on display=".encode_utf16());
                message.extend(self.object_to_string_for_remote_token()?);
                message.extend(" rootTask=".encode_utf16());
                message.extend(task.original_object_to_string()?);
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
            *self.root_pinned_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(task.clone());
        }
        Ok(())
    }
    pub(in crate::window_manager) fn on_root_task_windowing_mode_changed(self: &Arc<Self>, task: &Arc<Task>)
        -> Result<(), CallbackFailure> {
        self.remove_root_task_reference_for_finish(task)?;
        self.add_root_task_reference_for_organizer(task)?;
        if self.is_root_pinned_task(task)? && self.child_snapshot().last().map_or(true, |top|
            !std::ptr::eq(Arc::as_ptr(top).cast::<()>(), Arc::as_ptr(task).cast::<()>())) {
            self.position_child_for_launch(task.clone(), i32::MAX, false)?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn set_launch_adjacent_root(&self, task: Option<Arc<Task>>) {
        let old = std::mem::replace(&mut *self.launch_adjacent_flag_root_task.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), task);
        drop(old);
    }

    pub(in crate::window_manager) fn on_leaf_task_removed(&self, task_id: i32) {
        let mut field = self.last_leaf_task_to_front_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *field == task_id { *field = -1; }
    }

    pub(in crate::window_manager) fn position_child_for_launch(self: &Arc<Self>, child: Arc<dyn DisplayAreaObject>,
        position: i32, mut including_parents: bool) -> Result<(), CallbackFailure> {
        let Some(task) = Arc::clone(&child).as_task() else {
            if Arc::clone(&child).as_task_display_area().is_none() {
                let message = "TaskDisplayArea can only position Task and TaskDisplayArea";
                return Err(native_throwable_sdk::illegal_argument_message(
                    Some(&message.to_utf16_vec())));
            }
            return self.position_area_child_for_launch(child, position, including_parents);
        };
        let children = self.child_snapshot();
        let top = position >= children.len() as i32 - 1;
        let bottom = position <= 0;
        let old = children.iter().position(|value| same_container(value, &child))
            .map(|value| value as i32).unwrap_or(-1);
        if task.is_always_on_top_for_ordering()? && !top {
            native_framework::native_log_output::warning_record(
                native_framework::native_log_output::SYSTEM, "WindowManager",
                &format!("Ignoring move of always-on-top root task={} to bottom", self.name()));
            self.mutate_child_position(&child, old)?;
            return Ok(());
        }
        let display = self.display_for_launch()?;
        if (!display.is_trusted().map_err(ordering_failure)? || display.dont_move_to_top_for_ordering())
            && !self.is_parent_on_top()? {
            including_parents = false;
        }
        let adjusted = self.position_for_root_task(&children, &task, position, false)?;
        self.mutate_child_position(&child, adjusted)?;
        if including_parents && (top || bottom) {
            if let Some(parent) = self.parent_for_ordering() {
                parent.position_child(self.clone(), if top { i32::MAX } else { i32::MIN }, true)?;
            }
        }
        task.update_task_movement(top, bottom, adjusted)?;
        let focusable = top && task.is_top_activity_focusable()?;
        if focusable {
            let preferred = if task.get_visibility(None)? != crate::window_manager::task::TaskFragmentVisibility::Invisible {
                Some(task.clone())
            } else { None };
            let old = std::mem::replace(&mut *self.preferred_top_focusable_root_task.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), preferred);
            drop(old);
        } else {
            let old = {
                let mut field = self.preferred_top_focusable_root_task.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if field.as_ref().map_or(false, |value| Arc::ptr_eq(value, &task)) { field.take() }
                else { None }
            };
            drop(old);
        }
        let atm = self.atm.upgrade().ok_or_else(|| ordering_failure("TDA ATMS released"))?;
        atm.update_top_resumed_activity_if_needed("positionChildTaskAt")?;
        let new_position = self.child_snapshot().iter().position(|value| same_container(value, &child))
            .map(|value| value as i32).unwrap_or(-1);
        if new_position != old {
            self.on_root_task_order_changed(&task)?;
        }
        Ok(())
    }

    fn is_parent_on_top(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        match self.parent_for_ordering() {
            Some(parent) => parent.is_child_on_top(&(self.clone() as Arc<dyn DisplayAreaObject>)),
            None => Ok(false),
        }
    }

    fn position_for_root_task(&self, children: &[Arc<dyn DisplayAreaObject>],
        task: &Arc<Task>, requested: i32, adding: bool) -> Result<i32, CallbackFailure> {
        fn priority(area: &TaskDisplayArea, child: Arc<dyn DisplayAreaObject>)
            -> Result<i32, CallbackFailure> {
            if let Some(nested) = Arc::clone(&child).as_task_display_area() {
                let top = nested.child_snapshot().last().cloned()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                return priority(&nested, top);
            }
            let task = child.as_task().ok_or_else(|| ordering_failure("TDA priority child class mismatch"))?;
            let wm = area.display_for_launch()?.window_manager_for_ordering().map_err(ordering_failure)?;
            let assistant_on_top = wm.assistant_on_top_of_dream_for_ordering().map_err(ordering_failure)?;
            let kind = task.activity_type_for_launch();
            if assistant_on_top && kind == 4 { return Ok(4); }
            if kind == 5 { return Ok(3); }
            if task.windowing_mode_for_launch()? == 2 { return Ok(2); }
            if task.is_always_on_top_for_ordering()? { return Ok(1); }
            Ok(0)
        }
        let child: Arc<dyn DisplayAreaObject> = task.clone();
        // Original findMax runs before findMin, and repeatedly evaluates priority.
        let mut max = 0;
        for index in (0..children.len()).rev() {
            if priority(self, children[index].clone())? <= priority(self, child.clone())?
                && !same_container(&children[index], &child) {
                max = index as i32; break;
            }
        }
        let mut min = i32::MIN;
        for (index, value) in children.iter().enumerate() {
            if priority(self, value.clone())? < priority(self, child.clone())? { min = index as i32; }
            else { break; }
        }
        let previous = children.iter().position(|value| same_container(value, &child))
            .map(|value| value as i32).unwrap_or(-1);
        if task.is_always_on_top_for_ordering()? && previous > min { min = previous; }
        let requested = if requested == i32::MAX { children.len() as i32 }
            else if requested == i32::MIN { 0 } else { requested };
        let mut target = requested.min(max).max(min);
        if target != requested && (adding || target < previous) { target += 1; }
        Ok(target)
    }

    fn mutate_child_position(&self, child: &Arc<dyn DisplayAreaObject>, position: i32)
        -> Result<(), CallbackFailure> {
        let (changed, kind, children) = {
            let mut state = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = state.as_mut().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?;
            let (changed, _) = state.window_container.position_child(child, position)?;
            (changed, state.area_type, state.children().to_vec())
        };
        if changed {
            check_display_area_child_order(kind, &children, child)?;
            self.root_for_launch()?.invalidate_task_layers_for_launch()?;
        }
        Ok(())
    }

    fn position_area_child_for_launch(self: &Arc<Self>, child: Arc<dyn DisplayAreaObject>,
        position: i32, including_parents: bool) -> Result<(), CallbackFailure> {
        let adjusted = display_area_child_position(&self.child_snapshot(), &child, position)?;
        self.mutate_child_position(&child, adjusted)?;
        if including_parents && matches!(position, i32::MIN | i32::MAX) {
            if let Some(parent) = self.parent_for_ordering() {
                parent.position_child(self.clone(), position, true)?;
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn on_leaf_task_moved(&self, task: &Arc<Task>, top: bool, bottom: bool)
        -> Result<(), CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(|| ordering_failure("TDA ATMS released"))?;
        if bottom {
            let info = task.get_task_info()?;
            atm.task_change_notifications().notify_task_moved_to_back(info)?;
        }
        let id = task.task_id();
        if !top {
            let was_front = {
                let mut field = self.last_leaf_task_to_front_id.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if *field == id { *field = -1; true } else { false }
            };
            if was_front {
                for leaf in self.leaf_tasks_top_down().map_err(ordering_failure)? {
                    if let Some(activity) = leaf.top_most_activity_for_ordering()? {
                        let actual_task = activity.task_for_info().map_err(ordering_failure)?
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let info = actual_task.get_task_info()?;
                        atm.task_change_notifications().notify_task_moved_to_front(info)?;
                        break;
                    }
                }
            }
            return Ok(());
        }
        if id == *self.last_leaf_task_to_front_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            || task.top_running_activity_for_launch(false)?.is_none() { return Ok(()); }
        *self.last_leaf_task_to_front_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = id;
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        let _ = write_event_array(30002, Some(&[EventItem::Int32(task.user_id_for_ordering()?),
            EventItem::Int32(id), EventItem::Int32(self.display_for_launch()?.display_id_for_root())]));
        let info = task.get_task_info()?;
        atm.task_change_notifications().notify_task_moved_to_front(info)
    }

    fn on_root_task_order_changed(&self, task: &Arc<Task>) -> Result<(), CallbackFailure> {
        // The original listener list is owned below; dispatch is never moved to a new Handler.
        for listener in self.root_task_order_changed_listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone().iter().rev() {
            listener.on_root_task_order_changed(task)?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn update_last_focused_root_task(&self, previous: Option<Arc<Task>>, reason: &str)
        -> Result<(), CallbackFailure> {
        let current = self.focused_root_task()?;
        let same = match (&current, &previous) {
            (None, None) => true,
            (Some(current), Some(previous)) => Arc::ptr_eq(current, previous),
            _ => false,
        };
        if same { return Ok(()); }
        let display = self.display_for_launch()?;
        if display.sleeping_for_task_info() {
            if let Some(current) = &current { current.clear_last_paused_activity()?; }
        }
        let previous_id = previous.as_ref().map_or(-1, |task| task.task_id());
        let current_id = current.as_ref().map_or(-1, |task| task.task_id());
        let old = std::mem::replace(&mut *self.last_focused_root_task.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), previous);
        drop(old);
        use native_framework::native_event_log_client::{EventItem, write_event_array};
        use crate::native_activity_task_manager::ActivityTaskRootWindowContainer;
        let _ = write_event_array(30044, Some(&[EventItem::Int32(self.root_for_launch()?.current_user()
            .map_err(ordering_failure)?), EventItem::Int32(display.display_id_for_root()),
            EventItem::Int32(current_id), EventItem::Int32(previous_id), EventItem::String(reason)]));
        Ok(())
    }

    pub(in crate::window_manager) fn last_focused_root_task_for_resume(&self) -> Option<Arc<Task>> {
        self.last_focused_root_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(in crate::window_manager) fn clear_preferred_focusable_task(&self) {
        let old = self.preferred_top_focusable_root_task.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(old);
    }

    pub(in crate::window_manager) fn is_removed(&self) -> Result<bool, CallbackFailure> {
        Ok(self.removed.load(std::sync::atomic::Ordering::Relaxed))
    }

    pub(in crate::window_manager) fn next_focusable_root_task(&self, current: &Arc<Task>, ignore_current: bool)
        -> Result<Option<Arc<Task>>, CallbackFailure> {
        let _current_windowing_mode = current.window_configuration_for_ordering()
            ?.windowing_mode;
        for child in self.child_snapshot().into_iter().rev() {
            if let Some(area) = Arc::clone(&child).as_task_display_area() {
                if let Some(task) = area.next_focusable_root_task(current, ignore_current)? {
                    return Ok(Some(task));
                }
                continue;
            }
            let task = child.as_task().ok_or_else(|| ordering_failure("TDA focus child is not a Task"))?;
            if ignore_current && Arc::ptr_eq(&task, current) { continue; }
            if task.is_focusable_and_visible_for_launch()? { return Ok(Some(task)); }
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn home_activity(&self)
        -> Result<Option<Arc<crate::window_manager::activity_record::ActivityRecord>>, CallbackFailure> {
        use crate::native_activity_task_manager::ActivityTaskRootWindowContainer;
        let user = self.root_for_launch()?.current_user().map_err(ordering_failure)?;
        let Some(home) = self.get_root_home_task() else { return Ok(None); };
        let home = home.as_task().ok_or_else(|| ordering_failure("HOME Task class mismatch"))?;
        Ok(home.activities_for_layer_rank()?.into_iter().find(|activity|
            activity.activity_type_for_task() == 2 && (user == -1 || activity.user_id_for_task() == user)))
    }

    pub(in crate::window_manager) fn move_home_activity_to_top(&self, reason: &str) -> Result<(), CallbackFailure> {
        if let Some(home) = self.home_activity()? { home.move_focusable_activity_to_top(reason)?; }
        Ok(())
    }

    pub(in crate::window_manager) fn move_home_root_task_to_front(self: &Arc<Self>, reason: &str)
        -> Result<(), CallbackFailure> {
        let root = self.root_for_launch()?;
        let wms = root.window_manager_service().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let atm = wms.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
        let Some(home) = self.get_or_create_root_home_task(&wms, &atm)? else { return Ok(()); };
        let home = home.as_task().ok_or_else(|| ordering_failure("HOME Task class mismatch"))?;
        home.move_to_front_for_launch(reason, None)
    }

    /// Original moveRootTaskBehindRootTask, on the same parent's ordered children.
    pub(in crate::window_manager) fn move_root_task_behind(self: &Arc<Self>, root: &Arc<Task>, target: &Arc<Task>)
        -> Result<(), CallbackFailure> {
        let children = self.child_snapshot();
        let index = |expected: &Arc<Task>| children.iter().position(|child|
            Arc::clone(child).as_task().is_some_and(|task| Arc::ptr_eq(&task, expected)));
        let (Some(root_index), Some(target_index)) = (index(root), index(target)) else {
            return Ok(());
        };
        let position = target_index.saturating_sub(usize::from(root_index <= target_index));
        self.position_child_for_launch(root.clone(), position as i32, false)
    }

    /// Original topRunningActivity(false): focused root first, then other
    /// focusable roots in reverse child order, recursing through nested TDAs.
    pub(in crate::window_manager) fn top_running_activity_for_resume(&self)
        -> Result<Option<Arc<crate::window_manager::activity_record::ActivityRecord>>, CallbackFailure> {
        self.top_running_activity_considering_keyguard(false)
    }

    pub(in crate::window_manager) fn all_resumed_activities_complete_for_launch(&self)
        -> Result<bool, CallbackFailure> {
        let count = self.child_snapshot().len();
        for index in (0..count).rev() {
            let child = self.child_snapshot().get(index).cloned()
                .ok_or_else(|| ordering_failure("TDA child changed during allResumedActivitiesComplete"))?;
            if let Some(area) = Arc::clone(&child).as_task_display_area() {
                if !area.all_resumed_activities_complete_for_launch()? { return Ok(false); }
                continue;
            }
            let task = child.as_task().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            if task.top_resumed_activity()?.map_or(false, |activity|
                activity.lifecycle_for_pause() != Some(crate::window_manager::activity_record::ActivityRecordLifecycle::Resumed)) {
                return Ok(false);
            }
        }
        let focused = self.focused_root_task()?;
        let retired = std::mem::replace(&mut *self.last_focused_root_task.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), focused);
        drop(retired);
        Ok(true)
    }

    pub(in crate::window_manager) fn ensure_activities_visible_for_resumed_launch(&self)
        -> Result<(), CallbackFailure> {
        fn visit(area: &TaskDisplayArea) -> Result<(), CallbackFailure> {
            let count = area.child_snapshot().len();
            for index in (0..count).rev() {
                let child = area.child_snapshot().get(index).cloned()
                    .ok_or_else(|| ordering_failure("TDA child changed during ensureActivitiesVisible"))?;
                if let Some(nested) = Arc::clone(&child).as_task_display_area() { visit(&nested)?; }
                else {
                    child.as_task().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
                        .ensure_activity_visibility(None, 0, false, true)?;
                }
            }
            Ok(())
        }
        let atm = self.atm.upgrade().ok_or_else(|| ordering_failure("TDA ATMS released"))?;
        atm.begin_activity_visibility_update()?;
        let result = visit(self);
        atm.end_activity_visibility_update()?;
        result
    }

    pub(in crate::window_manager) fn top_running_activity_considering_keyguard(&self, consider_keyguard: bool)
        -> Result<Option<Arc<crate::window_manager::activity_record::ActivityRecord>>, CallbackFailure> {
        let top = self.top_running_activity_in_roots(consider_keyguard)?;
        if let Some(activity) = top.as_ref().filter(|_| consider_keyguard) {
            let root = self.root_for_launch()?;
            let wm = root.window_manager_service().ok_or_else(|| ordering_failure("WMS released"))?;
            let atm = wm.activity_task_manager_for_display_window_settings().map_err(CallbackFailure::new)?;
            if atm.is_keyguard_locked_for_launch(activity.display_id_for_launch_power()?)
                && !activity.can_show_when_locked_for_finish()? { return Ok(None); }
        }
        Ok(top)
    }

    fn top_running_activity_in_roots(&self, consider_keyguard: bool)
        -> Result<Option<Arc<crate::window_manager::activity_record::ActivityRecord>>, CallbackFailure> {
        let focused = self.focused_root_task()?;
        if let Some(focused) = &focused {
            if let Some(activity) = focused.top_running_activity_for_launch(false)? { return Ok(Some(activity)); }
        }
        for child in self.child_snapshot().into_iter().rev() {
            if let Some(area) = Arc::clone(&child).as_task_display_area() {
                if let Some(activity) = area.top_running_activity_considering_keyguard(consider_keyguard)? { return Ok(Some(activity)); }
            } else if let Some(task) = child.as_task() {
                if focused.as_ref().map_or(false, |focused| Arc::ptr_eq(focused, &task))
                    || !task.is_top_activity_focusable()? { continue; }
                if let Some(activity) = task.top_running_activity_for_launch(false)? { return Ok(Some(activity)); }
            } else { return Err(ordering_failure("TDA.topRunningActivity child class is not paired")); }
        }
        Ok(None)
    }

    /// Original forAllRootTasks order; a nested TDA is visited rather than
    /// copied into a task map or traversed twice through its parent's leaf list.
    pub(in crate::window_manager) fn root_tasks_top_down(&self) -> Result<Vec<Arc<Task>>, CallbackFailure> {
        let mut result = Vec::new();
        for child in self.child_snapshot().into_iter().rev() {
            if let Some(area) = Arc::clone(&child).as_task_display_area() {
                result.extend(area.root_tasks_top_down()?);
            } else if let Some(task) = child.as_task() { result.push(task); }
            else { return Err(ordering_failure("TDA root-task traversal child class is not paired")); }
        }
        Ok(result)
    }

    /// Finds the already attached background Home/Recents activity. The
    /// visible leaves and restore target are selected from its original parent.
    pub(in crate::window_manager) fn existing_recents_for_launch(&self,
        service: &crate::native_activity_task_manager::ActivityTaskManagerAuthority,
        component: &native_framework::native_intent::ComponentName, activity_type: i32)
        -> Result<Option<crate::native_activity_task_manager::ExistingRecentsLaunch>, CallbackFailure> {
        use crate::native_activity_task_manager::{ActivityTaskStarterRecord, ActivityTaskTransitionParticipant,
            ExistingRecentsLaunch};

        let Some(root) = self.root_tasks_top_down()?.into_iter().find(|root|
            root.activity_type_for_launch() == activity_type) else { return Ok(None); };
        let Some(activity) = root.top_running_activity_for_launch(false)? else { return Ok(None); };
        if activity.is_visible_requested() || !activity.attached_to_process()?
            || &activity.activity_component_for_input_sink()? != component {
            return Ok(None);
        }
        let Some(process) = activity.process_for_launch_power() else { return Ok(None); };
        if !service.is_caller_recents(process.uid()).map_err(CallbackFailure::new)? {
            return Ok(None);
        }
        let Some(task) = activity.task_for_info().map_err(ordering_failure)? else { return Ok(None); };
        let area = root.display_area_for_info().map_err(ordering_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut hidden_roots: Vec<Arc<dyn ActivityTaskTransitionParticipant>> = Vec::new();
        let mut visible_leaves: Vec<Arc<dyn ActivityTaskTransitionParticipant>> = Vec::new();
        let siblings = area.child_snapshot().into_iter().filter_map(|child| child.as_task())
            .collect::<Vec<_>>();
        let Some(root_index) = siblings.iter().position(|task| Arc::ptr_eq(task, &root))
        else { return Ok(None); };
        let above = &siblings[root_index + 1..];
        let restore_below = above.first().cloned();
        for candidate in above.iter().rev() {
            if candidate.is_always_on_top_for_ordering()? || matches!(candidate.windowing_mode_for_launch()?, 2 | 5)
                || !candidate.visible_requested().map_err(ordering_failure)? {
                continue;
            }
            hidden_roots.push(candidate.clone());
            candidate.clone().for_each_leaf_task(&mut |leaf| {
                if leaf.visible_requested().map_err(ordering_failure)?
                    && !leaf.is_always_on_top_for_ordering()? && !matches!(leaf.windowing_mode_for_launch()?, 2 | 5) {
                    visible_leaves.push(leaf);
                }
                Ok(())
            })?;
        }
        Ok(Some(ExistingRecentsLaunch {
            activity, task, root,
            restore_below: restore_below.map(|task| task as Arc<dyn ActivityTaskTransitionParticipant>),
            hidden_roots, visible_leaves,
        }))
    }

    pub(in crate::window_manager) fn pause_back_tasks_for_resume(&self, resuming: &Arc<ActivityRecord>, user_leaving: bool)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        let mut pausing = false;
        for task in self.leaf_tasks_top_down().map_err(ordering_failure)? {
            let fragments = task.leaf_task_fragments_top_down().map_err(ordering_failure)?;
            if !fragments.iter().any(|fragment| Arc::ptr_eq(fragment, &task)) {
                let top = self.top_running_activity_for_resume()?;
                if task.resumed_activity_for_pause()?.is_some() {
                    let top = top.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let top_fragment = top.task_for_info().map_err(ordering_failure)?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if !Arc::ptr_eq(&top_fragment, &task) {
                        pausing |= task.start_pausing(user_leaving, false, Some(resuming), "pauseBackTasks")?;
                    }
                }
            }
            for fragment in fragments {
                if fragment.resumed_activity_for_pause()?.is_some() && !fragment.can_be_resumed(Some(resuming))? {
                    pausing |= fragment.start_pausing(user_leaving, false, Some(resuming), "pauseBackTasks")?;
                }
            }
        }
        Ok(pausing)
    }
    pub(in crate::window_manager) fn root_for_launch(&self)
        -> Result<Arc<RootWindowContainer>, native_framework::native_handler_runtime::CallbackFailure> {
        self.root.upgrade().ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::NotFound, "TaskDisplayArea Root released")))
    }

    pub(in crate::window_manager) fn display_for_launch(&self)
        -> Result<Arc<DisplayContent>, native_framework::native_handler_runtime::CallbackFailure> {
        self.display.upgrade().ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::NotFound, "TaskDisplayArea DisplayContent released")))
    }

    /// getLaunchRootTask(mode,type,null,null,0)'s matching-definitions path. The real
    /// definitions and Task objects are queried, not inferred absent from Native callers.
    pub(in crate::window_manager) fn launch_root_for_params(&self, mode: i32, activity_type: i32)
        -> Option<Arc<dyn TaskDisplayAreaTask>> {
        self.launch_root_tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().rev().find(|definition| definition.windowing_modes.contains(&mode)
                && definition.activity_types.contains(&activity_type))
            .map(|definition| definition.task.clone())
    }

    pub(in crate::window_manager) fn freeform_child_bounds_for_launch(&self)
        -> Result<Vec<native_framework::native_rect::Rect>, native_framework::native_handler_runtime::CallbackFailure> {
        fn visit(area: &TaskDisplayArea, result: &mut Vec<native_framework::native_rect::Rect>)
            -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
            for child in area.child_snapshot() {
                if let Some(nested) = Arc::clone(&child).as_task_display_area() {
                    visit(&nested, result)?;
                } else if let Some(task) = child.as_task() {
                    if task.windowing_mode_for_launch()? == 5 {
                        result.extend(task.child_bounds_for_launch()?);
                    }
                } else {
                    return Err(native_framework::native_handler_runtime::CallbackFailure::new(
                        std::io::Error::new(std::io::ErrorKind::InvalidData,
                            "TaskDisplayArea freeform traversal reached an unpaired child class")));
                }
            }
            Ok(())
        }
        let mut result = Vec::new();
        visit(self, &mut result)?;
        Ok(result)
    }

    /// WindowContainer.forAllLeafTasks in top-to-bottom order on this area's
    /// actual Task/TDA child hierarchy. Empty leaf Tasks remain in the traversal.
    pub(in crate::window_manager) fn leaf_tasks_top_down(&self) -> Result<Vec<Arc<Task>>, String> {
        let mut result = Vec::new();
        for child in self.child_snapshot().into_iter().rev() {
            if let Some(area) = Arc::clone(&child).as_task_display_area() {
                result.extend(area.leaf_tasks_top_down()?);
            } else if let Some(task) = child.as_task() {
                result.extend(task.leaf_task_fragments_top_down()?);
            } else {
                return Err("TaskDisplayArea leaf traversal reached an unpaired child class".into());
            }
        }
        Ok(result)
    }

    /// WindowContainer.getRootTask(predicate=true), including a nested TDA's
    /// root tasks before moving to the next lower sibling container.
    pub(in crate::window_manager) fn top_root_task_for_ordering(&self) -> Result<Option<Arc<Task>>, CallbackFailure> {
        for child in self.child_snapshot().into_iter().rev() {
            if let Some(area) = Arc::clone(&child).as_task_display_area() {
                if let Some(task) = area.top_root_task_for_ordering()? { return Ok(Some(task)); }
            } else if let Some(task) = child.as_task() {
                return Ok(Some(task));
            } else {
                return Err(ordering_failure("TaskDisplayArea root traversal reached an unpaired child class"));
            }
        }
        Ok(None)
    }

    /// Original preferred root first, otherwise reverse-z traversal of this area's actual
    /// children. No HOME cache or copied task ID stands in for the selected Task.
    pub(in crate::window_manager) fn focused_root_task(&self)
        -> Result<Option<Arc<Task>>, native_framework::native_handler_runtime::CallbackFailure> {
        if let Some(preferred) = self.preferred_top_focusable_root_task.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(Some(preferred));
        }
        for child in self.child_snapshot().into_iter().rev() {
            if let Some(area) = Arc::clone(&child).as_task_display_area() {
                if let Some(task) = area.focused_root_task()? { return Ok(Some(task)); }
                continue;
            }
            let task = child.as_task().ok_or_else(||
                native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::InvalidData,
                        "TaskDisplayArea child is neither Task nor TaskDisplayArea")))?;
            if task.is_focusable_and_visible_for_launch()? { return Ok(Some(task)); }
        }
        Ok(None)
    }

    pub(in crate::window_manager) fn on_child_visible_requested_changed(&self, child: Option<&dyn DisplayAreaObject>)
        -> Result<(), CallbackFailure> {
        let visible = visibility_after_child_change(child, |read| {
            let guard = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = guard.as_ref().ok_or_else(|| ordering_failure("TaskDisplayArea superclass not assigned"))?;
            read(&state.window_container);
            Ok(())
        })?;
        let changed = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| ordering_failure("TaskDisplayArea superclass not assigned"))?
            .window_container.set_visible_requested(visible);
        if changed {
            let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(parent) = parent { parent.on_child_visible_requested_changed(Some(self))?; }
        }
        Ok(())
    }

    /// Original containing area's feature ID, not the default area's constant.
    pub(in crate::window_manager) fn feature_id(&self) -> Result<i32, String> {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|state| state.feature_id)
            .ok_or_else(|| "TaskDisplayArea superclass not assigned".to_owned())
    }

    pub(in crate::window_manager) fn configuration_pair(&self) -> Result<(Configuration, Configuration), String> {
        let guard = self.display_area.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = guard.as_ref().ok_or("TaskDisplayArea superclass not assigned")?;
        Ok((state.configuration(), state.merged_override_configuration()))
    }

    /// TaskDisplayArea.setWindowingMode copies the existing requested override into its
    /// mTempConfiguration, sets both windowing fields, then reenters DisplayArea's real
    /// configuration callback with the actual parent configuration.
    pub(in crate::window_manager) fn set_windowing_mode(&self, mode: i32) -> Result<(), CallbackFailure> {
        use crate::window_manager::root_window_container::configuration_container::update_requested_override_from_fields;
        let requested=ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Requested);
        let temporary=TaskDisplayAreaTemporaryConfigurationFields(self);
        set_to_fields_original(&temporary,&requested)?;
        temporary.with_configuration_fields(&mut|fields|{
            fields.window.windowing_mode=mode;
            fields.window.display_windowing_mode=mode;
        })?;
        update_requested_override_from_fields(self,&temporary,&mut||Ok(true))?;
        let parent=self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let parent=parent.ok_or_else(||ordering_failure("TaskDisplayArea parent is not assigned"))?;
        let parent_full=parent.configuration_source_for_tree(ConfigurationContainerMember::Full)?;
        propagate_area_configuration(&DisplayAreaConfigurationFields::Area(&self.display_area),&parent_full,self as *const Self as usize,
            ||self.parent_for_ordering().map(|parent|parent.configuration_source_for_tree(ConfigurationContainerMember::Merged)).transpose(),Some(self),
            || self.update_display_area_surface_position())
    }

    pub(in crate::window_manager) fn supports_non_resizable_multi_window(&self) -> Result<bool, CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let capabilities = atm.windowing_capabilities()
            .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?;
        if capabilities.dev_enable_non_resizable_multi_window
            || capabilities.supports_non_resizable_multi_window == 1 { return Ok(true); }
        if capabilities.supports_non_resizable_multi_window == -1 { return Ok(false); }
        Ok(self.configuration_pair().map_err(ordering_failure)?.0.smallest_screen_width_dp >= 600)
    }

    pub(in crate::window_manager) fn supports_activity_min_width_height_multi_window(&self,
        min_width: i32, min_height: i32, activity: Option<&crate::window_manager::activity_record::ActivityRecord>)
        -> Result<bool, CallbackFailure> {
        if let Some(activity) = activity {
            let info = activity.info_value();
            let check = native_framework::native_compat_changes_client::is_change_enabled_by_package(
                197_654_537, &info.package_name, info.uid.div_euclid(100_000))
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            if !check { return Ok(true); }
        }
        if min_width <= 0 && min_height <= 0 { return Ok(true); }
        let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let capabilities = atm.windowing_capabilities()
            .map_err(crate::native_activity_task_manager::ActivityTaskManagerError::into_callback_failure)?;
        if capabilities.respects_activity_min_width_height_multi_window == -1 { return Ok(true); }
        if capabilities.respects_activity_min_width_height_multi_window == 0
            && self.configuration_pair().map_err(ordering_failure)?.0.smallest_screen_width_dp >= 600 {
            return Ok(true);
        }
        let configuration = self.configuration_pair().map_err(ordering_failure)?.0;
        if configuration.orientation == 2 {
            let maximum = (capabilities.min_percentage_multi_window_support_width
                * configuration.screen_width_dp as f32 * self.display_for_launch()?.display_metrics_for_input()?.density) as i32;
            Ok(min_width <= maximum)
        } else {
            let maximum = (capabilities.min_percentage_multi_window_support_height
                * configuration.screen_height_dp as f32 * self.display_for_launch()?.display_metrics_for_input()?.density) as i32;
            Ok(min_height <= maximum)
        }
    }

    pub(in crate::window_manager) fn add_task_child(&self, child: Arc<dyn DisplayAreaObject>) -> usize {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("TaskDisplayArea superclass assigned").add_child(child)
    }

    pub(in crate::window_manager) fn child_snapshot(&self) -> Vec<Arc<dyn DisplayAreaObject>> {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("TaskDisplayArea superclass assigned").children().to_vec()
    }

    pub(in crate::window_manager) fn name(&self) -> String {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("TaskDisplayArea superclass assigned").name().to_owned()
    }

    /// Runs DisplayArea<WindowContainer> superclass construction on this final
    /// Arc, then the default constructor's field assignments in source order.
    pub(in crate::window_manager) fn new_default(
        display: &Arc<DisplayContent>,
        service: &Arc<WindowManagerService>,
        root: &Arc<RootWindowContainer>,
        atm: &Arc<ActivityTaskManagerAuthority>,
    ) -> Arc<Self> {
        let area = Arc::new_cyclic(|owner| Self {
            sync_owner: owner.clone(),
            object_hash: std::sync::atomic::AtomicI32::new(0),
            display_area: Mutex::new(None),
            parent: Mutex::new(None),
            surface_control: Mutex::new(None),
            window_context_listeners: Mutex::new(Vec::new()),
            display: Arc::downgrade(display),
            root: Arc::downgrade(root),
            atm: Arc::downgrade(atm),
            background_color: std::sync::atomic::AtomicI32::new(0),
            color_layer_counter: std::sync::atomic::AtomicI32::new(0),
            root_home_task: Mutex::new(None),
            root_pinned_task: Mutex::new(None),
            preferred_top_focusable_root_task: Mutex::new(None),
            launch_adjacent_flag_root_task: Mutex::new(None),
            launch_root_tasks: Mutex::new(Vec::new()),
            created_by_organizer: false,
            can_host_home_task: true,
            removed: std::sync::atomic::AtomicBool::new(false),
            last_leaf_task_to_front_id: Mutex::new(0),
            last_focused_root_task: Mutex::new(None),
            root_task_order_changed_listeners: Mutex::new(Vec::new()),
            temp_configuration: Mutex::new(Configuration::default()),
        });
        let superclass = DisplayAreaState::new(
            &area, service, atm, DisplayAreaType::Any,
            "DefaultTaskDisplayArea", 1, // FEATURE_DEFAULT_TASK_CONTAINER
        );
        *area.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(superclass);
        area
    }

    /// Default display currently takes DisplayWindowSettings' unconditional
    /// default-decors branch; secondary displays retain their unresolved branch.
    pub(in crate::window_manager) fn can_host_home_task(&self) -> Result<bool, String> {
        let display = self.display.upgrade().ok_or("TaskDisplayArea DisplayContent released")?;
        Ok(display.supports_system_decorations()? && self.can_host_home_task)
    }

    pub(in crate::window_manager) fn get_root_home_task(&self) -> Option<Arc<dyn TaskDisplayAreaTask>> {
        self.root_home_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned()
    }

    /// Before Home ActivityRecord creation, the sole root HOME Task has no orientation child.
    /// A second Task or a changed HOME override must enter the full hierarchy traversal.
    pub(in crate::window_manager) fn has_only_initial_empty_home_orientation(&self) -> Result<bool, String> {
        let children = self.child_snapshot();
        let Some(home) = self.get_root_home_task() else { return Ok(false); };
        Ok(children.len() == 1 && home.has_initial_empty_orientation()?)
    }

    /// Original getOrCreateRootHomeTask(ON_TOP): reuse the same cached Task,
    /// otherwise run Builder.validateRootTask before allocating its values.
    pub(in crate::window_manager) fn get_or_create_root_home_task(
        self: &Arc<Self>, service: &Arc<WindowManagerService>,
        atm: &Arc<ActivityTaskManagerAuthority>,
    ) -> Result<Option<Arc<dyn TaskDisplayAreaTask>>, CallbackFailure> {
        self.get_or_create_root_home_task_at(service, atm, i32::MAX)
    }

    pub(in crate::window_manager) fn get_or_create_root_home_task_at(
        self: &Arc<Self>, service: &Arc<WindowManagerService>,
        atm: &Arc<ActivityTaskManagerAuthority>, position: i32,
    ) -> Result<Option<Arc<dyn TaskDisplayAreaTask>>, CallbackFailure> {
        if let Some(home) = self.get_root_home_task() { return Ok(Some(home)); }
        if !self.can_host_home_task().map_err(ordering_failure)? { return Ok(None); }
        let empty = self.child_snapshot().is_empty();
        let capabilities = atm.windowing_capabilities().map_err(CallbackFailure::new)?;
        // WINDOWING_MODE_UNDEFINED is always supported in the original
        // isWindowingModeSupported, independent of the three live capability fields.
        let _ = capabilities;
        if !self.launch_root_tasks.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            return Err(ordering_failure("Task.Builder launch-root selection with registered roots is unfinished"));
        }
        let id = atm.next_root_task_id_for_current_user().map_err(ordering_failure)?;
        let info = native_framework::native_activity_info_config::ActivityInfo::new_for_task_builder();
        let last_time_moved = Task::now_wall_millis();
        let root = self.root.upgrade().ok_or_else(|| ordering_failure("TaskDisplayArea Root released"))?;
        let task = Task::new_root_home(service, &root, atm, id, &info, last_time_moved)
            .map_err(crate::window_manager::task::TaskConstructionFailure::into_callback_failure)?;
        task.set_activity_type_home()?;
        let added = if empty { self.add_root_home_task(Arc::clone(&task), atm) }
            else { self.add_root_task(Arc::clone(&task), atm, position) };
        if let Err(failure) = added {
            task.remove_if_possible_for_finish(&"buildRootHomeTask".encode_utf16().collect::<Vec<_>>())?;
            return Err(failure);
        }
        let home: Arc<dyn TaskDisplayAreaTask> = task;
        Ok(Some(home))
    }

    fn add_root_home_task(self: &Arc<Self>, task: Arc<Task>,
        atm: &Arc<ActivityTaskManagerAuthority>) -> Result<(), CallbackFailure> {
        let home: Arc<dyn TaskDisplayAreaTask> = task.clone();
        {
            let mut cache = self.root_home_task.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if cache.is_some() {
                return Err(ordering_failure("TaskDisplayArea already has a HOME root Task"));
            }
            // addRootTaskReferenceIfNeeded precedes findPosition/super.addChild.
            *cache = Some(home);
        }
        let before = self.child_snapshot();
        if !before.is_empty() {
            return Err(ordering_failure("TaskDisplayArea findPositionForRootTask nonempty branch is unfinished"));
        }
        let child: Arc<dyn DisplayAreaObject> = task.clone();
        self.add_task_child(child);
        let display = self.display.upgrade().ok_or_else(|| ordering_failure("TaskDisplayArea DisplayContent released"))?;
        task.attach_to_default_tda(self, &display)?;
        atm.update_top_resumed_activity_if_needed("addChildTask")?;
        atm.update_sleep_if_needed_locked().map_err(|error| error.into_callback_failure())?;
        // Initial mRootTaskOrderChangedListeners is empty: no ordered-listener
        // callback is registered before this synchronous Home attachment.
        Ok(())
    }

    /// WindowContainer attachment assigns the parent's actual child layers with
    /// its same sync transaction, including existing HOME and organizer roots.
    pub(in crate::window_manager) fn assign_new_root_task_layer(&self,
        _surface: &SurfaceControl) -> Result<(), CallbackFailure> {
        let guard = self.display_area.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = guard.as_ref().ok_or_else(|| ordering_failure("TaskDisplayArea superclass not assigned"))?;
        let reference = state.window_container.sync_transaction_reference();
        drop(guard);
        let mut owner = PendingTransactionLease::new(reference.owner()?).map_err(ordering_failure)?;
        self.assign_child_layers(owner.transaction())
    }

    /// ActivityOptions.launchTaskDisplayArea uses this TDA's existing RemoteToken
    /// Binder; ATMS must not manufacture a token or alias DisplayContent's root.
    pub(in crate::window_manager) fn token_binder(&self) -> SpIBinder {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("TaskDisplayArea superclass assigned")
            .remote_token.as_binder()
    }

    /// The original WindowContainer.fromBinder and caller's TaskDisplayArea cast.
    /// Retains the same live area only after the token's sole original Weak upgrades.
    pub(in crate::window_manager) fn from_remote_token(token: &SpIBinder)
        -> Result<Option<Arc<Self>>, native_framework::native_handler_runtime::CallbackFailure> {
        native_framework::native_window_container_token_client::RemoteToken::
            from_binder::<Self>(token).map_err(|wrong_class| {
                // The explicit local/concrete cast fact, not a transport status or
                // class-name string, selects the genuine ClassCastException producer.
                let message: Vec<u16> = format!("WindowContainer token cast failed: {wrong_class:?}")
                    .to_utf16_vec();
                native_throwable_sdk::class_cast_message(Some(&message))
            })
    }

    /// TaskDisplayArea.getDisplayId dereferences its actual mDisplayContent. Only the
    /// preceding dead-token Weak branch is nullable; a live detached TDA is not display -1.
    pub(in crate::window_manager) fn display_id_for_options(&self)
        -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
        let display = self.display_area.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::NotFound,
                    "TaskDisplayArea superclass not assigned")))?
            .window_container.display_content().map_err(|error|
                native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other, error)))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(display.display_id_for_root())
    }

    pub(in crate::window_manager) fn stable_rect(&self) -> Result<native_framework::native_rect::Rect, String> {
        let bounds = self.configuration_pair()?.0.window.bounds;
        let display = self.display.upgrade().ok_or("TaskDisplayArea original DisplayContent released")?;
        let mut stable = display.stable_rect_for_launch()?;
        // Rect.intersect preserves the receiver unchanged when no intersection exists.
        if stable.left < bounds.right && bounds.left < stable.right
            && stable.top < bounds.bottom && bounds.top < stable.bottom {
            stable.left = stable.left.max(bounds.left);
            stable.top = stable.top.max(bounds.top);
            stable.right = stable.right.min(bounds.right);
            stable.bottom = stable.bottom.min(bounds.bottom);
        }
        Ok(stable)
    }


    fn on_display_changed_to(&self, display: &Arc<DisplayContent>) -> Result<(), CallbackFailure> {
        let (pending, children) = {
            let mut state = self.display_area.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = state.as_mut().ok_or_else(|| ordering_failure("TaskDisplayArea superclass not assigned"))?;
            state.set_display_content(display);
            (state.pending_transaction(), state.children().to_vec())
        };
        display.merge_local_pending_transaction(pending)?;
        for child in children.iter().rev() {
            child.on_display_changed(display)?;
        }
        let count = self.window_context_listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.window_context_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            listener.on_display_changed()?;
        }
        Ok(())
    }

    fn update_organizers_in_tree(&self) -> Result<(), CallbackFailure> {
        let (children, candidate) = {
            let state = self.display_area.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = state.as_ref().ok_or_else(|| ordering_failure("TaskDisplayArea superclass not assigned"))?;
            (state.children().to_vec(), state.organizer_candidate())
        };
        for child in children.iter().rev() { child.update_organizers()?; }
        if let Some((controller, feature)) = candidate {
            if let Some(organizer) = controller.organizer_reference_for_feature(feature) {
                crate::native_activity_task_manager::OrganizedDisplayArea::set_organizer(self, Some(organizer), false)?;
            }
        }
        Ok(())
    }
}

impl crate::native_activity_task_manager::OrganizerTaskDisplayArea for TaskDisplayArea {
    fn create_root_task(self: Arc<Self>, mode: i32, cookie: Option<SpIBinder>, remove: bool)
        -> Result<(), CallbackFailure> {
        let atm = self.atm.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let capabilities = atm.windowing_capabilities().map_err(CallbackFailure::new)?;
        let supported = matches!(mode, 0 | 1) || (capabilities.supports_multi_window
            && (mode != 5 || capabilities.supports_freeform_window_management)
            && (mode != 2 || capabilities.supports_picture_in_picture));
        if !supported {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("Can't create root task for unsupported windowingMode={mode}").to_utf16_vec())));
        }
        // Organizer roots retain original ACTIVITY_TYPE_UNDEFINED; pinned is illegal for it.
        if mode == 2 { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Root task with pinned windowing mode cannot with non-standard activity type."
                .to_utf16_vec()))); }
        if !matches!(mode, 0 | 1 | 6) {
            return Err(ordering_failure("Task.Builder unpaired non-startup organizer windowing mode"));
        }
        let id = atm.next_root_task_id_for_current_user().map_err(ordering_failure)?;
        let info = native_framework::native_activity_info_config::ActivityInfo::new_for_task_builder();
        let moved = Task::now_wall_millis();
        let display = self.display_for_launch()?;
        let service = display.window_manager_for_ordering().map_err(ordering_failure)?;
        let root = self.root_for_launch()?;
        let task = Task::new_empty_builder_task(&service, &root, &atm, id, &info, moved,
            crate::window_manager::task::EmptyTaskBuilderInputs { created_by_organizer: true, defer_task_appear: true,
                remove_with_organizer: remove, launch_cookie: cookie,
                intent: Some(Arc::new(Mutex::new(native_framework::native_intent::ParcelledIntent::default()))) })
            .map_err(crate::window_manager::task::TaskConstructionFailure::into_callback_failure)?;
        self.add_root_task(task.clone(), &atm, i32::MAX)?;
        if mode != 0 { task.set_windowing_mode_on_creation(mode)?; }
        task.set_defer_task_appear_for_drawn(false)
    }
}

impl TaskDisplayArea {
    pub(in crate::window_manager) fn sync_state_for_task_reparent(&self) -> Result<i32, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.sync_state())
    }
    pub(in crate::window_manager) fn transaction_for_task_reparent(&self, local_sync: bool)
        -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        let reference = {
            let state = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = &state.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.window_container;
            if local_sync { ContainerTransactionReference::Local(state.local_sync_transaction()) }
            else { state.sync_transaction_reference() }
        };
        reference.owner()
    }
    pub(in crate::window_manager) fn add_reparented_task_root(self: &Arc<Self>, task: &Arc<Task>, position: i32)
        -> Result<(), CallbackFailure> {
        self.add_root_task_reference_for_organizer(task)?;
        let position = self.position_for_root_task(&self.child_snapshot(), task, position, true)?;
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.insert_child(task.clone(), position);
        task.set_parent(AreaParent::TaskDisplayArea(Arc::downgrade(self)))?;
        self.adjust_tree_weight(task.tree_weight()?)?;
        self.on_child_visible_requested_changed(Some(task.as_ref()))?;
        self.root_for_launch()?.invalidate_task_layers_for_launch()?;
        self.complete_add_child_task(task, &self.atm.upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
    pub(in crate::window_manager) fn add_root_task(self: &Arc<Self>, task: Arc<Task>,
        atm: &Arc<ActivityTaskManagerAuthority>, position: i32) -> Result<(), CallbackFailure> {
        self.add_root_task_reference_for_organizer(&task)?;
        let before = self.child_snapshot();
        let position = self.position_for_root_task(&before, &task, position, true)?;
        let child: Arc<dyn DisplayAreaObject> = task.clone();
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.insert_child(child, position);
        task.attach_to_default_tda(self, &self.display_for_launch()?)?;
        self.complete_add_child_task(&task, atm)
    }
    fn complete_add_child_task(&self, task: &Arc<Task>, atm: &Arc<ActivityTaskManagerAuthority>)
        -> Result<(), CallbackFailure> {
        let preferred = self.preferred_top_focusable_root_task.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(preferred) = preferred {
            if task.is_focusable()? {
                let children = self.child_snapshot();
                let old = children.iter().position(|child| child.clone().as_task()
                    .map_or(false, |old| Arc::ptr_eq(&old, &preferred)));
                let new = children.iter().position(|child| child.clone().as_task()
                    .map_or(false, |old| Arc::ptr_eq(&old, task)));
                if old < new {
                    let retired = self.preferred_top_focusable_root_task.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).take(); drop(retired);
                }
            }
        }
        atm.update_top_resumed_activity_if_needed("addChildTask")?;
        atm.update_sleep_if_needed_locked().map_err(|error| error.into_callback_failure())?;
        self.on_root_task_order_changed(task)
    }
    fn assign_root_task_ordering(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        if !self.has_parent() { return Ok(()); }
        let mut home = Vec::new(); let mut normal = Vec::new(); let mut top = Vec::new();
        let mut index = 0;
        loop {
            let children = self.child_snapshot();
            let Some(child) = children.get(index).cloned() else { break; };
            index += 1; drop(children);
            let kind = if let Some(area) = child.clone().as_task_display_area() {
                area.child_snapshot().last().cloned().and_then(|child| child.as_task())
            } else { child.clone().as_task() };
            if let Some(kind) = kind {
                if kind.is_always_on_top_for_ordering()? { top.push(child); }
                else if kind.activity_type_for_launch() == 2 { home.push(child); }
                else { normal.push(child); }
            } else { normal.push(child); }
        }
        let mut layer: i32 = 0;
        for group in [home, normal, top] {
            let mut boosted = Vec::new();
            for child in group {
                if child.needs_z_boost()? { boosted.push(child); }
                else { child.assign_layer(transaction, layer)?; layer = layer.wrapping_add(1); }
            }
            for child in boosted { child.assign_layer(transaction, layer)?; layer = layer.wrapping_add(1); }
        }
        Ok(())
    }
}

impl crate::native_activity_task_manager::launch_params::LaunchTaskDisplayArea for TaskDisplayArea {
    fn into_wms_display_area(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> { self }
    fn display_id(&self) -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
        self.display_id_for_options()
    }
}

impl MagnificationContainer for TaskDisplayArea {
    fn surface_for_magnification(&self) -> Option<Arc<SurfaceControl>> {
        self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn magnification_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        Ok(self.child_snapshot())
    }
    fn magnification_state(&self)
        -> Result<((i32, i32), Option<Arc<MagnificationSpec>>), CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .window_container.magnification_state())
    }
    fn replace_magnification_spec(&self, specification: Option<Arc<MagnificationSpec>>)
        -> Result<Option<Arc<MagnificationSpec>>, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .window_container.replace_magnification_spec(specification))
    }
}

impl DisplayAreaObject for TaskDisplayArea {
    fn unfreeze_for_child_visibility(&self) -> Result<(), CallbackFailure> {
        unfreeze_for_child_visibility(|read| {
            let mut fields = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            read(&mut fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.window_container);
            Ok(())
        })
    }
    fn assign_child_layers(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        self.assign_root_task_ordering(transaction)?;
        let mut index = 0;
        loop {
            let children = self.child_snapshot();
            let Some(child) = children.get(index).cloned() else { break; };
            index += 1; drop(children);
            child.assign_child_layers(transaction)?;
        }
        Ok(())
    }
    fn handles_orientation_change(&self, orientation: i32) -> Result<bool, CallbackFailure> {
        let policy = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .orientation_policy();
        if policy.should_ignore(orientation)? { return Ok(false); }
        self.parent_for_ordering().map_or(Ok(false), |parent|
            parent.handles_orientation_change(orientation))
    }
    fn local_insets_sources(&self) -> Result<Option<LocalInsetsSources>, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .window_container.local_insets_sources())
    }
    fn orientation_for_parent(&self, candidate: i32) -> Result<i32, CallbackFailure> {
        let orientation = container_orientation(candidate, || Ok(true), |read| {
            let mut state = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            read(&mut state.as_mut().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
                .window_container);
            Ok(())
        })?;
        let policy = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?.orientation_policy();
        let orientation = if policy.should_ignore(orientation)? {
            let old = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
                .window_container.replace_orientation_source(None);
            drop(old);
            SCREEN_ORIENTATION_UNSET
        } else { orientation };
        let display = self.display_for_launch()?;
        if !display.is_orientation_requesting_task_display_area(self) || policy.should_ignore(orientation)? {
            let old = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
                .window_container.replace_orientation_source(None);
            drop(old);
            return reduce_descendant_task_display_area_orientation(self.child_snapshot(), candidate,
                SCREEN_ORIENTATION_UNSET);
        }
        if orientation != SCREEN_ORIENTATION_UNSET && orientation != 3 { return Ok(orientation); }
        Ok(display.display_rotation_for_configuration().map_err(ordering_failure)?.last_orientation())
    }
    fn provides_orientation_for_parent(&self) -> Result<bool, CallbackFailure> { Ok(true) }
    fn last_orientation_source(self: Arc<Self>)
        -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        let source = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .window_container.orientation_source();
        deepest_orientation_source(self, source)
    }
    fn tree_weight(&self) -> Result<i32, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .window_container.tree_weight())
    }
    fn adjust_local_tree_weight(&self, delta: i32) -> Result<(), CallbackFailure> {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .window_container.adjust_tree_weight(delta);
        Ok(())
    }
    fn layer_state(&self) -> Result<ContainerLayerState, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .window_container.layer_state())
    }
    fn commit_layer(&self, layer: i32) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .window_container.commit_layer(layer))
    }
    fn is_self_animating(&self, _flags: i32, types: i32) -> Result<bool, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .window_container.is_surface_animating(types))
    }
    fn animation_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        Ok(self.child_snapshot())
    }
    fn animation_child_at(&self, index: usize)
        -> Result<(Option<Arc<dyn DisplayAreaObject>>, usize), CallbackFailure> {
        Ok(child_at(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayArea superclass assigned").children(), index))
    }
    fn prepare_surfaces(&self) -> Result<(), CallbackFailure> {
        let children = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| ordering_failure("TDA superclass not assigned"))?
            .prepare_surface_children();
        for child in children { child.prepare_surfaces()?; }
        Ok(())
    }
    fn for_all_windows_top_to_bottom(&self,
        callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
            -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
        visit_windows_top_to_bottom(self.child_snapshot(), callback)
    }
    fn parent_for_ordering(&self) -> Option<AreaParent> {
        self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn window_configuration_for_ordering(&self)
        -> Result<native_framework::WindowConfiguration, CallbackFailure> {
        Ok(self.configuration_pair().map_err(ordering_failure)?.0.window)
    }
    fn as_task_display_area(self: Arc<Self>) -> Option<Arc<TaskDisplayArea>> { Some(self) }
    fn is_attached(&self) -> Result<bool, CallbackFailure> {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        parent.map_or(Ok(false), |parent| parent.is_attached())
    }
    fn is_focusable(&self) -> Result<bool, CallbackFailure> {
        // WindowContainer queries its parent before its own mIsFocusable. Retire both
        // storage guards before the recursive parent query.
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(parent) = parent {
            if !parent.is_focusable()? { return Ok(false); }
        }
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|state| state.window_container.local_is_focusable())
            .ok_or_else(|| ordering_failure("TaskDisplayArea superclass not assigned"))
    }
    fn visible_requested(&self) -> Result<bool, String> {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|state| state.window_container.visible_requested)
            .ok_or_else(|| "TaskDisplayArea superclass not assigned".to_owned())
    }
    fn area_name(&self) -> Vec<u16> { self.name().to_utf16_vec() }

    fn area_type(&self) -> Result<DisplayAreaType, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("TaskDisplayArea superclass assigned").area_type())
    }

    fn surface_control(&self) -> Option<Arc<SurfaceControl>> {
        self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned()
    }

    fn pending_transaction(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        let reference = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .pending_transaction_reference();
        reference.owner()
    }

    fn set_surface_control(&self, surface: Arc<SurfaceControl>) {
        *self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(surface);
    }

    fn has_parent(&self) -> bool {
        self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    fn set_parent(&self, parent: AreaParent) -> Result<(), CallbackFailure> {
        *self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(parent);
        Ok(())
    }

    fn on_display_changed(&self, display: &Arc<DisplayContent>) -> Result<(), CallbackFailure> {
        self.on_display_changed_to(display)
    }

    fn update_organizers(&self) -> Result<(), CallbackFailure> {
        self.update_organizers_in_tree()
    }

    fn on_merged_configuration_for_parent(&self)->Result<(),CallbackFailure>{
        let parent=self.parent_for_ordering().map(|parent|parent.configuration_source_for_tree(ConfigurationContainerMember::Merged)).transpose()?;
        merge_area_configuration(&DisplayAreaConfigurationFields::Area(&self.display_area),parent.as_ref())
    }
    fn on_configuration_changed(&self, parent_full:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
        propagate_area_configuration(&DisplayAreaConfigurationFields::Area(&self.display_area),parent_full,self as *const Self as usize,
            ||self.parent_for_ordering().map(|parent|parent.configuration_source_for_tree(ConfigurationContainerMember::Merged)).transpose() ,Some(self),
            || self.update_display_area_surface_position())
    }
}

/// A real feature or leaf-tokens DisplayArea identity selected by
/// HierarchyBuilder.PendingArea.createArea. Both variants run the same
/// DisplayArea superclass on their final Arc; Dimmable and Tokens then retain
/// their own original field initializers. Parent attachment creates the Surface.
#[allow(dead_code)]
pub(in crate::window_manager) struct DisplayAreaNode {
    sync_owner: Weak<Self>,
    object_hash: std::sync::atomic::AtomicI32,
    display_area: Mutex<Option<DisplayAreaState>>,
    subclass: Mutex<Option<DisplayAreaSubclass>>,
    parent: Mutex<Option<AreaParent>>,
    surface_control: Mutex<Option<Arc<SurfaceControl>>>,
    // Original WindowContainer.mListeners, retaining the same listener that is
    // also registered in this container's ConfigurationContainer.mChangeListeners.
    window_context_listeners: Mutex<Vec<Arc<crate::window_manager::window_context_listener_controller::WindowContextListener>>>,
}

enum DisplayAreaSubclass {
    Plain,
    Dimmable(DimmerState),
    Tokens {
        last_keyguard_forced_orientation: i32,
        comparator: WindowTokenLayerComparator,
        orienting_predicate: TokensOrientingWindowPredicate,
    },
}

impl crate::window_manager::window_container_sync::ContainerSync for DisplayAreaNode {
    fn with_sync_container<T>(&self, body: impl FnOnce(&mut WindowContainerState) -> T)
        -> Result<T, CallbackFailure> {
        let mut fields = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let area = fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(body(&mut area.window_container))
    }

    fn sync_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.animation_children()
    }

    fn sync_parent(&self) -> Option<AreaParent> {
        self.parent_for_ordering()
    }

    fn retained_sync_member(&self) -> Result<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncMember>, CallbackFailure> {
        Ok(self.sync_owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
}

impl crate::window_manager::window_container_sync::InheritedContainerSync for DisplayAreaNode {
    fn inherited_sync_identity_hash(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }
    fn inherited_sync_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.object_to_string_for_remote_token()
    }
    fn inherited_sync_visibility(&self) -> Result<bool, CallbackFailure> {
        self.visible_requested().map_err(ordering_failure)
    }
    fn inherited_sync_fills_parent(&self) -> bool { true }
}

impl WindowContainerIdentity for DisplayAreaNode {
    fn object_to_string_for_remote_token(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{}@{}", self.name(), native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash))
            .to_utf16_vec())
    }
}

impl crate::native_activity_task_manager::OrganizedDisplayArea for DisplayAreaNode {
    fn feature_id(&self) -> Result<i32, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.feature_id)
    }
    fn display_id(&self) -> Result<i32, CallbackFailure> {
        let display = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.display_content().map_err(ordering_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(display.display_id_for_root())
    }
    fn organizer(&self) -> Option<native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerReference> {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(|area| area.organizer.clone())
    }
    fn set_organizer(&self, next: Option<native_framework::native_activity_task_manager_framework::display_area_organizer::DisplayAreaOrganizerReference>, skip: bool) -> Result<(), CallbackFailure> {
        set_display_area_organizer(self, &self.display_area, next, skip, || {
            migrate_organized_display_area_surface(self, &self.display_area, false).map(|_| ())
        })
    }
    fn info(&self) -> Result<Arc<native_framework::native_display_area_info::DisplayAreaInfo>, CallbackFailure> {
        let (token, feature, display, configuration) = {
            let fields = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let area = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (area.remote_token.to_window_container_token(), area.feature_id,
                area.window_container.display_content().map_err(ordering_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?, area.configuration())
        };
        let info = native_framework::native_display_area_info::DisplayAreaInfo::new(
            token, display.display_id_for_root(), feature);
        *info.root_display_area_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            display.root_display_area_feature_id()?;
        info.configuration.set_to(&configuration);
        Ok(info)
    }
    fn leash(&self, callsite: &str) -> Result<Arc<SurfaceControl>, CallbackFailure> {
        let surface = self.surface_control().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        SurfaceControl::copy_of(surface.as_ref(), callsite)
    }
    fn trusted(&self) -> Result<bool, CallbackFailure> {
        let display = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.display_content().map_err(ordering_failure)?;
        display.map_or(Ok(false), |display| display.is_trusted().map_err(ordering_failure))
    }
    fn name(&self) -> Vec<u16> { DisplayAreaNode::name(self).to_utf16_vec() }
}

impl crate::native_activity_task_manager::WindowOrganizerDisplayArea for DisplayAreaNode {
    fn organizer_is_attached(&self) -> Result<bool, CallbackFailure> {
        self.is_attached()
    }

    fn organizer_identity_hash(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }

    fn organizer_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.object_to_string_for_remote_token()
    }

    fn organizer_requested_configuration(&self) -> Result<Configuration, CallbackFailure> {
        DisplayAreaConfigurationFields::Area(&self.display_area).read(|area|
            area.window_container.configuration.requested_override().clone())
    }

    fn organizer_request_configuration(
        &self, fields: &dyn ConfigurationFieldAccess,
    ) -> Result<(), CallbackFailure> {
        use crate::window_manager::root_window_container::configuration_container::update_requested_override_from_fields;
        let own = DisplayAreaConfigurationFields::Area(&self.display_area);
        update_requested_override_from_fields(&own, fields, &mut || Ok(true))?;
        let parent = self.parent_for_ordering().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let parent_full = parent.configuration_source_for_tree(ConfigurationContainerMember::Full)?;
        self.on_configuration_changed(&parent_full)
    }

    fn organizer_ensure_activity_configuration(&self) -> Result<(), CallbackFailure> {
        use crate::native_activity_task_manager::WindowOrganizerTask;
        let mut areas = vec![self.child_snapshot().into_iter().rev()];
        while let Some(children) = areas.last_mut() {
            match children.next() {
                Some(child) => {
                    if let Some(task) = child.clone().as_task() {
                        task.organizer_ensure_activity_configuration()?;
                    } else {
                        areas.push(child.animation_children()?.into_iter().rev());
                    }
                }
                None => { areas.pop(); }
            }
        }
        Ok(())
    }
}

impl DisplayAreaNode {
    pub(super) fn has_dimmer(&self) -> bool {
        matches!(self.subclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref(),
            Some(DisplayAreaSubclass::Dimmable(_)))
    }

    pub(super) fn with_dimmer<T>(&self, run: impl FnOnce(&mut DimmerState) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        let mut subclass = self.subclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(DisplayAreaSubclass::Dimmable(dimmer)) = subclass.as_mut() else {
            return Err(ordering_failure("Dimmable DisplayArea missing Dimmer"));
        };
        run(dimmer)
    }

    pub(in crate::window_manager) fn display_for_window_context(&self)
        -> Result<Option<Arc<DisplayContent>>, CallbackFailure> {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.display_content().map_err(ordering_failure)
    }
    pub(in crate::window_manager) fn configuration_reference_for_window_context(&self)
        -> Result<native_framework::native_configuration::ConfigurationReference, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.full_configuration_reference())
    }
    pub(in crate::window_manager) fn register_window_context_listener(&self,
        listener: Arc<crate::window_manager::window_context_listener_controller::WindowContextListener>, dispatch: bool)
        -> Result<(), CallbackFailure> {
        {
            let mut listeners = self.window_context_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if listeners.iter().any(|entry| Arc::ptr_eq(entry, &listener)) { return Ok(()); }
            listeners.push(listener.clone());
        }
        {
            let mut state = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            state.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .window_container.add_configuration_listener(listener.clone());
        }
        if dispatch {
            listener.on_requested_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Resolved));
            listener.on_merged_override_configuration_changed(&ConfigurationContainerMemberFields::new(self,ConfigurationContainerMember::Merged))?;
            listener.on_display_changed()?;
        }
        Ok(())
    }
    pub(in crate::window_manager) fn unregister_window_context_listener(&self,
        listener: &Arc<crate::window_manager::window_context_listener_controller::WindowContextListener>)
        -> Result<(), CallbackFailure> {
        let retired = {
            let mut listeners = self.window_context_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            listeners.iter().position(|entry| Arc::ptr_eq(entry, listener))
                .map(|index| listeners.remove(index))
        };
        let configuration = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.remove_configuration_listener(Arc::as_ptr(listener).cast::<()>());
        drop(retired);
        drop(configuration);
        Ok(())
    }
    pub(in crate::window_manager) fn inherited_sync_group_for_child(&self)
        -> Result<Option<Arc<dyn crate::native_activity_task_manager::ActivityTaskSyncGroup>>, CallbackFailure> {
        let own = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.window_container.own_sync_group();
        if own.is_some() { return Ok(own); }
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        parent.map_or(Ok(None), |parent| parent.inherited_sync_group())
    }
    pub(in crate::window_manager) fn on_descendant_orientation_changed(&self,
        requesting: Option<&Arc<ActivityRecord>>) -> Result<bool, CallbackFailure> {
        let orientation = requesting.map_or(Ok(SCREEN_ORIENTATION_UNSET), |record|
            record.override_orientation_for_parent())?;
        let policy = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?.orientation_policy();
        if policy.should_ignore(orientation)? { return Ok(false); }
        self.parent_for_ordering().map_or(Ok(false), |parent|
            parent.on_descendant_orientation_changed(requesting))
    }
    fn tokens_orientation(&self, candidate: i32) -> Result<i32, CallbackFailure> {
        tokens_orientation(candidate, |read| {
            let mut state = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            read(&mut state.as_mut().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
                .window_container);
            Ok(())
        }, |visitor| visit_windows_top_to_bottom(self.child_snapshot(), visitor), |value| {
            let mut subclass = self.subclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(DisplayAreaSubclass::Tokens { last_keyguard_forced_orientation, .. }) = subclass.as_mut()
                else { return Err(ordering_failure("Tokens orientation receiver is not Tokens")); };
            if let Some(value) = value { *last_keyguard_forced_orientation = value; }
            Ok(*last_keyguard_forced_orientation)
        })
    }
    pub(in crate::window_manager) fn position_child_for_launch(self: &Arc<Self>, child: Arc<dyn DisplayAreaObject>,
        position: i32, including_parents: bool) -> Result<(), CallbackFailure> {
        let adjusted = display_area_child_position(&self.child_snapshot(), &child, position)?;
        let (changed, parent_position, kind, children) = {
            let mut state = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = state.as_mut().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?;
            let (changed, parent_position) = state.window_container.position_child(&child, adjusted)?;
            (changed, parent_position, state.area_type, state.children().to_vec())
        };
        if changed { check_display_area_child_order(kind, &children, &child)?; }
        let parent_position = if Arc::clone(&child).as_task().is_none() {
            if matches!(position, i32::MIN | i32::MAX) { Some(position) } else { None }
        } else { parent_position };
        if including_parents {
            if let (Some(parent), Some(position)) = (self.parent_for_ordering(), parent_position) {
                parent.position_child(self.clone(), position, true)?;
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn on_child_visible_requested_changed(&self, child: Option<&dyn DisplayAreaObject>)
        -> Result<(), CallbackFailure> {
        let visible = visibility_after_child_change(child, |read| {
            let guard = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = guard.as_ref().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?;
            read(&state.window_container);
            Ok(())
        })?;
        let changed = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
            .window_container.set_visible_requested(visible);
        if changed {
            let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(parent) = parent { parent.on_child_visible_requested_changed(Some(self))?; }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn configuration_pair(&self) -> Result<(Configuration, Configuration), String> {
        let guard = self.display_area.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = guard.as_ref().ok_or("DisplayArea superclass not assigned")?;
        Ok((state.configuration(), state.merged_override_configuration()))
    }

    pub(in crate::window_manager) fn add_child(&self, child: Arc<dyn DisplayAreaObject>) -> usize {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("DisplayArea superclass assigned").add_child(child)
    }

    pub(in crate::window_manager) fn sync_state(&self) -> Result<i32, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.sync_state())
    }

    /// Original DisplayArea.Tokens.addChild comparator, followed by the same
    /// WindowContainer parent/weight/visibility/order callbacks and Surface.
    pub(in crate::window_manager) fn add_window_token_child(self: &Arc<Self>,
        token: &Arc<crate::window_manager::window_token::WindowToken>, display: &Arc<DisplayContent>)
        -> Result<(), CallbackFailure> {
        if !matches!(self.subclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref(), Some(DisplayAreaSubclass::Tokens { .. })) {
            return Err(ordering_failure("DisplayArea token receiver is not Tokens"));
        }
        let layer = token.window_layer_from_type()?;
        let mut position = self.child_snapshot().len();
        for index in 0..position {
            let child = self.child_snapshot().get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let child = child.as_non_activity_window_token()
                .ok_or_else(|| ordering_failure("Tokens comparator reached a non-WindowToken child"))?;
            if layer < child.window_layer_from_type()? { position = index; break; }
        }
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.insert_child(token.clone(), position as i32);
        token.set_parent(AreaParent::DisplayArea(Arc::downgrade(self)))?;
        self.adjust_tree_weight(token.tree_weight()?)?;
        self.on_child_visible_requested_changed(Some(token.as_ref()))?;
        let child: Arc<dyn DisplayAreaObject> = token.clone();
        check_display_area_child_order(self.area_type()?, &self.child_snapshot(), &child)?;
        token.on_parent_changed_for_tokens(self, display)
    }

    pub(in crate::window_manager) fn remove_window_token_child(&self,
        token: &Arc<crate::window_manager::window_token::WindowToken>) -> Result<(), CallbackFailure> {
        let removed = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .window_container.remove_child(token.as_ref())
            .ok_or_else(|| ordering_failure("removeChild WindowToken is not a child of Tokens"))?;
        self.adjust_tree_weight(token.tree_weight()?.wrapping_neg())?;
        self.on_child_visible_requested_changed(None)?;
        let child: Arc<dyn DisplayAreaObject> = token.clone();
        check_display_area_child_order(self.area_type()?, &self.child_snapshot(), &child)?;
        token.clear_parent()?;
        drop(removed);
        Ok(())
    }

    pub(in crate::window_manager) fn child_snapshot(&self) -> Vec<Arc<dyn DisplayAreaObject>> {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayArea superclass assigned").children().to_vec()
    }

    pub(in crate::window_manager) fn name(&self) -> String {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayArea superclass assigned").name().to_owned()
    }

    pub(in crate::window_manager) fn new_feature(
        service: &Arc<WindowManagerService>,
        atm: &ActivityTaskManagerAuthority,
        area_type: DisplayAreaType,
        name: &str,
        feature_id: i32,
        dimmable: bool,
    ) -> Arc<Self> {
        let area = Arc::new_cyclic(|owner| Self {
            sync_owner: owner.clone(),
            object_hash: std::sync::atomic::AtomicI32::new(0),
            display_area: Mutex::new(None),
            subclass: Mutex::new(None),
            parent: Mutex::new(None),
            surface_control: Mutex::new(None),
            window_context_listeners: Mutex::new(Vec::new()),
        });
        let superclass = DisplayAreaState::new(&area, service, atm, area_type, name, feature_id);
        *area.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(superclass);
        let subclass = if dimmable {
            DisplayAreaSubclass::Dimmable(DimmerState::default())
        } else {
            DisplayAreaSubclass::Plain
        };
        *area.subclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(subclass);
        area
    }

    pub(in crate::window_manager) fn new_tokens(
        service: &Arc<WindowManagerService>,
        atm: &ActivityTaskManagerAuthority,
        area_type: DisplayAreaType,
        name: &str,
    ) -> Arc<Self> {
        let area = Arc::new_cyclic(|owner| Self {
            sync_owner: owner.clone(),
            object_hash: std::sync::atomic::AtomicI32::new(0),
            display_area: Mutex::new(None),
            subclass: Mutex::new(None),
            parent: Mutex::new(None),
            surface_control: Mutex::new(None),
            window_context_listeners: Mutex::new(Vec::new()),
        });
        let superclass = DisplayAreaState::new(&area, service, atm, area_type, name, 2);
        *area.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(superclass);
        let identity: Arc<dyn WindowContainerIdentity> = area.clone();
        *area.subclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(DisplayAreaSubclass::Tokens {
                last_keyguard_forced_orientation: SCREEN_ORIENTATION_UNSPECIFIED,
                comparator: WindowTokenLayerComparator,
                orienting_predicate: TokensOrientingWindowPredicate {
                    tokens: Arc::downgrade(&identity),
                },
            });
        area
    }

    fn on_display_changed_to(&self, display: &Arc<DisplayContent>) -> Result<(), CallbackFailure> {
        let (pending, children) = {
            let mut state = self.display_area.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = state.as_mut().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?;
            state.set_display_content(display);
            (state.pending_transaction(), state.children().to_vec())
        };
        display.merge_local_pending_transaction(pending)?;
        for child in children.iter().rev() {
            child.on_display_changed(display)?;
        }
        let count = self.window_context_listeners.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in (0..count).rev() {
            let listener = self.window_context_listeners.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            listener.on_display_changed()?;
        }
        Ok(())
    }

    fn update_organizers_in_tree(&self) -> Result<(), CallbackFailure> {
        let (children, candidate) = {
            let state = self.display_area.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = state.as_ref().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?;
            (state.children().to_vec(), state.organizer_candidate())
        };
        for child in children.iter().rev() { child.update_organizers()?; }
        if let Some((controller, feature)) = candidate {
            if let Some(organizer) = controller.organizer_reference_for_feature(feature) {
                crate::native_activity_task_manager::OrganizedDisplayArea::set_organizer(
                    self, Some(organizer), false)?;
            }
        }
        Ok(())
    }
}

impl MagnificationContainer for DisplayAreaNode {
    fn surface_for_magnification(&self) -> Option<Arc<SurfaceControl>> {
        self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn magnification_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        Ok(self.child_snapshot())
    }
    fn magnification_state(&self)
        -> Result<((i32, i32), Option<Arc<MagnificationSpec>>), CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
            .window_container.magnification_state())
    }
    fn replace_magnification_spec(&self, specification: Option<Arc<MagnificationSpec>>)
        -> Result<Option<Arc<MagnificationSpec>>, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
            .window_container.replace_magnification_spec(specification))
    }
}

impl DisplayAreaObject for DisplayAreaNode {
    fn unfreeze_for_child_visibility(&self) -> Result<(), CallbackFailure> {
        unfreeze_for_child_visibility(|read| {
            let mut fields = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            read(&mut fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.window_container);
            Ok(())
        })
    }
    fn handles_orientation_change(&self, orientation: i32) -> Result<bool, CallbackFailure> {
        let policy = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
            .orientation_policy();
        if policy.should_ignore(orientation)? { return Ok(false); }
        self.parent_for_ordering().map_or(Ok(false), |parent|
            parent.handles_orientation_change(orientation))
    }
    fn local_insets_sources(&self) -> Result<Option<LocalInsetsSources>, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
            .window_container.local_insets_sources())
    }
    fn orientation_for_parent(&self, candidate: i32) -> Result<i32, CallbackFailure> {
        let tokens = matches!(&*self.subclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            Some(DisplayAreaSubclass::Tokens { .. }));
        if tokens { return self.tokens_orientation(candidate); }
        let orientation = container_orientation(candidate, || Ok(true), |read| {
            let mut state = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            read(&mut state.as_mut().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
                .window_container);
            Ok(())
        })?;
        let policy = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?.orientation_policy();
        if policy.should_ignore(orientation)? {
            let old = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_mut().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
                .window_container.replace_orientation_source(None);
            drop(old);
            return Ok(SCREEN_ORIENTATION_UNSET);
        }
        Ok(orientation)
    }
    fn provides_orientation_for_parent(&self) -> Result<bool, CallbackFailure> { Ok(true) }
    fn last_orientation_source(self: Arc<Self>)
        -> Result<Option<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        let source = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
            .window_container.orientation_source();
        deepest_orientation_source(self, source)
    }
    fn tree_weight(&self) -> Result<i32, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
            .window_container.tree_weight())
    }
    fn adjust_local_tree_weight(&self, delta: i32) -> Result<(), CallbackFailure> {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
            .window_container.adjust_tree_weight(delta);
        Ok(())
    }
    fn layer_state(&self) -> Result<ContainerLayerState, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
            .window_container.layer_state())
    }
    fn commit_layer(&self, layer: i32) -> Result<Option<Arc<SurfaceControl>>, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
            .window_container.commit_layer(layer))
    }
    fn is_self_animating(&self, _flags: i32, types: i32) -> Result<bool, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
            .window_container.is_surface_animating(types))
    }
    fn animation_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        Ok(self.child_snapshot())
    }
    fn animation_child_at(&self, index: usize)
        -> Result<(Option<Arc<dyn DisplayAreaObject>>, usize), CallbackFailure> {
        Ok(child_at(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayArea superclass assigned").children(), index))
    }
    fn prepare_surfaces(&self) -> Result<(), CallbackFailure> {
        let dim_host = if self.has_dimmer() {
            self.with_dimmer(|dimmer| { dimmer.reset_dim_states(); Ok(()) })?;
            Some(DimHost::Area(self.sync_owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?))
        } else {
            None
        };
        let children = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))?
            .prepare_surface_children();
        for child in children { child.prepare_surfaces()?; }
        dim_host.map_or(Ok(()), |host| host.finish_placement())
    }
    fn for_all_windows_top_to_bottom(&self,
        callback: &mut dyn FnMut(&dyn crate::window_manager::root_window_container::RootWindowState)
            -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
        visit_windows_top_to_bottom(self.child_snapshot(), callback)
    }
    fn parent_for_ordering(&self) -> Option<AreaParent> {
        self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn window_configuration_for_ordering(&self)
        -> Result<native_framework::WindowConfiguration, CallbackFailure> {
        Ok(self.configuration_pair().map_err(ordering_failure)?.0.window)
    }
    fn as_display_area(self: Arc<Self>) -> Option<Arc<DisplayAreaNode>> { Some(self) }
    fn is_attached(&self) -> Result<bool, CallbackFailure> {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        parent.map_or(Ok(false), |parent| parent.is_attached())
    }
    fn is_focusable(&self) -> Result<bool, CallbackFailure> {
        let parent = self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(parent) = parent {
            if !parent.is_focusable()? { return Ok(false); }
        }
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|state| state.window_container.local_is_focusable())
            .ok_or_else(|| ordering_failure("DisplayArea superclass not assigned"))
    }
    fn visible_requested(&self) -> Result<bool, String> {
        self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(|state| state.window_container.visible_requested)
            .ok_or_else(|| "DisplayArea superclass not assigned".to_owned())
    }
    fn area_name(&self) -> Vec<u16> { self.name().to_utf16_vec() }

    fn area_type(&self) -> Result<DisplayAreaType, CallbackFailure> {
        Ok(self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().expect("DisplayArea superclass assigned").area_type())
    }

    fn surface_control(&self) -> Option<Arc<SurfaceControl>> {
        self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned()
    }

    fn pending_transaction(&self) -> Result<Arc<Mutex<Option<Transaction>>>, CallbackFailure> {
        let reference = self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .pending_transaction_reference();
        reference.owner()
    }

    fn set_surface_control(&self, surface: Arc<SurfaceControl>) {
        *self.surface_control.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(surface);
    }

    fn has_parent(&self) -> bool {
        self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
    }

    fn set_parent(&self, parent: AreaParent) -> Result<(), CallbackFailure> {
        *self.parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(parent);
        Ok(())
    }

    fn on_display_changed(&self, display: &Arc<DisplayContent>) -> Result<(), CallbackFailure> {
        self.on_display_changed_to(display)
    }

    fn update_organizers(&self) -> Result<(), CallbackFailure> {
        self.update_organizers_in_tree()
    }

    fn on_merged_configuration_for_parent(&self)->Result<(),CallbackFailure>{
        let parent=self.parent_for_ordering().map(|parent|parent.configuration_source_for_tree(ConfigurationContainerMember::Merged)).transpose()?;
        merge_area_configuration(&DisplayAreaConfigurationFields::Area(&self.display_area),parent.as_ref())
    }
    fn on_configuration_changed(&self, parent_full:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
        propagate_area_configuration(&DisplayAreaConfigurationFields::Area(&self.display_area),parent_full,self as *const Self as usize,
            ||self.parent_for_ordering().map(|parent|parent.configuration_source_for_tree(ConfigurationContainerMember::Merged)).transpose() ,Some(self),
            || update_organized_display_area_surface_position(self, &self.display_area))
    }
}

// Original WindowContainer.dump superclass as used by WindowToken/ActivityRecord.
// This concrete class cannot be its DisplayContent, so the two orientation-source
// lines guarded by `this == mDisplayContent` are unreachable for this superclass.
pub(in crate::window_manager) fn dump_token_container_anr(
    writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16],
    fields:&mut dyn FnMut(&mut dyn FnMut(&mut WindowContainerState))->Result<(),CallbackFailure>)
    ->Result<(),CallbackFailure>{
    let mut animation = None;
    fields(&mut |state| animation = state.animator.for_dump())?;
    dump_window_container_base_anr(writer,prefix,animation,&mut||Ok(()),&mut||{
        let mut sources=None;fields(&mut|state|sources=state.local_insets_sources.clone())?;Ok(sources)
    })
}
// Original WindowContainer.dump shared by its two Native storage shapes. The
// caller retains the live animator members long enough to print them, without
// holding the container field lock across the adapter dump and writer calls.
pub(in crate::window_manager) fn dump_window_container_base_anr(
    writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,prefix:&[u16],animation:Option<SurfaceAnimationDump>,
    orientation:&mut dyn FnMut()->Result<(),CallbackFailure>,
    sources:&mut dyn FnMut()->Result<Option<LocalInsetsSources>,CallbackFailure>)
    ->Result<(),CallbackFailure>{
    if let Some(animation) = animation {
        crate::window_manager::wms_instance::anr_diagnostics::line_prefix_str(writer,prefix,"ContainerAnimator:")?;
        let mut child_prefix = prefix.to_vec();
        child_prefix.extend([32, 32]);
        animation.dump(writer, &child_prefix)?;
    }
    orientation()?;
    if let Some(sources)=sources()?{
        let count=sources.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        if count!=0{
            crate::window_manager::wms_instance::anr_diagnostics::line_prefix_str(writer,prefix,&format!("{count} LocalInsetsSources"))?;
            let mut child_prefix=prefix.to_vec();child_prefix.extend("  ".encode_utf16());
            for index in 0..count{
                let source={sources.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().nth(index).cloned()};
                let source=source.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                let line=unsafe{native_framework::native_insets_source::source_dump_line(source.as_handle(),&child_prefix)};
                crate::window_manager::wms_instance::anr_diagnostics::line(writer,&line)?;
            }
        }
    }Ok(())
}

pub(in crate::window_manager) struct SurfaceAnimationDump {
    pub(in crate::window_manager) leash: Option<Arc<SurfaceControl>>,
    pub(in crate::window_manager) adapter: Arc<dyn SurfaceAnimationAdapter>,
    pub(in crate::window_manager) animation_type: i32,
    pub(in crate::window_manager) start_delayed: bool,
}

impl SurfaceAnimatorState {
    fn for_dump(&self) -> Option<SurfaceAnimationDump> {
        Some(SurfaceAnimationDump {
            leash: self.leash.clone(),
            adapter: self.animation.clone()?,
            animation_type: self.animation_type,
            start_delayed: self.animation_start_delayed,
        })
    }
}

impl SurfaceAnimationDump {
    fn dump(self, writer: &native_framework::native_fast_print_writer::FastPrintWriter<'_>,
        prefix: &[u16]) -> Result<(), CallbackFailure> {
        use crate::window_manager::wms_instance::anr_diagnostics::{line_prefix, line_prefix_str};
        let mut leash = "mLeash=".to_utf16_vec();
        match self.leash {
            Some(leash_surface) => leash.extend(leash_surface.description_utf16()),
            None => leash.extend("null".encode_utf16()),
        }
        let kind = match self.animation_type {
            0 => "none",
            1 => "app_transition",
            2 => "screen_rotation",
            4 => "dimmer",
            8 => "recents_animation",
            16 => "window_animation",
            32 => "insets_animation",
            64 => "token_transform",
            128 => "starting_reveal",
            256 => "predict_back",
            _ => "unknown type:",
        };
        leash.extend(" mAnimationType=".encode_utf16());
        leash.extend(kind.encode_utf16());
        if kind == "unknown type:" {
            leash.extend(self.animation_type.to_string().encode_utf16());
        }
        if self.start_delayed {
            leash.extend(" mAnimationStartDelayed=true".encode_utf16());
        }
        line_prefix(writer, prefix, &leash)?;
        line_prefix_str(writer, prefix, &format!("Animation: {}", self.adapter.description_for_dump()))?;
        let mut child_prefix = prefix.to_vec();
        child_prefix.extend([32, 32]);
        self.adapter.dump(writer, &child_prefix)
    }
}

impl TaskDisplayArea {
    /// Original getFocusedActivity, preserving resumed/app -> pausing/app ->
    /// focusable running fallback over the same root task and Records.
    pub(in crate::window_manager) fn focused_activity(&self)->Result<Option<Arc<ActivityRecord>>,CallbackFailure>{
        let Some(root)=self.focused_root_task()? else{return Ok(None);};
        let mut resumed=root.top_resumed_activity()?;
        if resumed.as_ref().map_or(true,|activity|activity.process_for_launch_power().is_none()){
            resumed=root.top_pausing_activity()?;
            if resumed.as_ref().map_or(true,|activity|activity.process_for_launch_power().is_none()){
                resumed=root.top_running_activity_for_launch(true)?;
            }
        }Ok(resumed)
    }
}


impl crate::window_manager::root_window_container::configuration_container::ConfigurationContainerFieldAccess for TaskDisplayArea {
    fn with_configuration_container_fields(&self,visit:&mut dyn FnMut(&mut ConfigurationContainerState))->Result<(),CallbackFailure>{
        let visited={let mut storage=self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(area)=storage.as_mut(){visit(area.window_container.configuration_container_fields());true}else{false}};
        if visited{Ok(())}else{Err(native_throwable_sdk::null_pointer_failure())}
    }
}
impl crate::window_manager::root_window_container::configuration_container::ConfigurationContainerFieldAccess for DisplayAreaNode {
    fn with_configuration_container_fields(&self,visit:&mut dyn FnMut(&mut ConfigurationContainerState))->Result<(),CallbackFailure>{
        let visited={let mut storage=self.display_area.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(area)=storage.as_mut(){visit(area.window_container.configuration_container_fields());true}else{false}};
        if visited{Ok(())}else{Err(native_throwable_sdk::null_pointer_failure())}
    }
}

impl TaskDisplayArea {
    pub(in crate::window_manager) fn root_pinned_task_for_anr(&self)->Option<Arc<dyn TaskDisplayAreaTask>> {
        self.root_pinned_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub(in crate::window_manager) fn root_task_of_type_for_anr(&self,kind:i32)->Result<Option<Arc<Task>>,CallbackFailure>{
        anr_diagnostics::root_task_of_type_for_anr(self,kind)
    }
}

struct TaskDisplayAreaTemporaryConfigurationFields<'a>(&'a TaskDisplayArea);
impl native_framework::native_configuration::ConfigurationFieldAccess for TaskDisplayAreaTemporaryConfigurationFields<'_>{
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))->Result<(),CallbackFailure>{
        let mut fields=self.0.temp_configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        visit(&mut fields);Ok(())
    }
}

/// Original WindowContainer/Task.forAllTasks(Predicate): child-before-parent,
/// reverse initial counts, live children, and immediate termination on true.
/// The caller holds the original hierarchy monitor when its entry requires it.
pub(in crate::window_manager) fn visit_tasks_until(child:Arc<dyn DisplayAreaObject>,
    callback:&mut dyn FnMut(&Arc<Task>)->Result<bool,CallbackFailure>)->Result<bool,CallbackFailure>{
    let count=child.animation_children()?.len();
    for index in (0..count).rev(){
        let next=child.animation_children()?.get(index).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        if visit_tasks_until(next,callback)?{return Ok(true);}
    }
    match child.as_task(){Some(task)=>callback(&task),None=>Ok(false)}
}
