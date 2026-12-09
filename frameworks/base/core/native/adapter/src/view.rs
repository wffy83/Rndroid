// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AdapterView.java
//   Copyright (C) 2006 The Android Open Source Project

//! android.widget.AdapterView and its AdapterDataSetObserver.
//!
//! This is the superclass of the concrete adapter-backed ViewGroup. It does
//! not own the adapter field or provide a concrete list layout.

use super::{Adapter, AdapterItem, AutofillOptions};
use crate::{
    native_abs_saved_state::SavedState,
    native_accessibility_manager::event::AccessibilityEvent,
    native_accessibility_node_info::AccessibilityNode,
    native_autofill_manager::{AutofillManager, ValueChangedView},
    native_database_observable::DataSetObserver,
    native_spannable::TextLease,
    native_system_clock_client,
    native_view::{
        object_owner::check_ui_owner, ConstructorResources, HierarchyState, QueuedActionRoot,
        QueuedViewAction, View, ViewBinding, ViewContext, ViewGroup, ViewObject, ViewReference,
        ViewWeakBinding,
    },
};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use native_system_resources_client::XmlResourceParser;
use std::sync::{atomic::AtomicI32, Arc, Mutex, MutexGuard, PoisonError, Weak};

pub(super) const INVALID_POSITION: i32 = -1;
pub(super) const INVALID_ROW_ID: i64 = i64::MIN;
const SYNC_MAX_DURATION_MILLIS: i64 = 100;
const FOCUSABLE: i32 = 1;
const FOCUSABLE_AUTO: i32 = 16;
const NOT_FOCUSABLE: i32 = 0;
const VISIBLE: i32 = 0;
const GONE: i32 = 8;
const IMPORTANT_FOR_ACCESSIBILITY_AUTO: i32 = 0;
const IMPORTANT_FOR_ACCESSIBILITY_YES: i32 = 1;
const TYPE_VIEW_CLICKED: i32 = 1;
const TYPE_VIEW_SELECTED: i32 = 4;
const SOUND_EFFECT_CLICK: i32 = 0;
const VIEW_NO_ID: i64 = -1;

type Result<T> = std::result::Result<T, CallbackFailure>;

/// The original abstract methods and the overridable parts used by the base.
pub(super) trait AdapterViewOwner: ViewObject + 'static {
    type Adapter: Adapter + ?Sized;

    fn adapter_view(&self) -> &AdapterView;
    fn adapter(&self) -> Result<Option<Arc<Self::Adapter>>>;
    fn set_adapter(&self, adapter: Option<Arc<Self::Adapter>>) -> Result<()>;
    fn selected_view(&self) -> Result<Option<ViewReference>>;
    fn set_selection(&self, position: i32) -> Result<()>;

    fn is_in_filter_mode(&self) -> bool {
        false
    }

    /// AbsListView observes the same dataset event after the AdapterView base.
    fn on_adapter_data_changed(&self) -> Result<()> {
        Ok(())
    }

    fn look_for_selectable_position(&self, position: i32, _look_down: bool) -> Result<i32> {
        Ok(position)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum SyncMode {
    SelectedPosition,
    FirstPosition,
}

pub(super) struct State {
    pub(super) first_position: i32,
    pub(super) specific_top: i32,
    pub(super) sync_position: i32,
    pub(super) sync_row_id: i64,
    pub(super) sync_height: i64,
    pub(super) need_sync: bool,
    pub(super) sync_mode: SyncMode,
    pub(super) in_layout: bool,
    pub(super) block_layout_requests: bool,
    pub(super) data_changed: bool,
    pub(super) next_selected_position: i32,
    pub(super) next_selected_row_id: i64,
    pub(super) selected_position: i32,
    pub(super) selected_row_id: i64,
    pub(super) item_count: i32,
    pub(super) old_item_count: i32,
    layout_height: i32,
    pub(super) old_selected_position: i32,
    pub(super) old_selected_row_id: i64,
    desired_focusable: i32,
    desired_focusable_in_touch_mode: bool,
    pending_selection_notifier: bool,
}

impl State {
    fn new(desired_focusable: i32) -> Self {
        Self {
            first_position: 0,
            specific_top: 0,
            sync_position: 0,
            sync_row_id: INVALID_ROW_ID,
            sync_height: 0,
            need_sync: false,
            sync_mode: SyncMode::SelectedPosition,
            in_layout: false,
            block_layout_requests: false,
            data_changed: false,
            next_selected_position: INVALID_POSITION,
            next_selected_row_id: INVALID_ROW_ID,
            selected_position: INVALID_POSITION,
            selected_row_id: INVALID_ROW_ID,
            item_count: 0,
            old_item_count: 0,
            layout_height: 0,
            old_selected_position: INVALID_POSITION,
            old_selected_row_id: INVALID_ROW_ID,
            desired_focusable,
            desired_focusable_in_touch_mode: false,
            pending_selection_notifier: false,
        }
    }

    pub(super) fn clear_selection(&mut self) {
        self.selected_position = INVALID_POSITION;
        self.selected_row_id = INVALID_ROW_ID;
        self.next_selected_position = INVALID_POSITION;
        self.next_selected_row_id = INVALID_ROW_ID;
        self.need_sync = false;
    }

    pub(super) fn clear_old_selection(&mut self) {
        self.old_selected_position = INVALID_POSITION;
        self.old_selected_row_id = INVALID_ROW_ID;
    }
}

pub(crate) trait ItemClickListener: Send + Sync {
    fn on_item_click(&self, parent: &ViewReference, child: Option<&ViewReference>, position: i32, id: i64)
        -> Result<()>;

    fn identity(&self) -> Result<usize> {
        Ok((self as *const Self).cast::<()>() as usize)
    }
}

impl<F> ItemClickListener for F
where F: Fn(&ViewReference, Option<&ViewReference>, i32, i64) -> Result<()> + Send + Sync,
{
    fn on_item_click(&self, parent: &ViewReference, child: Option<&ViewReference>, position: i32, id: i64)
        -> Result<()> {
        self(parent, child, position, id)
    }
}

pub(super) trait ItemLongClickListener: Send + Sync {
    fn on_item_long_click(&self, parent: &ViewReference, child: Option<&ViewReference>, position: i32, id: i64)
        -> Result<bool>;

    fn identity(&self) -> Result<usize> {
        Ok((self as *const Self).cast::<()>() as usize)
    }
}

pub(crate) trait ItemSelectedListener: Send + Sync {
    fn on_item_selected(
        &self,
        parent: &ViewReference,
        child: Option<&ViewReference>,
        position: i32,
        id: i64,
    ) -> Result<()>;
    fn on_nothing_selected(&self, parent: &ViewReference) -> Result<()>;

    fn identity(&self) -> Result<usize> {
        Ok((self as *const Self).cast::<()>() as usize)
    }
}

#[derive(Clone)]
pub(super) enum AssociatedView {
    Member(ViewBinding),
    AncestorOrSelf(ViewWeakBinding),
}

impl AssociatedView {
    pub(super) fn binding(&self) -> Option<ViewBinding> {
        match self {
            Self::Member(view) => Some(view.clone()),
            Self::AncestorOrSelf(view) => view.binding(),
        }
    }
}

#[derive(Default)]
struct ItemListeners {
    click: Option<Arc<dyn ItemClickListener>>,
    long_click: Option<Arc<dyn ItemLongClickListener>>,
    selected: Option<Arc<dyn ItemSelectedListener>>,
}

/// Fields belong to the original ViewGroup allocation and its actual Looper.
/// The short Rust data loans end before any virtual method or callback.
pub(super) struct AdapterView {
    /// ViewGroup / owned / real superclass and hierarchy / final widget drop.
    group: Arc<ViewGroup>,
    state: Mutex<State>,
    /// Empty view / member (ancestor or self is weak) / visibility / replace or drop.
    empty_view: Mutex<Option<AssociatedView>>,
    /// Original listeners / members / item callbacks / replace or drop.
    listeners: Mutex<ItemListeners>,
    /// Cached original Runnable / member / pending selection / final widget drop.
    selection_notifier: Mutex<Option<Arc<dyn QueuedViewAction>>>,
}

pub(super) fn is_ancestor_or_self(host: &Arc<View>, candidate: &Arc<View>) -> Result<bool> {
    let mut current = host.clone();
    loop {
        if Arc::ptr_eq(candidate, &current) {
            return Ok(true);
        }
        let Some(parent) = current
            .parent()?
            .and_then(|parent| parent.inherited_group())
        else {
            return Ok(false);
        };
        current = parent.view().clone();
    }
}

impl AdapterView {
    /// Original four-argument superclass constructor. The concrete owner binds
    /// its allocation to this same View before returning it to callers.
    pub(super) unsafe fn new(
        context: Arc<dyn ViewContext>,
        name: &[u16],
        ids: &ConstructorResources,
        attributes: Option<&mut XmlResourceParser>,
        source_layout_id: u32,
        style: [u32; 2],
    ) -> Result<Self> {
        let group = ViewGroup::new_styled_with_style(
            context,
            name,
            ids,
            attributes,
            source_layout_id,
            style,
        )?;
        let view = group.view();
        make_important_for_accessibility(view)?;
        let desired_focusable = view.focusable();
        if desired_focusable == FOCUSABLE_AUTO {
            view.set_focusable(NOT_FOCUSABLE)?;
        }
        Ok(Self {
            group,
            state: Mutex::new(State::new(desired_focusable)),
            empty_view: Mutex::new(None),
            listeners: Mutex::new(ItemListeners::default()),
            selection_notifier: Mutex::new(None),
        })
    }

    pub(super) fn group(&self) -> &Arc<ViewGroup> {
        &self.group
    }
    pub(super) fn view(&self) -> &Arc<View> {
        self.group.view()
    }

    /// Only scalar fields may be inspected or changed under this loan.
    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    pub(super) fn on_layout(&self) {
        self.state().layout_height = self.view().height();
    }

    pub(super) fn set_on_item_click_listener(&self, listener: Option<Arc<dyn ItemClickListener>>) {
        let retired = std::mem::replace(&mut lock(&self.listeners).click, listener);
        drop(retired);
    }

    pub(super) fn on_item_click_listener(&self) -> Option<Arc<dyn ItemClickListener>> {
        lock(&self.listeners).click.clone()
    }

    pub(super) unsafe fn set_on_item_long_click_listener(
        &self,
        listener: Option<Arc<dyn ItemLongClickListener>>,
    ) -> Result<()> {
        check_ui_owner(self.view())?;
        if !self.view().is_long_clickable() {
            self.view().set_long_clickable(true)?;
        }
        let retired = std::mem::replace(&mut lock(&self.listeners).long_click, listener);
        drop(retired);
        Ok(())
    }

    pub(super) fn on_item_long_click_listener(&self) -> Option<Arc<dyn ItemLongClickListener>> {
        lock(&self.listeners).long_click.clone()
    }

    pub(super) fn set_on_item_selected_listener(
        &self,
        listener: Option<Arc<dyn ItemSelectedListener>>,
    ) {
        let retired = std::mem::replace(&mut lock(&self.listeners).selected, listener);
        drop(retired);
    }

    pub(super) fn on_item_selected_listener(&self) -> Option<Arc<dyn ItemSelectedListener>> {
        lock(&self.listeners).selected.clone()
    }

    pub(super) unsafe fn perform_item_click(
        &self,
        child: Option<&ViewReference>,
        position: i32,
        id: i64,
    ) -> Result<bool> {
        check_ui_owner(self.view())?;
        let has_listener = lock(&self.listeners).click.is_some();
        let called = if has_listener {
            self.view().play_sound_effect(SOUND_EFFECT_CLICK)?;
            let listener = self
                .on_item_click_listener()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            listener.on_item_click(&self.view().reference()?, child, position, id)?;
            true
        } else {
            false
        };
        if let Some(child) = child {
            child
                .allocation()?
                .send_accessibility_event(TYPE_VIEW_CLICKED)?;
        }
        Ok(called)
    }

    pub(super) fn selected_item_position(&self) -> i32 {
        self.state().next_selected_position
    }
    pub(super) fn selected_item_id(&self) -> i64 {
        self.state().next_selected_row_id
    }
    pub(super) fn count(&self) -> i32 {
        self.state().item_count
    }
    pub(super) fn first_visible_position(&self) -> i32 {
        self.state().first_position
    }

    pub(super) fn last_visible_position(&self) -> i32 {
        self.first_visible_position()
            .wrapping_add(self.group.child_count() as i32)
            .wrapping_sub(1)
    }

    pub(super) fn selected_item<O: AdapterViewOwner>(&self, owner: &O) -> Result<Option<AdapterItem>> {
        let adapter = owner.adapter()?;
        let selection = self.selected_item_position();
        if let Some(adapter) = adapter {
            if adapter.count()? > 0 && selection >= 0 {
                return adapter.item(selection);
            }
        }
        Ok(None)
    }

    pub(super) fn item_at_position<O: AdapterViewOwner>(
        &self,
        owner: &O,
        position: i32,
    ) -> Result<Option<AdapterItem>> {
        match owner.adapter()? {
            Some(adapter) if position >= 0 => adapter.item(position),
            _ => Ok(None),
        }
    }

    pub(super) fn item_id_at_position<O: AdapterViewOwner>(
        &self,
        owner: &O,
        position: i32,
    ) -> Result<i64> {
        match owner.adapter()? {
            Some(adapter) if position >= 0 => adapter.item_id(position),
            _ => Ok(INVALID_ROW_ID),
        }
    }

    pub(super) fn position_for_view(&self, view: Option<&ViewReference>) -> Result<i32> {
        let view = view.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut item = view.view().clone();
        while let Some(parent) = item.parent()? {
            let Some(parent) = parent.inherited_group() else {
                return Ok(INVALID_POSITION);
            };
            if Arc::ptr_eq(parent.view(), self.view()) {
                break;
            }
            item = parent.view().clone();
        }
        for index in 0..self.group.child_count() {
            if self.group.with_child_at(index, |child| {
                Ok(child.is_some_and(|child| Arc::ptr_eq(&child.inherited_view(), &item)))
            })? {
                return Ok(self.first_visible_position().wrapping_add(index as i32));
            }
        }
        Ok(INVALID_POSITION)
    }

    pub(super) unsafe fn set_empty_view<O: AdapterViewOwner>(
        &self,
        owner: &O,
        empty_view: Option<&ViewReference>,
    ) -> Result<()> {
        let stored = empty_view.map(|view| self.associate_view(view)).transpose()?;
        let retired = std::mem::replace(&mut *lock(&self.empty_view), stored);
        drop(retired);
        if let Some(empty_view) = empty_view {
            make_important_for_accessibility(empty_view.view())?;
        }
        let empty = match owner.adapter()? {
            Some(adapter) => adapter.is_empty()?,
            None => true,
        };
        self.update_empty_status(owner, empty)
    }

    pub(super) fn associate_view(&self, view: &ViewReference) -> Result<AssociatedView> {
        let binding = ViewBinding::from_allocation(&view.allocation()?);
        if is_ancestor_or_self(self.view(), view.view())? {
            Ok(AssociatedView::AncestorOrSelf(binding.weak_binding()))
        } else {
            Ok(AssociatedView::Member(binding))
        }
    }

    pub(super) fn empty_view(&self) -> Result<Option<ViewReference>> {
        let binding = lock(&self.empty_view).as_ref().and_then(AssociatedView::binding);
        binding.map(|binding| binding.rooted()).transpose()
    }

    pub(super) unsafe fn set_focusable<O: AdapterViewOwner>(
        &self,
        owner: &O,
        focusable: i32,
    ) -> Result<()> {
        let empty = self.adapter_has_no_items(owner)?;
        {
            let mut state = self.state();
            state.desired_focusable = focusable;
            if focusable & (FOCUSABLE_AUTO | FOCUSABLE) == 0 {
                state.desired_focusable_in_touch_mode = false;
            }
        }
        self.view()
            .set_focusable(if !empty || owner.is_in_filter_mode() {
                focusable
            } else {
                NOT_FOCUSABLE
            })
    }

    pub(super) unsafe fn set_focusable_in_touch_mode<O: AdapterViewOwner>(
        &self,
        owner: &O,
        enabled: bool,
    ) -> Result<()> {
        let empty = self.adapter_has_no_items(owner)?;
        {
            let mut state = self.state();
            state.desired_focusable_in_touch_mode = enabled;
            if enabled {
                state.desired_focusable = FOCUSABLE;
            }
        }
        self.view()
            .set_focusable_in_touch_mode(enabled && (!empty || owner.is_in_filter_mode()))
    }

    pub(super) unsafe fn check_focus<O: AdapterViewOwner>(&self, owner: &O) -> Result<()> {
        let adapter = owner.adapter()?;
        let empty = match &adapter {
            Some(adapter) => adapter.count()? == 0,
            None => true,
        };
        let focusable = !empty || owner.is_in_filter_mode();
        let in_touch_mode = self.state().desired_focusable_in_touch_mode;
        self.view()
            .set_focusable_in_touch_mode(focusable && in_touch_mode)?;
        let desired = self.state().desired_focusable;
        self.view()
            .set_focusable(if focusable { desired } else { NOT_FOCUSABLE })?;
        if lock(&self.empty_view).is_some() {
            let empty = match &adapter {
                Some(adapter) => adapter.is_empty()?,
                None => true,
            };
            self.update_empty_status(owner, empty)?;
        }
        Ok(())
    }

    fn adapter_has_no_items<O: AdapterViewOwner>(&self, owner: &O) -> Result<bool> {
        match owner.adapter()? {
            Some(adapter) => Ok(adapter.count()? == 0),
            None => Ok(true),
        }
    }

    unsafe fn update_empty_status<O: AdapterViewOwner>(
        &self,
        owner: &O,
        empty: bool,
    ) -> Result<()> {
        if empty && !owner.is_in_filter_mode() {
            if let Some(empty_view) = self.empty_view()? {
                empty_view.view().set_visibility(VISIBLE)?;
                self.view().set_visibility(GONE)?;
            } else {
                self.view().set_visibility(VISIBLE)?;
            }
            if self.state().data_changed {
                let [left, top, right, bottom] = self.view().bounds();
                owner.on_layout(false, left, top, right, bottom)?;
            }
        } else {
            if let Some(empty_view) = self.empty_view()? {
                empty_view.view().set_visibility(GONE)?;
            }
            self.view().set_visibility(VISIBLE)?;
        }
        Ok(())
    }

    /// AdapterView freezes the same view and skips its adapter-owned children.
    pub(super) unsafe fn dispatch_save_instance_state(
        &self,
        owner: &dyn ViewObject,
        container: Option<&HierarchyState>,
    ) -> Result<()> {
        self.view()
            .dispatch_save_instance_state_super(owner, container)
    }

    /// AdapterView thaws the same view and skips its adapter-owned children.
    pub(super) unsafe fn dispatch_restore_instance_state(
        &self,
        owner: &dyn ViewObject,
        container: Option<&HierarchyState>,
    ) -> Result<()> {
        self.view()
            .dispatch_restore_instance_state_super(owner, container)
    }

    pub(super) fn on_detached_from_window(&self) -> Result<()> {
        self.group.on_detached_from_window_super();
        let notifier = lock(&self.selection_notifier).clone();
        if let Some(notifier) = notifier {
            self.view()
                .reference()?
                .remove_queued_action(notifier.as_ref())?;
        }
        Ok(())
    }

    pub(super) unsafe fn check_selection_changed<O: AdapterViewOwner>(
        &self,
        owner: &Arc<O>,
    ) -> Result<()> {
        let changed = {
            let state = self.state();
            state.selected_position != state.old_selected_position
                || state.selected_row_id != state.old_selected_row_id
        };
        if changed {
            self.selection_changed(owner)?;
            let mut state = self.state();
            state.old_selected_position = state.selected_position;
            state.old_selected_row_id = state.selected_row_id;
        }
        if self.state().pending_selection_notifier {
            self.run_selection_notifier(owner)?;
        }
        Ok(())
    }

    unsafe fn selection_changed<O: AdapterViewOwner>(&self, owner: &Arc<O>) -> Result<()> {
        self.state().pending_selection_notifier = false;
        let has_listener = lock(&self.listeners).selected.is_some();
        if has_listener || self.accessibility_enabled()? {
            let defer = {
                let state = self.state();
                state.in_layout || state.block_layout_requests
            };
            if defer {
                let (notifier, existed) = {
                    let mut slot = lock(&self.selection_notifier);
                    let existed = slot.is_some();
                    let action = slot
                        .get_or_insert_with(|| SelectionAction::new(owner, ActionKind::Notify))
                        .clone();
                    (action, existed)
                };
                let view = self.view().reference()?;
                if existed {
                    view.remove_queued_action(notifier.as_ref())?;
                }
                view.post_queued_action(notifier, 0)?;
            } else {
                self.dispatch_on_item_selected(owner)?;
            }
        }
        let context = self
            .view()
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(manager) = context.autofill_manager()? {
            AutofillManager::from_reference(&manager).notify_value_changed(self)?;
        }
        Ok(())
    }

    unsafe fn run_selection_notifier<O: AdapterViewOwner>(&self, owner: &Arc<O>) -> Result<()> {
        self.state().pending_selection_notifier = false;
        let data_changed = self.state().data_changed;
        if data_changed
            && self
                .view()
                .view_root()?
                .is_some_and(|root| root.is_layout_requested())
        {
            if owner.adapter()?.is_some() {
                self.state().pending_selection_notifier = true;
            }
            return Ok(());
        }
        self.dispatch_on_item_selected(owner)
    }

    unsafe fn dispatch_on_item_selected<O: AdapterViewOwner>(&self, owner: &Arc<O>) -> Result<()> {
        let has_listener = lock(&self.listeners).selected.is_some();
        if has_listener {
            let position = self.selected_item_position();
            if position >= 0 {
                let child = owner.selected_view()?;
                let listener = self
                    .on_item_selected_listener()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let parent = self.view().reference()?;
                let id = required_adapter(owner.as_ref())?.item_id(position)?;
                listener.on_item_selected(&parent, child.as_ref(), position, id)?;
            } else {
                let listener = self
                    .on_item_selected_listener()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                listener.on_nothing_selected(&self.view().reference()?)?;
            }
        }
        if self.accessibility_enabled()? && self.selected_item_position() >= 0 {
            self.view()
                .reference()?
                .post_queued_action(SelectionAction::new(owner, ActionKind::Accessibility), 0)?;
        }
        Ok(())
    }

    unsafe fn accessibility_enabled(&self) -> Result<bool> {
        self.view()
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .accessibility_enabled()
    }

    fn is_scrollable_for_accessibility<O: AdapterViewOwner>(
        &self,
        owner: &O,
    ) -> Result<bool> {
        let Some(adapter) = owner.adapter()? else {
            return Ok(false);
        };
        let count = adapter.count()?;
        Ok(count > 0
            && (self.first_visible_position() > 0 || self.last_visible_position() < count - 1))
    }

    pub(super) unsafe fn initialize_accessibility_node<O: AdapterViewOwner>(
        &self, owner: &O, node: &mut AccessibilityNode,
    ) -> Result<()> {
        unsafe { self.view().initialize_accessibility_node_super(owner, node)?; }
        node.set_property(AccessibilityNode::SCROLLABLE, self.is_scrollable_for_accessibility(owner)?);
        if let Some(selected) = owner.selected_view()? {
            node.set_property(AccessibilityNode::ENABLED, selected.view().is_enabled());
        }
        Ok(())
    }

    pub(super) unsafe fn initialize_accessibility_event<O: AdapterViewOwner>(
        &self, owner: &O, event: &mut AccessibilityEvent,
    ) -> Result<()> {
        unsafe { self.view().initialize_accessibility_event_super(owner, event)?; }
        event.record.set_scrollable(self.is_scrollable_for_accessibility(owner)?);
        if let Some(selected) = owner.selected_view()? {
            event.record.set_enabled(selected.view().is_enabled());
        }
        event.record.current_item_index = self.selected_item_position();
        event.record.from_index = self.first_visible_position();
        event.record.to_index = self.last_visible_position();
        event.record.item_count = self.count();
        Ok(())
    }

    pub(super) unsafe fn dispatch_populate_accessibility_event<O: AdapterViewOwner>(
        &self, owner: &O, event: &mut AccessibilityEvent,
    ) -> Result<bool> {
        let Some(selected) = owner.selected_view()?.filter(|view| view.view().visibility() == VISIBLE) else {
            return Ok(false);
        };
        unsafe { selected.allocation()?.dispatch_populate_accessibility_event(event) }
    }

    pub(super) unsafe fn augment_accessibility_event<O: AdapterViewOwner>(
        &self, owner: &O, child: &ViewReference, event: &mut AccessibilityEvent,
    ) -> Result<bool> {
        let mut parent = AccessibilityEvent::default();
        unsafe {
            owner.initialize_accessibility_event(&mut parent)?;
            child.allocation()?.dispatch_populate_accessibility_event(&mut parent)?;
        }
        event.append_record(parent.record)?;
        Ok(true)
    }

    pub(super) fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.AdapterView")
    }

    pub(super) fn can_animate(&self) -> bool {
        self.group.can_animate_super() && self.count() > 0
    }

    pub(super) fn autofill_options<O: AdapterViewOwner>(
        &self,
        owner: &O,
    ) -> Result<Option<AutofillOptions>> {
        match owner.adapter()? {
            Some(adapter) => adapter.autofill_options(),
            None => Ok(None),
        }
    }

    pub(super) unsafe fn handle_data_changed<O: AdapterViewOwner>(
        &self,
        owner: &Arc<O>,
    ) -> Result<()> {
        let count = self.count();
        let mut found = false;
        if count > 0 {
            let need_sync = std::mem::take(&mut self.state().need_sync);
            if need_sync {
                let position = self.find_sync_position(owner.as_ref())?;
                if position >= 0 && owner.look_for_selectable_position(position, true)? == position
                {
                    self.set_next_selected_position_int(owner.as_ref(), position)?;
                    found = true;
                }
            }
            if !found {
                let position = self.selected_item_position().clamp(0, count - 1);
                let mut selectable = owner.look_for_selectable_position(position, true)?;
                if selectable < 0 {
                    selectable = owner.look_for_selectable_position(position, false)?;
                }
                if selectable >= 0 {
                    self.set_next_selected_position_int(owner.as_ref(), selectable)?;
                    self.check_selection_changed(owner)?;
                    found = true;
                }
            }
        }
        if !found {
            self.state().clear_selection();
            self.check_selection_changed(owner)?;
        }
        self.view().notify_subtree_accessibility_state_changed()
    }

    pub(super) fn find_sync_position<O: AdapterViewOwner>(&self, owner: &O) -> Result<i32> {
        let (count, row_id, seed) = {
            let state = self.state();
            (state.item_count, state.sync_row_id, state.sync_position)
        };
        if count == 0 || row_id == INVALID_ROW_ID {
            return Ok(INVALID_POSITION);
        }
        let mut seed = seed.max(0).min(count.wrapping_sub(1));
        let deadline =
            native_system_clock_client::uptime_millis().wrapping_add(SYNC_MAX_DURATION_MILLIS);
        let mut first = seed;
        let mut last = seed;
        let mut next_down = false;
        let Some(adapter) = owner.adapter()? else {
            return Ok(INVALID_POSITION);
        };
        while native_system_clock_client::uptime_millis() <= deadline {
            if adapter.item_id(seed)? == row_id {
                return Ok(seed);
            }
            let hit_first = first == 0;
            let hit_last = last == count.wrapping_sub(1);
            if hit_first && hit_last {
                break;
            }
            if hit_first || (next_down && !hit_last) {
                last = last.wrapping_add(1);
                seed = last;
                next_down = false;
            } else {
                first = first.wrapping_sub(1);
                seed = first;
                next_down = true;
            }
        }
        Ok(INVALID_POSITION)
    }

    pub(super) fn set_selected_position_int<O: AdapterViewOwner>(
        &self,
        owner: &O,
        position: i32,
    ) -> Result<()> {
        self.state().selected_position = position;
        let id = self.item_id_at_position(owner, position)?;
        self.state().selected_row_id = id;
        Ok(())
    }

    pub(super) fn set_next_selected_position_int<O: AdapterViewOwner>(
        &self,
        owner: &O,
        position: i32,
    ) -> Result<()> {
        self.state().next_selected_position = position;
        let id = self.item_id_at_position(owner, position)?;
        let mut state = self.state();
        state.next_selected_row_id = id;
        if state.need_sync && state.sync_mode == SyncMode::SelectedPosition && position >= 0 {
            state.sync_position = position;
            state.sync_row_id = state.next_selected_row_id;
        }
        Ok(())
    }

    pub(super) fn remember_sync_state<O: AdapterViewOwner>(&self, owner: &O) -> Result<()> {
        if self.group.child_count() == 0 {
            return Ok(());
        }
        let (selected, first) = {
            let mut state = self.state();
            state.need_sync = true;
            state.sync_height = i64::from(state.layout_height);
            (state.selected_position, state.first_position)
        };
        if selected >= 0 {
            let top = self.sync_view(selected.wrapping_sub(first))?.map(|child| child.bounds()[1]);
            let mut state = self.state();
            state.sync_row_id = state.next_selected_row_id;
            state.sync_position = state.next_selected_position;
            if let Some(top) = top {
                state.specific_top = top;
            }
            state.sync_mode = SyncMode::SelectedPosition;
        } else {
            let first_child = self.sync_view(0)?;
            let adapter = owner.adapter()?;
            let first = self.first_visible_position();
            let row_id = if first >= 0 {
                let adapter = adapter.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if first < adapter.count()? {
                    adapter.item_id(self.first_visible_position())?
                } else {
                    VIEW_NO_ID
                }
            } else {
                VIEW_NO_ID
            };
            let top = first_child.map(|child| child.bounds()[1]);
            let mut state = self.state();
            state.sync_row_id = row_id;
            state.sync_position = state.first_position;
            if let Some(top) = top {
                state.specific_top = top;
            }
            state.sync_mode = SyncMode::FirstPosition;
        }
        Ok(())
    }

    fn sync_view(&self, index: i32) -> Result<Option<Arc<View>>> {
        self.group.with_child_at(index as usize, |child| {
            Ok(child.map(|child| child.inherited_view()))
        })
    }
}

impl ValueChangedView for AdapterView {
    fn original_view(&self) -> Arc<View> {
        self.view().clone()
    }
    fn original_edit_text(&self) -> Result<Option<TextLease>> {
        Ok(None)
    }
    unsafe fn set_autofilled(&self, filled: bool, hide: bool) -> Result<()> {
        let allocation = self.view().reference()?.allocation()?;
        self.view().set_autofilled(allocation.as_ref(), filled, hide)
    }
}

pub(super) enum DirectChildMutation {
    Add,
    AddAt,
    AddWithLayoutParams,
    AddAtWithLayoutParams,
    Remove,
    RemoveAt,
    RemoveAll,
}

impl DirectChildMutation {
    /// All of the inherited public child mutation overloads fail before
    /// examining their arguments. Internal adapter layout still owns the slots.
    pub(super) fn failure(self) -> CallbackFailure {
        let method = match self {
            Self::Add => "addView(View)",
            Self::AddAt => "addView(View, int)",
            Self::AddWithLayoutParams => "addView(View, LayoutParams)",
            Self::AddAtWithLayoutParams => "addView(View, int, LayoutParams)",
            Self::Remove => "removeView(View)",
            Self::RemoveAt => "removeViewAt(int)",
            Self::RemoveAll => "removeAllViews()",
        };
        let message: Vec<_> = format!("{method} is not supported in AdapterView")
            .encode_utf16()
            .collect();
        native_throwable_sdk::unsupported_operation_message(Some(&message))
    }
}

pub(crate) fn direct_click_listener_failure() -> CallbackFailure {
    native_throwable_sdk::runtime_exception_message(Some(crate::native_view::declaration_name!(
        "Don't call setOnClickListener for an AdapterView. You probably want setOnItemClickListener instead")))
}

enum ActionKind {
    Notify,
    Accessibility,
}

struct SelectionAction<O> {
    /// Same action / weak / promotes on acceptance / queue owns until execution or removal.
    this: Weak<Self>,
    /// Same concrete widget / weak / inward capture / final widget drop.
    owner: Weak<O>,
    token: CallbackToken,
    kind: ActionKind,
}

impl<O: AdapterViewOwner> SelectionAction<O> {
    fn new(owner: &Arc<O>, kind: ActionKind) -> Arc<Self> {
        Arc::new_cyclic(|this| Self {
            this: this.clone(),
            owner: Arc::downgrade(owner),
            token: CallbackToken::new(),
            kind,
        })
    }
}

impl<O: AdapterViewOwner> QueuedViewAction for SelectionAction<O> {
    fn callback_token(&self) -> CallbackToken {
        self.token
    }

    fn callback_class_name(&self) -> Option<Vec<u16>> {
        match self.kind {
            ActionKind::Notify => Some(
                "android.widget.AdapterView$SelectionNotifier"
                    .encode_utf16()
                    .collect(),
            ),
            ActionKind::Accessibility => None,
        }
    }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        let action = self
            .this
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = owner.adapter_view().view().reference()?;
        Ok(Some(QueuedActionRoot::with_callback_source(
            action,
            view.callback_source(),
        )))
    }

    unsafe fn run(&self) -> Result<()> {
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        check_ui_owner(owner.adapter_view().view())?;
        match self.kind {
            ActionKind::Notify => owner.adapter_view().run_selection_notifier(&owner),
            ActionKind::Accessibility => owner.send_accessibility_event(TYPE_VIEW_SELECTED),
        }
    }
}

pub(super) struct AdapterDataSetObserver<O> {
    /// Concrete view / weak / adapter does not keep a released hierarchy alive.
    owner: Weak<O>,
    /// Last invalidated stable-ID state / member / successful restore, clear, or drop.
    instance_state: Mutex<Option<SavedState>>,
    class_name: &'static str,
    identity_hash: AtomicI32,
}

impl<O: AdapterViewOwner> AdapterDataSetObserver<O> {
    pub(super) fn new(owner: &Arc<O>, class_name: &'static str) -> Arc<Self> {
        Arc::new(Self {
            owner: Arc::downgrade(owner),
            instance_state: Mutex::new(None),
            class_name,
            identity_hash: AtomicI32::new(0),
        })
    }

    pub(super) fn clear_saved_state(&self) {
        let retired = lock(&self.instance_state).take();
        drop(retired);
    }
}

impl<O: AdapterViewOwner> DataSetObserver for AdapterDataSetObserver<O> {
    fn on_changed(&self) -> Result<()> {
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        let base = owner.adapter_view();
        check_ui_owner(base.view())?;
        {
            let mut state = base.state();
            state.data_changed = true;
            state.old_item_count = state.item_count;
        }
        let count = required_adapter(owner.as_ref())?.count()?;
        base.state().item_count = count;
        let stable = required_adapter(owner.as_ref())?.has_stable_ids()?;
        let restore = {
            let state = base.state();
            stable && state.old_item_count == 0 && state.item_count > 0
        };
        let saved = if restore {
            lock(&self.instance_state).clone()
        } else {
            None
        };
        if let Some(saved) = saved {
            let state = saved.rooted()?;
            // SAFETY: this observer has just admitted the original hierarchy owner.
            unsafe {
                owner.on_restore_instance_state(Some(&state))?;
            }
            self.clear_saved_state();
        } else {
            base.remember_sync_state(owner.as_ref())?;
        }
        unsafe {
            base.check_focus(owner.as_ref())?;
        }
        base.view().request_layout()?;
        owner.on_adapter_data_changed()
    }

    fn on_invalidated(&self) -> Result<()> {
        let Some(owner) = self.owner.upgrade() else {
            return Ok(());
        };
        let base = owner.adapter_view();
        check_ui_owner(base.view())?;
        base.state().data_changed = true;
        if required_adapter(owner.as_ref())?.has_stable_ids()? {
            // SAFETY: same complete receiver and admitted delivery owner.
            let saved = unsafe { owner.on_save_instance_state()? }.map(|saved| saved.resident());
            let retired = std::mem::replace(&mut *lock(&self.instance_state), saved);
            drop(retired);
        }
        {
            let mut state = base.state();
            state.old_item_count = state.item_count;
            state.item_count = 0;
            state.clear_selection();
        }
        unsafe {
            base.check_focus(owner.as_ref())?;
        }
        base.view().request_layout()?;
        owner.on_adapter_data_changed()
    }

    fn object_to_string(&self) -> Result<Option<Vec<u16>>> {
        let hash = crate::native_java_lang_object::identity_hash_code(&self.identity_hash);
        crate::native_java_lang_object::default_to_string(self.class_name, hash)
            .map(Some)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())
    }
}

fn required_adapter<O: AdapterViewOwner>(owner: &O) -> Result<Arc<O::Adapter>> {
    owner
        .adapter()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}

unsafe fn make_important_for_accessibility(view: &View) -> Result<()> {
    if view.important_for_accessibility() == IMPORTANT_FOR_ACCESSIBILITY_AUTO {
        view.set_important_for_accessibility(IMPORTANT_FOR_ACCESSIBILITY_YES)?;
    }
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
