// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View focus-change superclass body and its local highlight/posted
//! keep-clear work. The actual receiver and original nullable Rect are never
//! replaced by a base-only callback receiver or a copied data object.
use super::{compatibility, construction, ConstructorResources, DrawableReference,
    QueuedActionRoot, QueuedViewAction, View, ViewObject, ViewReference};
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure, CallbackToken};
use std::sync::{Arc, Mutex, Weak};

/// Original ListenerInfo.mOnFocusChangeListener's same concrete callback.
pub trait OnFocusChangeListener: Send + Sync {
    /// The actual enclosing owner accepted for invocation, never another listener.
    fn source_root(&self) -> Result<Option<Reference>, CallbackFailure>;
    /// # Safety
    /// Same actual View/component and listener are retained on their UI owner.
    unsafe fn on_focus_change(&self, view: &ViewReference, focused: bool)
        -> Result<(), CallbackFailure>;
}

impl View {
    /// Original isPressed field body, without synthesizing touch/key state.
    pub fn is_pressed(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags & 0x4000 != 0
    }
    /// Original setPressed writes even when unchanged; refresh is conditional,
    /// but dispatchSetPressed is always invoked afterwards on this same class.
    /// # Safety
    /// Same whole receiver/source through drawable/child callbacks and CF.
    #[inline(always)]
    pub unsafe fn set_pressed_super<O: ViewObject + ?Sized>(&self, receiver: &O,
        pressed: bool) -> Result<(), CallbackFailure> {
        self.set_pressed_super_shared(receiver.as_view_object(), pressed)
    }
    #[inline(never)]
    unsafe fn set_pressed_super_shared(&self, receiver: &dyn ViewObject,
        pressed: bool) -> Result<(), CallbackFailure> {
        let needs_refresh = pressed != self.is_pressed();
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if pressed { fields.private_flags |= 0x4000; }
            else { fields.private_flags &= !0x4000; }
        }
        if needs_refresh { receiver.refresh_drawable_state()?; }
        receiver.dispatch_set_pressed(pressed)
    }
    /// Original detached branch reads THIS View's constructor Resources; it is
    /// not a WindowSession query, global resource or a guessed false value.
    pub fn is_in_touch_mode(&self) -> Result<bool, CallbackFailure> {
        if let Some(attach) = self.attach_info() {
            return Ok(attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .in_touch_mode);
        }
        let resources = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .resources.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        resources.boolean(native_system_resources_client::styleables::CONFIG_DEFAULTINTOUCHMODE)
            .map_err(super::resource_failure)
    }
    /// Original final getDefaultFocusHighlightEnabled field value.
    pub fn default_focus_highlight_enabled(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .default_focus_highlight_enabled
    }
    /// Original assignment-only setter, including its constructor use.
    pub fn set_default_focus_highlight_enabled(&self, enabled: bool) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .default_focus_highlight_enabled = enabled;
    }
    /// Original default implementation computes BOTH drawable clauses before
    /// touch-mode/enabled/attached/class-flag short circuiting.
    /// # Safety
    /// Same drawable/receiver/source through all virtual owner operations.
    #[inline(always)]
    pub unsafe fn is_default_focus_highlight_needed_super<O: ViewObject + ?Sized>(
        &self, receiver: &O, background: Option<&DrawableReference>,
        foreground: Option<&DrawableReference>) -> Result<bool, CallbackFailure> {
        self.is_default_focus_highlight_needed_super_shared(receiver.as_view_object(), background, foreground)
    }
    #[inline(never)]
    unsafe fn is_default_focus_highlight_needed_super_shared(
        &self, receiver: &dyn ViewObject, background: Option<&DrawableReference>,
        foreground: Option<&DrawableReference>) -> Result<bool, CallbackFailure> {
        let background_lacks_focus = match background {
            None => true,
            Some(background) => !construction::with_drawable(background, |value| value.is_stateful())?
                || !construction::with_drawable(background, |value| value.has_focus_state_specified())?,
        };
        let lacks_focus = background_lacks_focus && match foreground {
            None => true,
            Some(foreground) => !construction::with_drawable(foreground, |value| value.is_stateful())?
                || !construction::with_drawable(foreground, |value| value.has_focus_state_specified())?,
        };
        Ok(!receiver.is_in_touch_mode()? && self.default_focus_highlight_enabled()
            && lacks_focus && receiver.is_attached_to_window()?
            && compatibility::use_default_focus_highlight())
    }
    unsafe fn default_focus_highlight_drawable(&self) -> Result<Option<DrawableReference>, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .default_focus_highlight_cache.is_none() {
            if let Some(context) = self.context() {
                let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let mut array = theme.obtain_styled_attributes_null_classified(
                    &[native_system_resources_client::styleables::SELECTABLEITEMBACKGROUND], 0, 0)?;
                let drawable = crate::native_system_resources::styled_drawable(&array, 0)?.map(|value| Arc::new(Mutex::new(value)));
                let retired = std::mem::replace(&mut self.fields.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).default_focus_highlight_cache,
                    drawable);
                drop(retired);
                // Original normal-only explicit recycle AFTER the field commit.
                array.recycle_classified()?;
            }
        }
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .default_focus_highlight_cache.clone())
    }
    #[inline(always)]
    unsafe fn set_default_focus_highlight<O: ViewObject + ?Sized>(&self, receiver: &O,
        highlight: Option<DrawableReference>) -> Result<(), CallbackFailure> {
        self.set_default_focus_highlight_shared(receiver.as_view_object(), highlight)
    }
    #[inline(never)]
    unsafe fn set_default_focus_highlight_shared(&self, receiver: &dyn ViewObject,
        highlight: Option<DrawableReference>) -> Result<(), CallbackFailure> {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let retired = std::mem::replace(&mut fields.default_focus_highlight, highlight.clone());
            fields.default_focus_highlight_size_changed = true;
            retired
        };
        drop(retired);
        if let Some(highlight) = &highlight {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .private_flags &= !0x80;
            let direction = receiver.get_layout_direction()?;
            construction::with_drawable(highlight, |value| value.set_layout_direction(direction == 1))?;
            if construction::with_drawable(highlight, |value| value.is_stateful())? {
                let state = self.drawable_state()?;
                construction::with_drawable(highlight, |value| value.set_state(state))?;
            }
            if receiver.is_attached_to_window()? {
                let visible = self.window_visibility()? == 0 && receiver.is_shown()?;
                construction::with_drawable(highlight, |value| value.set_visible(visible, false))?;
            }
            let callback: Arc<dyn crate::native_graphics_drawable::BackgroundDrawableCallback> =
                self.self_reference.upgrade().ok_or_else(|| CallbackFailure::new(super::ReleasedViewAllocation))?;
            construction::with_drawable(highlight, |value| { value.set_callback(Some(callback)); Ok(()) })?;
        } else {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.view_flags & 0x80 != 0 && fields.background.is_none()
                && fields.foreground_info.as_ref().map_or(true, |info| info.drawable.is_none()) {
                fields.private_flags |= 0x80;
            }
        }
        receiver.invalidate()
    }
    #[inline(always)]
    unsafe fn switch_default_focus_highlight<O: ViewObject + ?Sized>(&self, receiver: &O)
        -> Result<(), CallbackFailure> {
        self.switch_default_focus_highlight_shared(receiver.as_view_object())
    }
    #[inline(never)]
    unsafe fn switch_default_focus_highlight_shared(&self, receiver: &dyn ViewObject)
        -> Result<(), CallbackFailure> {
        if receiver.is_focused()? {
            let (background, foreground) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.background.clone(), fields.foreground_info.as_ref().and_then(|info| info.drawable.clone()))
            };
            let result = receiver.is_default_focus_highlight_needed(background.as_ref(), foreground.as_ref());
            let _guard = (background, foreground);
            let needed = result?;
            // Must follow the virtual needed() call: it can change the highlight.
            let active = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .default_focus_highlight.is_some();
            if needed && !active {
                self.set_default_focus_highlight(receiver, self.default_focus_highlight_drawable()?)?;
            } else if !needed && active { self.set_default_focus_highlight(receiver, None)?; }
        }
        Ok(())
    }
    /// Actual superclass onFocusChanged, preserving all fresh member reads,
    /// callback order and failure prefixes. The superclass does not read/copy
    /// previouslyFocusedRect; the actual TextView/Transformation consumer does.
    /// # Safety
    /// Same serialized whole class/source and nullable SAME Rect throughout.
    /// No View/AttachInfo/Rect/data loan spans a virtual, callback or root acquire.
    #[inline(always)]
    pub unsafe fn on_focus_changed_super<O: ViewObject + ?Sized>(&self, receiver: &O,
        gain_focus: bool, _direction: i32, _previous: Option<&Arc<Mutex<crate::native_rect::Rect>>>)
        -> Result<(), CallbackFailure> {
        self.on_focus_changed_super_shared(receiver.as_view_object(), gain_focus, _direction, _previous)
    }
    #[inline(never)]
    unsafe fn on_focus_changed_super_shared(&self, receiver: &dyn ViewObject,
        gain_focus: bool, _direction: i32, _previous: Option<&Arc<Mutex<crate::native_rect::Rect>>>)
        -> Result<(), CallbackFailure> {
        if gain_focus { receiver.send_accessibility_event(8)?; }
        else { self.notify_accessibility_state_changed(0)?; }
        self.switch_default_focus_highlight(receiver)?;
        if !gain_focus {
            if self.is_pressed() { receiver.set_pressed(false)?; }
            if receiver.has_window_focus()? { self.notify_focus_change_to_ime(false)?; }
            receiver.on_focus_lost()?;
        } else if receiver.has_window_focus()? {
            self.notify_focus_change_to_ime(true)?;
            if self.is_handwriting_delegate() {
                if let Some(root) = self.view_root()? {
                    let source = self.inherited_view().reference()?;
                    let view_ref = source.as_reference();
                    let result = root.on_delegate_view_focused(&view_ref);
                    let _guard = (root, view_ref, source);
                    result?;
                }
            }
        }
        self.invalidate()?; // Original invalidate(true), not the zero-argument virtual.
        // Clone the actual old listener under the field lock; invocation and
        // final release run outside it, including reentrant replacement.
        let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .focus_change_listener.clone();
        if let Some(listener) = listener {
            let source = listener.source_root()?;
            let view = self.inherited_view().reference()?;
            let result = listener.on_focus_change(&view, gain_focus);
            let _guard = (view, listener, source);
            result?;
        }
        if let Some(attach) = self.attach_info() {
            attach.key_dispatch_state.reset_for_target(Some(self.object_token));
        }
        if let Some(parent) = self.parent()? { parent.on_descendant_unbuffered_requested()?; }
        self.notify_autofill_enter_exit(receiver, gain_focus)?;
        self.update_prefer_keep_clear_for_focus()
    }
    pub(super) unsafe fn notify_focus_change_to_ime(&self, has_focus: bool) -> Result<(), CallbackFailure> {
        let Some(attach) = self.attach_info() else { return Ok(()); };
        let root = attach.view_root.rooted().ok_or_else(|| construction::unpaired("attached View Root lifetime"))?.into_owned()?;
        let source = self.inherited_view().reference()?;
        let view_ref = source.as_reference();
        let result = root.on_view_focus_changed(Some(&view_ref), has_focus);
        let _guard = (root, view_ref, source);
        result
    }
    pub(super) unsafe fn update_prefer_keep_clear_for_focus(&self) -> Result<(), CallbackFailure> {
        let context = self.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if crate::native_view_configuration::ViewConfiguration::get(context.as_ref(),
            &ConstructorResources::framework().configuration)?.prefer_keep_clear_for_focus_enabled() {
            let view = self.inherited_view();
            view.update_position_listener()?;
            let action = Arc::new_cyclic(|same| FocusKeepClear { view: Arc::downgrade(&view),
                same: same.clone(), token: CallbackToken::new() });
            // Ordinary post(delay=0), NOT the position listener's postAtFront.
            let _accepted = view.reference()?.post_queued_action(action, 0)?;
        }
        Ok(())
    }
}

struct FocusKeepClear { view: Weak<View>, same: Weak<Self>, token: CallbackToken }
impl QueuedViewAction for FocusKeepClear {
    fn snapshot_root(&self)->Result<Option<QueuedActionRoot>,CallbackFailure>{
        let action=self.same.upgrade().ok_or_else(|| CallbackFailure::new(crate::native_view::ReleasedViewAllocation))?;
        let view=self.view.upgrade().ok_or_else(|| CallbackFailure::new(crate::native_view::ReleasedViewAllocation))?;
        let source=view.reference()?;
        Ok(Some(QueuedActionRoot::new(action, Some(source.source_lease()))))
    }

    fn callback_token(&self) -> CallbackToken { self.token }

    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let view = self.view.upgrade().ok_or_else(|| CallbackFailure::new(super::ReleasedViewAllocation))?;
        if let Some(attach) = view.attach_info() {
            let root = attach.view_root.rooted().ok_or_else(|| construction::unpaired("attached View Root lifetime"))?.into_owned()?;
            let source = view.reference()?;
            let result = root.update_keep_clear_for_view(&source.as_reference());
            let _guard = (root, source);
            result?;
        }
        Ok(())
    }
}
