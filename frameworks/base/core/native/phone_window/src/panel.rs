// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/policy/PhoneWindow.java
//   Copyright (C) 2006 The Android Open Source Project

//! PhoneWindow.PanelFeatureState's own menu, frozen state and invalidation.
use super::{panel_saved_state, CallbackFailure, Fields, PhoneWindow};
use crate::{
    native_abs_saved_state::SavedState,
    native_bundle_object::BundleReference,
    native_choreographer::RunnableCallback,
    native_menu::{icon_presenter::{IconMenuPresenter, PANEL_ID as ICON_PRESENTER},
        list_presenter::{ListMenuPresenter, PANEL_ID as LIST_PRESENTER}, MenuBuilder, Presenter},
    native_sparse_array::SparseArray,
    native_view::{QueuedActionRoot, QueuedViewAction, ViewBinding},
    native_view_tree_observer::OnPreDrawListener,
    native_window::Window,
};
use native_handler_runtime::CallbackToken;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

mod preparation;
mod presentation;
mod rotation;

type Result<T> = std::result::Result<T, CallbackFailure>;
const FEATURE_MAX: i32 = 13;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

struct State {
    feature: i32,
    is_open: bool,
    expanded: bool,
    was_open: bool,
    was_expanded: bool,
    prepared: bool,
    handled: bool,
    created_view: Option<ViewBinding>,
    shown_view: Option<ViewBinding>,
    decor: Option<Arc<super::DecorView>>,
    // The registered root is held by WindowManagerGlobal until removal. This
    // link survives clearing the cached Decor during a hierarchy restore.
    attached_decor: Weak<super::DecorView>,
    style: presentation::PanelStyle,
    menu: Option<Arc<MenuBuilder>>,
    icon_presenter: Option<Arc<IconMenuPresenter>>,
    list_presenter: Option<Arc<ListMenuPresenter>>,
    frozen_presenters: Option<FrozenPresenters>,
    presenter_restore: PresenterRestore,
    frozen_action_views: Option<BundleReference>,
    refresh_menu_content: bool,
    refresh_decor_view: bool,
}

enum FrozenPresenters {
    Bundle(BundleReference),
    Pending(SparseArray<SavedState>),
}

#[derive(PartialEq, Eq)]
enum PresenterRestore {
    Idle,
    Applying,
    Replaced,
}

impl FrozenPresenters {
    fn pending(&mut self) -> Result<&mut SparseArray<SavedState>> {
        if let Self::Bundle(bundle) = self {
            let states = MenuBuilder::read_presenter_states(bundle, PhoneWindow::saved_state_creator())?;
            // The supplied Bundle can be used by another restore. Consume only
            // this panel's pending entries, leaving the saved snapshot intact.
            let pending = states.map(|states| lock(&states).try_clone()).transpose()?.unwrap_or_default();
            *self = Self::Pending(pending);
        }
        match self {
            Self::Pending(pending) => Ok(pending),
            Self::Bundle(_) => unreachable!("decoded panel presenter state"),
        }
    }

    fn has_pending(&self) -> bool {
        match self {
            Self::Bundle(_) => true,
            Self::Pending(states) => states.resident_values().next().is_some(),
        }
    }
}

pub(super) struct PanelFeatureState(Mutex<State>);

impl PanelFeatureState {
    fn new(feature: i32) -> Self {
        Self(Mutex::new(State {
            feature, is_open: false, expanded: false, was_open: false, was_expanded: false,
            prepared: false, handled: false, created_view: None,
            shown_view: None, decor: None, attached_decor: Weak::new(), style: presentation::PanelStyle::default(),
            menu: None, icon_presenter: None, list_presenter: None,
            frozen_presenters: None, presenter_restore: PresenterRestore::Idle, frozen_action_views: None,
            refresh_menu_content: false, refresh_decor_view: false,
        }))
    }

    pub(super) fn save(&self) -> Result<SavedState> {
        let (feature, open, expanded, menu) = {
            let state = lock(&self.0);
            (state.feature, state.is_open, state.expanded, state.menu.clone())
        };
        let presenters = menu.map(|menu| {
            let bundle = BundleReference::new();
            menu.save_presenter_states(&bundle)?;
            Ok::<_, CallbackFailure>(bundle)
        }).transpose()?;
        Ok(panel_saved_state::new(feature, open, expanded, presenters))
    }

    pub(super) fn restore(&self, value: Option<&SavedState>) -> Result<()> {
        let saved = panel_saved_state::fields(value)?;
        let old = {
            let mut state = lock(&self.0);
            state.feature = saved.feature_id;
            state.was_open = saved.open;
            state.was_expanded = saved.expanded;
            if state.presenter_restore == PresenterRestore::Applying {
                state.presenter_restore = PresenterRestore::Replaced;
            }
            (std::mem::replace(&mut state.frozen_presenters, saved.menu.clone().map(FrozenPresenters::Bundle)),
                state.created_view.take(), state.shown_view.take(), state.decor.take())
        };
        drop(old);
        Ok(())
    }

    pub(super) fn menu(&self) -> Option<Arc<MenuBuilder>> { lock(&self.0).menu.clone() }

    fn icon_presenter(&self) -> Option<Arc<IconMenuPresenter>> { lock(&self.0).icon_presenter.clone() }

    fn list_presenter(&self) -> Option<Arc<ListMenuPresenter>> { lock(&self.0).list_presenter.clone() }

    fn clear_menu_views(&self) {
        let (created, menu, icon, list) = {
            let mut state = lock(&self.0);
            state.refresh_decor_view = true;
            (state.created_view.take(), state.menu.clone(), state.icon_presenter.take(), state.list_presenter.take())
        };
        drop(created);
        if let Some(menu) = menu {
            if let Some(icon) = icon { menu.remove_presenter(&(icon as Arc<dyn Presenter>)); }
            if let Some(list) = list { menu.remove_presenter(&(list as Arc<dyn Presenter>)); }
        }
    }

    fn set_menu(&self, menu: Option<Arc<MenuBuilder>>) -> Result<()> {
        let (old, presenters) = {
            let state = lock(&self.0);
            if state.menu.as_deref().map(std::ptr::from_ref) == menu.as_deref().map(std::ptr::from_ref) {
                return Ok(());
            }
            (state.menu.clone(), [
                state.icon_presenter.clone().map(|presenter| -> Arc<dyn Presenter> { presenter }),
                state.list_presenter.clone().map(|presenter| -> Arc<dyn Presenter> { presenter }),
            ])
        };
        if let Some(old) = old {
            for presenter in presenters.into_iter().flatten() { old.remove_presenter(&presenter); }
        }
        let retired = std::mem::replace(&mut lock(&self.0).menu, menu.clone());
        drop(retired);
        if let Some(menu) = menu {
            if let Some(icon) = self.icon_presenter() {
                menu.add_presenter(&(icon as Arc<dyn Presenter>), menu.context())?;
            }
            if let Some(list) = self.list_presenter() {
                menu.add_presenter(&(list as Arc<dyn Presenter>), menu.context())?;
            }
        }
        Ok(())
    }

    fn apply_frozen_presenters(&self) -> Result<()> {
        let (menu, mut saved, skip_icon) = {
            let mut state = lock(&self.0);
            if state.presenter_restore != PresenterRestore::Idle { return Ok(()); }
            let Some(menu) = state.menu.clone() else { return Ok(()); };
            let Some(saved) = state.frozen_presenters.take() else { return Ok(()); };
            state.presenter_restore = PresenterRestore::Applying;
            (menu, saved, state.is_open && state.style.compact)
        };
        let restored = (|| {
            let pending = saved.pending()?;
            if skip_icon { drop(pending.remove_return_old(ICON_PRESENTER)); }
            menu.restore_presenter_states(pending, |id, presenter| {
                let state = lock(&self.0);
                if state.presenter_restore != PresenterRestore::Applying
                    || state.menu.as_ref().is_none_or(|active| !Arc::ptr_eq(active, &menu)) {
                    return false;
                }
                match id {
                    ICON_PRESENTER => state.is_open && state.icon_presenter.as_ref()
                        .is_some_and(|owner| std::ptr::addr_eq(Arc::as_ptr(owner), Arc::as_ptr(presenter))),
                    LIST_PRESENTER => state.is_open && state.list_presenter.as_ref()
                        .is_some_and(|owner| std::ptr::addr_eq(Arc::as_ptr(owner), Arc::as_ptr(presenter))),
                    _ => true,
                }
            })
        })();
        let has_pending = saved.has_pending();
        let mut state = lock(&self.0);
        let restore = std::mem::replace(&mut state.presenter_restore, PresenterRestore::Idle);
        if restore == PresenterRestore::Applying && has_pending {
            state.frozen_presenters = Some(saved);
        }
        restored
    }

    pub(super) fn is_open(&self) -> bool { lock(&self.0).is_open }

    fn needs_reopen(&self) -> bool {
        let mut state = lock(&self.0);
        if state.is_open || !state.was_open { return false; }
        state.expanded = state.was_expanded;
        true
    }

    unsafe fn invalidate(&self) -> Result<()> {
        if let Some(menu) = self.menu() {
            let saved = BundleReference::new();
            unsafe { menu.save_action_view_states(&saved)? };
            if !saved.is_empty()? {
                let old = lock(&self.0).frozen_action_views.replace(saved);
                drop(old);
            }
            let current = self.menu().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            current.stop_dispatching();
            current.clear().inspect_err(|_| current.defer_after_dispatch_failure(true))?;
        }
        let mut state = lock(&self.0);
        state.refresh_menu_content = true;
        state.refresh_decor_view = true;
        Ok(())
    }
}

fn get_panel(fields: &Mutex<Fields>, window: &Window, feature: i32) -> Result<Option<Arc<PanelFeatureState>>> {
    if !window.has_feature(feature) { return Ok(None); }
    let index = usize::try_from(feature)
        .map_err(|_| native_throwable_sdk::array_index_out_of_bounds_message(None))?;
    let mut fields = lock(fields);
    let panels = fields.panels.get_or_insert_with(Vec::new);
    if index >= panels.len() {
        let count = index + 1 - panels.len();
        panels.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        panels.resize_with(index + 1, || None);
    }
    Ok(Some(panels[index].get_or_insert_with(|| Arc::new(PanelFeatureState::new(feature))).clone()))
}

impl PhoneWindow {
    pub(super) fn configure_options_panel(&self) -> Result<()> {
        if lock(&self.fields).decor_content_parent.is_some() { return Ok(()); }
        let Some(panel) = self.panel(0)? else { return Ok(()); };
        if panel.menu().is_none() { return Ok(()); }
        if !panel.is_open() {
            panel.clear_menu_views();
            return Ok(());
        }
        let frozen = BundleReference::new();
        if let Some(icon) = panel.icon_presenter() { icon.save_hierarchy(&frozen)?; }
        if let Some(list) = panel.list_presenter() { list.save_hierarchy(&frozen)?; }
        panel.clear_menu_views();
        self.reopen_options_panel(false)?;
        if let Some(icon) = panel.icon_presenter() { icon.restore_hierarchy(&frozen)?; }
        if let Some(list) = panel.list_presenter() { list.restore_hierarchy(&frozen)?; }
        Ok(())
    }

    pub(super) fn panel(&self, feature: i32) -> Result<Option<Arc<PanelFeatureState>>> {
        get_panel(&self.fields, &self.window, feature)
    }

    fn find_menu_panel(&self, menu: &MenuBuilder) -> Option<Arc<PanelFeatureState>> {
        let fields = lock(&self.fields);
        fields.panels.as_ref()?.iter().flatten().find(|panel| {
            lock(&panel.0).menu.as_deref().is_some_and(|current| std::ptr::eq(current, menu))
        }).cloned()
    }

    pub(super) fn invalidate_panel(&self, feature: i32) -> Result<()> {
        lock(&self.fields).invalidate_panel_features |= 1_i32.wrapping_shl(feature as u32);
        self.post_panel_invalidation()
    }

    pub(super) fn post_panel_invalidation(&self) -> Result<()> {
        let (decor, action) = {
            let mut fields = lock(&self.fields);
            if fields.invalidate_panel_posted || fields.invalidate_panel_features == 0 {
                return Ok(());
            }
            let Some(decor) = fields.decor.clone() else { return Ok(()); };
            let action = fields.panel_invalidation.get_or_insert_with(||
                PanelInvalidation::new(&self.fields, &self.window, self.payload_binding.get().cloned())).clone();
            (decor, action)
        };
        let view = decor.view().reference()?;
        unsafe { view.post_queued_on_animation(action)? };
        lock(&self.fields).invalidate_panel_posted = true;
        Ok(())
    }

    pub(super) fn do_pending_panel_invalidation(&self) -> Result<()> {
        let (decor, action) = {
            let fields = lock(&self.fields);
            if !fields.invalidate_panel_posted { return Ok(()); }
            (fields.decor.clone(), fields.panel_invalidation.clone())
        };
        if let (Some(decor), Some(action)) = (decor, action) {
            decor.view().reference()?.remove_queued_action(action.as_ref())?;
            unsafe { action.run()?; }
        }
        Ok(())
    }

    pub(super) fn thaw_panels(&self) -> Result<()> {
        let panels = lock(&self.fields).panels.clone();
        for panel in panels.into_iter().flatten().rev().flatten() {
            panel.apply_frozen_presenters()?;
            if panel.needs_reopen() {
                self.reopen_restored_panel(&panel)?;
            }
        }
        Ok(())
    }

    pub(super) fn schedule_decor_menu_restore(&self) -> Result<()> {
        let (decor, panel) = {
            let fields = lock(&self.fields);
            (fields.decor.clone(), fields.panels.as_ref().and_then(|panels| panels.first()).and_then(Clone::clone))
        };
        let (Some(decor), Some(panel)) = (decor, panel) else { return Ok(()); };
        let pending = lock(&panel.0).frozen_presenters.as_ref().is_some_and(FrozenPresenters::has_pending);
        let previous = lock(&self.fields).decor_menu_restore.take();
        if let Some(previous) = previous { previous.unregister()?; }
        if !pending { return Ok(()); }

        // Decor.onAttachedToWindow can run before the action row attaches.
        // Keep its frozen presenter state until the restored hierarchy has laid out its anchor.
        let restore = Arc::new(DecorMenuRestore {
            fields: Arc::downgrade(&self.fields), decor: Arc::downgrade(&decor), panel: Arc::downgrade(&panel),
        });
        let source = decor.view().reference()?;
        source.with_read(|read| unsafe {
            source.view().observer_in_read(read)?.add_on_pre_draw_listener(Some(restore.clone()))
        })?;
        lock(&self.fields).decor_menu_restore = Some(restore);
        decor.view().request_layout()
    }
}

pub(super) struct DecorMenuRestore {
    fields: Weak<Mutex<Fields>>,
    decor: Weak<super::DecorView>,
    panel: Weak<PanelFeatureState>,
}

impl DecorMenuRestore {
    pub(super) fn unregister(&self) -> Result<()> {
        let Some(decor) = self.decor.upgrade() else { return Ok(()); };
        let source = decor.view().reference()?;
        source.with_read(|read| unsafe {
            source.view().observer_in_read(read)?.remove_on_pre_draw_listener_identity(self.external_identity())
        })
    }
}

impl OnPreDrawListener for DecorMenuRestore {
    fn class_name(&self) -> &[u16] {
        crate::native_view::declaration_name!("com.android.internal.policy.PhoneWindow")
    }

    fn capture_callback(&self) -> Result<Option<native_application_abi::fields::CallbackSource>> {
        self.decor.upgrade().map(|decor| decor.view().reference().map(|source| source.callback_source())).transpose()
    }

    fn external_identity(&self) -> Option<usize> { Some(std::ptr::from_ref(self) as usize) }

    unsafe fn on_pre_draw(&self) -> Result<bool> {
        let Some(fields) = self.fields.upgrade() else { return Ok(true); };
        let current = lock(&fields).decor_menu_restore.take_if(|current| std::ptr::eq(current.as_ref(), self));
        if let Some(current) = current {
            current.unregister()?;
            if let Some(panel) = self.panel.upgrade() { panel.apply_frozen_presenters()?; }
        }
        Ok(true)
    }
}

pub(super) struct PanelInvalidation {
    same: Weak<Self>,
    fields: Weak<Mutex<Fields>>,
    window: Weak<Window>,
    owner: Option<super::PhonePayloadBinding>,
    token: CallbackToken,
    animation: RunnableCallback,
}

impl PanelInvalidation {
    fn new(fields: &Arc<Mutex<Fields>>, window: &Arc<Window>, owner: Option<super::PhonePayloadBinding>) -> Arc<Self> {
        Arc::new_cyclic(|same: &Weak<Self>| {
            let queued = same.clone();
            Self {
                same: same.clone(), fields: Arc::downgrade(fields), window: Arc::downgrade(window),
                owner,
                token: CallbackToken::new(),
                animation: RunnableCallback::new(move || {
                    if let Some(queued) = queued.upgrade() { unsafe { queued.run()? }; }
                    Ok(())
                }),
            }
        })
    }
}

impl QueuedViewAction for PanelInvalidation {
    fn callback_token(&self) -> CallbackToken { self.token }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        Ok(self.same.upgrade().map(|action| QueuedActionRoot::new(action, None)))
    }

    fn choreographer_callback(&self) -> Option<&RunnableCallback> { Some(&self.animation) }

    unsafe fn run(&self) -> Result<()> {
        let (Some(fields), Some(window)) = (self.fields.upgrade(), self.window.upgrade()) else { return Ok(()); };
        for feature in 0..=FEATURE_MAX {
            if lock(&fields).invalidate_panel_features & (1_i32 << feature) == 0 { continue; }
            if let Some(panel) = get_panel(&fields, &window, feature)? {
                unsafe { panel.invalidate()? };
                if matches!(feature, 0 | 8) && lock(&fields).decor_content_parent.is_some() {
                    let owner = self.owner.as_ref().ok_or_else(|| CallbackFailure::new(super::ReleasedPhoneWindowOwner))?;
                    unsafe { owner.with_panel_owner(|phone| {
                        if let Some(options) = phone.panel(0)? {
                            lock(&options.0).prepared = false;
                            phone.prepare_panel(&options, None)?;
                        }
                        Ok(())
                    })?; }
                }
            }
        }
        let mut fields = lock(&fields);
        fields.invalidate_panel_posted = false;
        fields.invalidate_panel_features = 0;
        Ok(())
    }
}
