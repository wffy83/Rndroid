// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/StandaloneActionMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! DecorView's primary ActionMode, with its original inline or popup host.
use super::{unpaired, DecorView, Fields};
use crate::{
    native_context_theme_wrapper::InflationThemeContext,
    native_menu::{MenuBuilder, MenuItem},
    native_popup_window::PopupWindow,
    native_toolbar::{action_mode::{Callback, StandaloneActionMode}, context_view::ActionBarContextView, r},
    native_value_animator::{AnimatorListener, ValueAnimator},
    native_view::{ConstructorResources, LayoutParamsObject, QueuedActionRoot, QueuedViewAction, View, ViewBinding, ViewObject},
    native_window_insets::WindowInsets,
};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use std::cell::Cell;
use std::sync::{Arc, MutexGuard, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;
const VISIBLE: i32 = 0;
const GONE: i32 = 8;

/// The mode and the optional selection callback receiver are members of the
/// active Decor session. The list itself also holds the returned mode. The
/// callback therefore has a weak back-reference to the list. The receiver is
/// released with the active slot, including replacement and Decor destruction.
pub(super) struct PrimaryActionMode {
    mode: Arc<StandaloneActionMode>,
    _choice_source: Option<Arc<dyn ViewObject>>,
}

/// The Decor callback used for both the Window override and the fallback mode.
struct ModeCallback {
    decor: Weak<DecorView>,
    requested: Arc<dyn Callback>,
}

impl Callback for ModeCallback {
    fn active_view(&self) -> Option<Arc<dyn ViewObject>> { self.requested.active_view() }

    unsafe fn create(&self, mode: &Arc<StandaloneActionMode>, menu: &Arc<MenuBuilder>) -> Result<bool> {
        self.requested.create(mode, menu)
    }

    unsafe fn prepare(&self, mode: &Arc<StandaloneActionMode>, menu: &Arc<MenuBuilder>) -> Result<bool> {
        if let Some(decor) = self.decor.upgrade() { decor.view().request_apply_insets()?; }
        self.requested.prepare(mode, menu)
    }

    unsafe fn item_clicked(&self, mode: &Arc<StandaloneActionMode>, item: &Arc<MenuItem>) -> Result<bool> {
        self.requested.item_clicked(mode, item)
    }

    unsafe fn destroy(&self, mode: &Arc<StandaloneActionMode>) -> Result<()> {
        let notified = self.requested.destroy(mode);
        let retired = self.decor.upgrade().map_or(Ok(()), |decor| {
            decor.destroy_primary_action_mode(mode, notified.is_ok())
        });
        notified.and(retired)
    }
}

impl DecorView {
    fn mode_fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) unsafe fn start_primary_action_mode(&self, requested: Arc<dyn Callback>)
        -> Result<Option<Arc<StandaloneActionMode>>> {
        let requested: Arc<dyn Callback> = Arc::new(ModeCallback { decor: self.same.clone(), requested });
        let window = self.window()?;
        let supplied = match window.callback()?.filter(|_| !window.is_destroyed()) {
            Some(callback) => callback.owner().start_primary_action_mode(requested.clone())?,
            None => None,
        };
        let mode = if let Some(supplied) = supplied {
            match supplied.mode_type() {
                0 => {
                    self.cleanup_primary_action_mode()?;
                    self.publish_primary_action_mode(&supplied);
                }
                1 => return Err(unpaired("Decor floating ActionMode supplied to a primary request")),
                _ => {}
            }
            supplied
        } else {
            self.end_mode_fade()?;
            self.cleanup_primary_action_mode()?;
            let Some(context_view) = self.primary_action_mode_view()? else { return Ok(None); };
            context_view.kill_mode()?;
            let focusable = self.mode_fields().primary_action_mode_popup.is_none();
            let mode = StandaloneActionMode::new(context_view.clone(), requested, focusable)?;
            if !mode.create()? { return Ok(None); }
            if mode.mode_type() == 1 {
                // setHandledFloatingActionMode casts the accepted mode to FloatingActionMode.
                return Err(native_throwable_sdk::class_cast_message(None));
            }
            if mode.mode_type() == 0 {
                self.install_standalone_mode(&mode)?;
            }
            mode
        };
        if let Some(callback) = window.callback()?.filter(|_| !window.is_destroyed()) {
            callback.owner().action_mode_started(&mode)?;
        }
        Ok(Some(mode))
    }

    unsafe fn cleanup_primary_action_mode(&self) -> Result<()> {
        let previous = self.current_primary_action_mode();
        if let Some(previous) = previous {
            previous.finish()?;
            let retired = self.mode_fields().primary_action_mode.take();
            drop(retired);
        }
        let view = self.mode_fields().primary_action_mode_view.clone();
        if let Some(view) = view { view.kill_mode()?; }
        Ok(())
    }

    pub(super) unsafe fn retire_primary_action_mode_content(&self) -> Result<()> {
        // A retained Decor will receive the next Window and Activity Context,
        // but the mode and the inflated bar still belong to the outgoing content.
        // Finish while that Activity's owner is live, after its state was saved.
        self.cleanup_primary_action_mode()?;
        self.end_mode_fade()?;
        self.detach_primary_action_mode_popup()?;
        let retired = self.mode_fields().primary_action_mode_view.take();
        drop(retired);
        Ok(())
    }

    pub(super) fn current_primary_action_mode(&self) -> Option<Arc<StandaloneActionMode>> {
        self.mode_fields().primary_action_mode.as_ref().map(|active| active.mode.clone())
    }

    fn publish_primary_action_mode(&self, mode: &Arc<StandaloneActionMode>) {
        let active = PrimaryActionMode { mode: mode.clone(), _choice_source: mode.choice_source() };
        let retired = self.mode_fields().primary_action_mode.replace(active);
        drop(retired);
    }

    fn current_primary_mode_view(&self) -> Result<Arc<ActionBarContextView>> {
        self.mode_fields().primary_action_mode_view.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    unsafe fn install_standalone_mode(&self, mode: &Arc<StandaloneActionMode>) -> Result<()> {
        self.end_mode_fade()?;
        self.publish_primary_action_mode(mode);
        mode.invalidate()?;
        let (context_view, current) = {
            let fields = self.mode_fields();
            (fields.primary_action_mode_view.clone(),
             fields.primary_action_mode.as_ref().map(|active| active.mode.clone()))
        };
        let context_view = context_view.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        StandaloneActionMode::init_view(current.as_ref(), &context_view)?;
        let popup = self.mode_fields().primary_action_mode_popup.is_some();
        if popup {
            let action = Arc::new_cyclic(|same| ShowPopup {
                same: same.clone(), decor: self.same.clone(), token: CallbackToken::new(),
            });
            self.mode_fields().primary_action_mode_pending_popup = Some(action.clone());
            if !self.view().reference()?.post_queued_action(action, 0)? {
                self.mode_fields().primary_action_mode_pending_popup = None;
            }
        } else {
            self.reveal_action_mode(&self.current_primary_mode_view()?)?;
        }
        self.current_primary_mode_view()?.send_accessibility_event(32)
    }

    unsafe fn primary_action_mode_view(&self) -> Result<Option<Arc<ActionBarContextView>>> {
        let existing = self.mode_fields().primary_action_mode_view.clone();
        if existing.as_ref().is_some_and(|view| view.inherited_view().is_attached_to_window()) {
            return Ok(existing);
        }
        let phone = self.mode_fields().phone_window_fields.upgrade()
            .ok_or_else(|| unpaired("released PhoneWindow action mode fields"))?;
        let floating = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_floating;
        if floating {
            let mut context = self.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut attrs = theme.obtain_styled_attributes_null_classified(&[r::ACTION_BAR_THEME], 0, 0)?;
            let resource = attrs.get_resource_id_classified(0, 0)? as u32;
            attrs.recycle_classified()?;
            if resource != 0 {
                let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let action_bar_theme = resources.new_theme()?;
                action_bar_theme.set_to(Some(&theme))?;
                action_bar_theme.apply_style(resource, true)?;
                context = InflationThemeContext::new_with_theme(context, action_bar_theme)?;
            }
            let view = ActionBarContextView::new(context.clone(), &ConstructorResources::framework(), None, 0)?;
            let retired = self.mode_fields().primary_action_mode_view.replace(view.clone());
            drop(retired);
            let popup = PopupWindow::for_primary_action_mode(context.clone(), r::ACTION_MODE_POPUP_WINDOW_STYLE)?;
            let retired = self.mode_fields().primary_action_mode_popup.replace(popup.clone());
            drop(retired);
            popup.set_content(Some(view.reference()?))?;
            let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut attrs = theme.obtain_styled_attributes_null_classified(&[r::ACTION_BAR_SIZE], 0, 0)?;
            view.set_height(attrs.get_dimension_pixel_size(0, 0)?);
            attrs.recycle_classified()?;
            Ok(Some(view))
        } else {
            let decor = self.view().reference()?;
            let Some(stub) = decor.find_view_by_id(r::ACTION_MODE_BAR_STUB as i32)? else { return Ok(existing); };
            let owner = stub.allocation()?;
            let stub = owner.view_stub().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            let ctx = stub.inflate()?.allocation()?;
            let view = ctx.native_action_bar_context_view().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            let view = view.original()?;
            let retired = {
                let mut fields = self.mode_fields();
                (fields.primary_action_mode_view.replace(view.clone()), fields.primary_action_mode_popup.take())
            };
            drop(retired);
            Ok(Some(view))
        }
    }

    unsafe fn reveal_action_mode(&self, context_view: &Arc<ActionBarContextView>) -> Result<()> {
        let view = context_view.inherited_view();
        if self.view().is_laid_out() {
            self.start_mode_fade(context_view, false)?;
        } else {
            view.set_alpha(1.0)?;
            view.set_visibility(VISIBLE)?;
        }
        Ok(())
    }

    unsafe fn hide_action_mode(&self, view: &ActionBarContextView) -> Result<()> {
        let hidden = view.inherited_view().set_visibility(GONE);
        let popup = self.mode_fields().primary_action_mode_popup.clone();
        let dismissed = popup.map_or(Ok(()), |popup| popup.dismiss());
        let killed = view.kill_mode();
        hidden.and(dismissed).and(killed)
    }

    fn start_mode_fade(&self, view: &Arc<ActionBarContextView>, hiding: bool) -> Result<()> {
        let endpoints = if hiding { [1.0, 0.0] } else { [0.0, 1.0] };
        let listener = Arc::new(ModeFade { decor: self.same.clone(), view: Arc::downgrade(view), hiding });
        let animation = view.inherited_view().alpha_animator(endpoints, listener);
        let retired = self.mode_fields().primary_action_mode_fade.replace(animation.clone());
        drop(retired);
        let started = animation.start();
        if started.is_err() {
            let retired = {
                let mut fields = self.mode_fields();
                if fields.primary_action_mode_fade.as_ref().is_some_and(|current| current.same_object(&animation)) {
                    fields.primary_action_mode_fade.take()
                } else { None }
            };
            if hiding && retired.is_some() {
                let _ = unsafe { self.hide_action_mode(view) };
            }
        }
        started
    }

    fn end_mode_fade(&self) -> Result<()> {
        let animation = self.mode_fields().primary_action_mode_fade.clone();
        if let Some(animation) = animation { animation.end()?; }
        Ok(())
    }

    unsafe fn destroy_primary_action_mode(&self, mode: &Arc<StandaloneActionMode>, notify_activity: bool) -> Result<()> {
        let identity_required = if notify_activity {
            let context = self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            context.application_target_sdk()? >= 23
        } else { true };
        let primary = if identity_required {
            self.mode_fields().primary_action_mode.as_ref()
                .is_some_and(|current| Arc::ptr_eq(&current.mode, mode))
        } else {
            mode.mode_type() == 0
        };
        if primary {
            let pending = self.cancel_pending_mode_popup();
            let fade = (|| {
                if self.mode_fields().primary_action_mode_view.is_some() {
                    self.end_mode_fade()?;
                    self.start_mode_fade(&self.current_primary_mode_view()?, true)?;
                }
                Ok(())
            })();
            let released = pending.and(fade);
            let retired = {
                let mut fields = self.mode_fields();
                let targets_current = fields.primary_action_mode.as_ref()
                    .is_some_and(|current| Arc::ptr_eq(&current.mode, mode));
                if targets_current || (notify_activity && released.is_ok()) {
                    fields.primary_action_mode.take()
                } else { None }
            };
            drop(retired);
            released?;
        }
        if !notify_activity { return Ok(()); }
        let window = self.window()?;
        if let Some(callback) = window.callback()?.filter(|_| !window.is_destroyed()) {
            callback.owner().action_mode_finished(mode)?;
        }
        self.view().request_apply_insets()
    }

    unsafe fn cancel_pending_mode_popup(&self) -> Result<()> {
        let pending = self.mode_fields().primary_action_mode_pending_popup.take();
        if let Some(action) = pending { self.view().reference()?.remove_queued_action(action.as_ref())?; }
        Ok(())
    }

    pub(super) unsafe fn detach_primary_action_mode_popup(&self) -> Result<()> {
        let pending = self.cancel_pending_mode_popup();
        let popup = self.mode_fields().primary_action_mode_popup.clone();
        if let Some(popup) = popup {
            let dismissed = if popup.is_showing() { popup.dismiss() } else { Ok(()) };
            let retired = {
                let mut fields = self.mode_fields();
                if fields.primary_action_mode_popup.as_ref().is_some_and(|current| Arc::ptr_eq(current, &popup)) {
                    fields.primary_action_mode_popup.take()
                } else { None }
            };
            drop(retired);
            pending.and(dismissed)
        } else {
            pending
        }
    }

    pub(super) unsafe fn update_action_mode_status_guard(&self, mut insets: Option<Arc<WindowInsets>>)
        -> Result<Option<Arc<WindowInsets>>> {
        let mode = self.mode_fields().primary_action_mode_view.clone();
        let mut show_guard = false;
        if let Some(mode) = mode {
            let mode = mode.inherited_view();
            let params = mode.layout_params().and_then(|params| params.group_parameters().cloned());
            if let Some((params, margins)) = params.as_ref().and_then(|params| params.margin_fields().map(|m| (params, m))) {
                let changed;
                if mode.is_shown()? {
                    let phone = self.mode_fields().phone_window_fields.upgrade()
                        .ok_or_else(|| unpaired("released action mode content parent"))?;
                    let parent = phone.lock().unwrap_or_else(std::sync::PoisonError::into_inner).content_parent.clone()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let local = Cell::new(crate::native_rect::Rect::default());
                    let inner = parent.view().reference()?.compute_system_window_insets(insets.clone(), Some(&local))?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let [left, top, right, _] = inner.system_window_insets().values();
                    let root = self.view().get_root_window_insets()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let [guard_left, _, guard_right, _] = root.system_window_insets().values();
                    let current = margins.margins();
                    let edges = [left, top, right, current[3]];
                    changed = current != edges;
                    if changed { margins.set_absolute_margin_fields(edges); }

                    let guard = self.mode_fields().status_guard.clone();
                    if top > 0 && guard.is_none() {
                        let context = self.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let bar = View::new_context(Some(context), crate::native_view::declaration_name!("android.view.View"),
                            &ConstructorResources::framework())?;
                        let child: Arc<dyn ViewObject> = bar.clone();
                        bar.bind_allocation(&child);
                        self.mode_fields().status_guard = Some(ViewBinding::from_allocation(&child));
                        bar.set_visibility(GONE)?;
                        let params = crate::native_frame_layout::LayoutParams::new(-1, top);
                        params.set_frame_gravity(0x33)?;
                        params.margin_fields().expect("FrameLayout margins").set_absolute_margin_fields([guard_left, 0, guard_right, 0]);
                        let within = self.mode_fields().status_color.view.clone();
                        let index = within.map_or(Ok(-1), |status| status.reference().and_then(|status|
                            status.allocation().map(|status| self.group().index_of_child(&status))))?;
                        self.group().add_view(Some(child), index, params)?;
                    } else if let Some(guard) = guard {
                        let guard = guard.rooted()?;
                        let params = guard.view().layout_params().and_then(|params| params.group_parameters().cloned())
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let margins = params.margin_fields().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
                        let old = margins.margins();
                        if params.base().size().1 != top || old[0] != guard_left || old[2] != guard_right {
                            params.base().set_height(top);
                            margins.set_absolute_margin_fields([guard_left, old[1], guard_right, old[3]]);
                            guard.view().set_layout_params(Some(params))?;
                        }
                    }
                    let guard = self.mode_fields().status_guard.clone();
                    show_guard = guard.is_some();
                    if let Some(guard) = guard.filter(|guard| guard.inherited_view().visibility() != VISIBLE) {
                        self.update_status_guard_color(guard.inherited_view())?;
                    }
                    if show_guard && self.window()?.local_features() & (1 << 10) == 0 {
                        let incoming = insets.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let top = incoming.system_window_insets().values()[1];
                        insets = Some(Arc::new(incoming.inset([0, top, 0, 0])?));
                    }
                } else {
                    let [left, top, right, bottom] = margins.margins();
                    changed = left != 0 || top != 0 || right != 0;
                    if changed { margins.set_absolute_margin_fields([left, 0, right, bottom]); }
                }
                if changed {
                    self.current_primary_mode_view()?.inherited_view().set_layout_params(Some(params.clone()))?;
                }
            }
        }
        let guard = self.mode_fields().status_guard.clone();
        if let Some(guard) = guard {
            guard.rooted()?.view().set_visibility(if show_guard { VISIBLE } else { GONE })?;
        }
        Ok(insets)
    }

    unsafe fn update_status_guard_color(&self, guard: &Arc<View>) -> Result<()> {
        let context = self.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let color = if self.view().window_system_ui_visibility() & 0x2000 != 0 {
            r::STATUS_GUARD_LIGHT
        } else { r::STATUS_GUARD };
        let theme = context.view_theme()?;
        let color = resources.color_with_theme(color, theme.as_ref())
            .map_err(|error| error.into_callback_failure())?;
        guard.set_background_color_super(color)
    }

    pub(super) unsafe fn recolor_visible_status_guard(&self) -> Result<()> {
        let guard = self.mode_fields().status_guard.clone();
        if let Some(guard) = guard.filter(|guard| guard.inherited_view().visibility() == VISIBLE) {
            self.update_status_guard_color(guard.inherited_view())?;
        }
        Ok(())
    }
}

pub(super) struct ShowPopup {
    same: Weak<Self>,
    decor: Weak<DecorView>,
    token: CallbackToken,
}

impl QueuedViewAction for ShowPopup {
    fn callback_token(&self) -> CallbackToken { self.token }

    fn snapshot_root(&self) -> Result<Option<QueuedActionRoot>> {
        let Some(decor) = self.decor.upgrade() else { return Ok(None); };
        let Some(action) = self.same.upgrade() else { return Ok(None); };
        Ok(Some(QueuedActionRoot::new(action, Some(decor.view().reference()?.source_lease()))))
    }

    unsafe fn run(&self) -> Result<()> {
        let Some(decor) = self.decor.upgrade() else { return Ok(()); };
        let (view, popup) = {
            let mut fields = decor.mode_fields();
            if !fields.primary_action_mode_pending_popup.as_ref()
                .is_some_and(|pending| pending.token == self.token) { return Ok(()); }
            fields.primary_action_mode_pending_popup = None;
            (fields.primary_action_mode_view.clone(), fields.primary_action_mode_popup.clone())
        };
        if let (Some(view), Some(popup)) = (view, popup) {
            popup.show_at_token(view.inherited_view().application_window_token(), 0x37, [0, 0])?;
            decor.end_mode_fade()?;
            decor.reveal_action_mode(&decor.current_primary_mode_view()?)?;
        }
        Ok(())
    }
}

struct ModeFade {
    decor: Weak<DecorView>,
    view: Weak<ActionBarContextView>,
    hiding: bool,
}

impl AnimatorListener for ModeFade {
    fn on_start(&self, _: &Arc<ValueAnimator>) -> Result<()> {
        if !self.hiding {
            if let Some(view) = self.view.upgrade() {
                unsafe { view.inherited_view().set_visibility(VISIBLE)?; }
            }
        }
        Ok(())
    }

    fn on_cancel(&self, _: &Arc<ValueAnimator>) -> Result<()> { Ok(()) }

    fn on_end(&self, animator: &Arc<ValueAnimator>) -> Result<()> {
        let Some(decor) = self.decor.upgrade() else { return Ok(()); };
        let view = {
            let fields = decor.mode_fields();
            if !fields.primary_action_mode_fade.as_ref().is_some_and(|fade| fade.has_base(animator)) {
                return Ok(());
            }
            self.view.upgrade().filter(|old| fields.primary_action_mode_view.as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, old)))
        };
        let updated = view.as_ref().map_or(Ok(()), |view| {
            if self.hiding { unsafe { decor.hide_action_mode(view) } }
            else { unsafe { view.inherited_view().set_alpha(1.0) } }
        });
        let retired = {
            let mut fields = decor.mode_fields();
            if fields.primary_action_mode_fade.as_ref().is_some_and(|fade| fade.has_base(animator)) {
                fields.primary_action_mode_fade.take()
            } else { None }
        };
        drop(retired);
        updated?;
        if self.hiding && view.is_some() {
            decor.view().request_apply_insets()?;
        }
        Ok(())
    }
}
