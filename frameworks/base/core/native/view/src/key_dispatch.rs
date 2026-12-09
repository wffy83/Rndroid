// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View/ViewGroup key dispatch and same-View confirm-key callbacks.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_key_event::{Callback, KeyEvent};

struct Callbacks<'a, O: ViewObject + ?Sized>(&'a O);
impl<O: ViewObject + ?Sized> Callback for Callbacks<'_, O> {
    unsafe fn on_key_down(&self, code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        unsafe { self.0.on_key_down(code, event) }
    }
    unsafe fn on_key_long_press(&self, code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        unsafe { self.0.on_key_long_press(code, event) }
    }
    unsafe fn on_key_up(&self, code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        unsafe { self.0.on_key_up(code, event) }
    }
    unsafe fn on_key_multiple(&self, code: i32, count: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        unsafe { self.0.on_key_multiple(code, count, event) }
    }
}
impl View {
    pub(crate) fn set_framework_key_listener(&self, listener: Arc<dyn OnKeyListener>) {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.listener_info_initialized = true;
            fields.key_listener.replace(listener)
        };
        drop(retired);
    }

    #[inline(always)]
    pub(super) unsafe fn dispatch_key_event_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        self.dispatch_key_event_super_shared(receiver.as_view_object(), event)
    }
    #[inline(never)]
    unsafe fn dispatch_key_event_super_shared(&self,
        receiver: &dyn ViewObject, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        let source = self.reference()?;
        if self.application_class().is_some_and(|class| !class.inherits_key_callbacks()) {
            return Err(construction::unpaired("APP View key override table is outside the selected system Dialog producer"));
        }
        // Original View's instrumentation-only verifier remains an explicit
        // separate positive consumer; it is not treated as an absent verifier.
        if crate::native_input_event_consistency_verifier::InputEventConsistencyVerifier::is_instrumentation_enabled()? {
            return Err(construction::unpaired("View key-event consistency verifier callbacks"));
        }
        let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).key_listener.clone();
        if let Some(listener) = listener {
            if self.is_enabled() {
                let root = listener.source_root()?;
                let result = listener.on_key(&source, event.key_code(), event);
                let _guard = (listener, root);
                if result? { return Ok(true); }
            }
        }
        let state = self.key_dispatcher_state();
        event.dispatch(&Callbacks(receiver), state.as_deref(), Some(self.object_token))
    }
    /// Original superclass confirm-key DOWN, including disabled consumption,
    /// hotspot/press before reading the global long-press timeout.
    /// # Safety
    /// Same UI receiver/source through drawable callbacks and original queue work.
    #[inline(always)]
    pub unsafe fn on_key_down_super<O: ViewObject + ?Sized>(&self, receiver: &O,
        code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        self.on_key_down_super_shared(receiver.as_view_object(), code, event)
    }
    #[inline(never)]
    unsafe fn on_key_down_super_shared(&self, receiver: &dyn ViewObject,
        code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        if KeyEvent::is_confirm_key(code) && event.has_no_modifiers() {
            if !self.is_enabled() { return Ok(true); }
            if event.repeat_count() == 0 {
                let flags = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags;
                let clickable = flags & (0x4000 | 0x200000) != 0;
                if clickable || flags & 0x40000000 != 0 {
                    let bounds = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).bounds;
                    let x = bounds[2].wrapping_sub(bounds[0]) as f32 / 2.0;
                    let y = bounds[3].wrapping_sub(bounds[1]) as f32 / 2.0;
                    if clickable { receiver.drawable_hotspot_changed(x, y)?; receiver.set_pressed(true)?; }
                    self.check_for_long_click(i64::from(crate::native_view_configuration::ViewConfiguration::long_press_timeout()?), x, y, 0)?;
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
    /// Original superclass confirm-key UP; cancellation suppresses click only
    /// after pressed state and the actual long-press callback have been cleared.
    /// # Safety
    /// Same UI receiver/source through callback removal and virtual performClick.
    #[inline(always)]
    pub unsafe fn on_key_up_super<O: ViewObject + ?Sized>(&self, receiver: &O,
        code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        self.on_key_up_super_shared(receiver.as_view_object(), code, event)
    }
    #[inline(never)]
    unsafe fn on_key_up_super_shared(&self, receiver: &dyn ViewObject,
        code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        if KeyEvent::is_confirm_key(code) && event.has_no_modifiers() {
            if !self.is_enabled() { return Ok(true); }
            let clickable = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x4000 != 0;
            if clickable && self.is_pressed() {
                receiver.set_pressed(false)?;
                if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_performed_long_press {
                    self.remove_long_press_callback()?;
                    if !event.is_canceled() { return self.perform_click_internal(receiver); }
                }
            }
        }
        Ok(false)
    }
    unsafe fn notify_autofill_manager_on_click(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags & 0x20000000 == 0 { return Ok(()); }
        let result = Err(construction::unpaired("View original AutofillManager.notifyViewClicked positive flag"));
        // Original finally clears the real flag even when notification fails.
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags &= !0x20000000;
        result
    }
    pub(super) unsafe fn perform_click_internal<O: ViewObject + ?Sized>(&self, receiver: &O) -> Result<bool, CallbackFailure> {
        self.notify_autofill_manager_on_click()?;
        receiver.perform_click()
    }
    /// Original View.performClick with the fresh listener read AFTER sound.
    /// # Safety
    /// Same receiver and independently admitted listener sources through CF/release.
    #[inline(always)]
    pub unsafe fn perform_click_super<O: ViewObject + ?Sized>(&self, receiver: &O) -> Result<bool, CallbackFailure> {
        self.perform_click_super_shared(receiver.as_view_object())
    }
    #[inline(never)]
    unsafe fn perform_click_super_shared(&self, receiver: &dyn ViewObject) -> Result<bool, CallbackFailure> {
        self.notify_autofill_manager_on_click()?;
        let has_listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).click_listener.is_some();
        let result = if has_listener {
            self.play_sound_effect(0)?;
            let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .click_listener.clone();
            let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let root = listener.source_root()?;
            let view = self.reference()?;
            let result = listener.on_click(&view);
            // Keep tuple drop order on success as well as on failure; closures
            // alone do not specify the order of independently captured values.
            let _guard = (view, listener, root);
            result?;
            true
        } else { false };
        receiver.send_accessibility_event(1)?;
        self.notify_autofill_enter_exit(receiver, true)?;
        Ok(result)
    }
    pub(crate) unsafe fn play_sound_effect(&self, effect: i32) -> Result<(), CallbackFailure> {
        let Some(info) = self.attach_info() else { return Ok(()); };
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 0x08000000 == 0 { return Ok(()); }
        let root = info.view_root.rooted().ok_or_else(|| construction::unpaired("attached View sound lost original Root"))?.into_owned()?;
        root.play_sound_effect(effect)
    }

    /// Original View.performHapticFeedback and this same attached Root.
    pub fn perform_haptic_feedback(&self, effect: i32, flags: i32) -> Result<bool, CallbackFailure> {
        if effect == -1 {
            return Ok(false);
        }
        let Some(info) = self.attach_info() else { return Ok(false); };
        if flags & 1 == 0 && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .view_flags & 0x10000000 == 0
        {
            return Ok(false);
        }
        let root = info.view_root.rooted().ok_or_else(||
            construction::unpaired("attached View haptic feedback lost original Root"))?.into_owned()?;
        root.perform_haptic_feedback(effect, flags & 2 != 0)
    }
    #[inline(always)]
    pub(crate) unsafe fn drawable_hotspot_changed_super<O: ViewObject + ?Sized>(&self, receiver: &O,
        x: f32, y: f32) -> Result<(), CallbackFailure> {
        self.drawable_hotspot_changed_super_shared(receiver.as_view_object(), x, y)
    }
    #[inline(never)]
    unsafe fn drawable_hotspot_changed_super_shared(&self, receiver: &dyn ViewObject,
        x: f32, y: f32) -> Result<(), CallbackFailure> {
        for slot in 0..3 {
            let drawable = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                match slot { 0 => fields.background.clone(), 1 => fields.default_focus_highlight.clone(),
                    _ => fields.foreground_info.as_ref().and_then(|foreground| foreground.drawable.clone()) }
            };
            if let Some(drawable) = drawable { construction::with_drawable(&drawable, |drawable| drawable.set_hotspot(x, y))?; }
        }
        receiver.dispatch_drawable_hotspot_changed(x, y)
    }
}
/// Original ListenerInfo.mOnKeyListener; actual issuers supply real fields and callback.
pub trait OnKeyListener: Send + Sync {
    /// Independent complete listener captures, supplied by its actual producer.
    /// No empty Legacy path, default leaf or unpaired substitute implements it.
    fn source_root(&self) -> Result<Option<Reference>, CallbackFailure>;
    /// # Safety
    /// Same original UI View, event and independently rooted listener until RETURN.
    unsafe fn on_key(&self, view: &ViewReference, code: i32, event: &KeyEvent) -> Result<bool, CallbackFailure>;
}

pub(super) struct CheckForLongPress {
    same: Weak<Self>, view: Weak<View>, token: native_handler_runtime::CallbackToken,
    fields: Mutex<LongPressFields>,
}
struct LongPressFields { attach_count: i32, x: f32, y: f32, pressed: bool, classification: i32 }
impl QueuedViewAction for CheckForLongPress {
    fn snapshot_root(&self)->Result<Option<QueuedActionRoot>,CallbackFailure>{
        let action=self.same.upgrade().ok_or_else(|| CallbackFailure::new(crate::native_view::ReleasedViewAllocation))?;
        let view=self.view.upgrade().ok_or_else(|| CallbackFailure::new(crate::native_view::ReleasedViewAllocation))?;
        let source=view.reference()?;
        Ok(Some(QueuedActionRoot::new(action, Some(source.source_lease()))))
    }

    fn callback_token(&self) -> native_handler_runtime::CallbackToken { self.token }
    fn callback_class_name(&self) -> Option<Vec<u16>> { Some("android.view.View$CheckForLongPress".to_utf16_vec()) }

    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let pressed = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pressed;
        let view = self.view.upgrade().ok_or_else(|| construction::unpaired("queued long press lost its admitted View"))?;
        let source = view.reference()?;
        let receiver = source.allocation()?;
        if pressed == view.is_pressed() && view.parent()?.is_some()
            && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).attach_count
                == view.window_attach_count() {
            let classification = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).classification;
            view.record_gesture_classification(receiver.as_ref(), classification)?;
            let (x, y) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.x, fields.y)
            };
            if view.perform_long_click_at(receiver.as_ref(), x, y)? {
                view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_performed_long_press = true;
            }
        }
        Ok(())
    }
}
impl View {
    pub(super) unsafe fn check_for_long_click(&self, delay: i64, x: f32, y: f32,
        classification: i32) -> Result<(), CallbackFailure> {
        let pending = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.view_flags & (0x200000 | 0x40000000) == 0 { return Ok(()); }
            fields.has_performed_long_press = false;
            Arc::clone(fields.pending_check_for_long_press.get_or_insert_with(|| {
                Arc::new_cyclic(|same| CheckForLongPress {
                    same: same.clone(),
                    view: self.self_reference.clone(),
                    token: native_handler_runtime::CallbackToken::new(),
                    fields: Mutex::new(LongPressFields {
                        attach_count: 0, x: 0.0, y: 0.0, pressed: false, classification: 0,
                    }),
                })
            }))
        };
        let attach_count = self.window_attach_count();
        let pressed = self.is_pressed();
        {
            let mut fields = pending.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            *fields = LongPressFields { attach_count, x, y, pressed, classification };
        }
        self.inherited_view().reference()?.post_queued_action(pending, delay)?; // Original boolean is ignored.
        Ok(())
    }
    /// Original removeLongPressCallback keeps the same Runnable field after removal.
    pub(super) fn remove_long_press_callback(&self) -> Result<(), CallbackFailure> {
        let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_check_for_long_press.clone();
        if let Some(pending) = pending { self.inherited_view().reference()?.remove_queued_action(pending.as_ref())?; }
        Ok(())
    }
    pub(super) fn remove_long_press_callback_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_check_for_long_press.clone();
        if let Some(pending) = pending { read.remove_queued_action(pending.as_ref())?; }
        Ok(())
    }
    #[inline(always)]
    unsafe fn perform_long_click_at<O: ViewObject + ?Sized>(&self, receiver: &O, x: f32, y: f32)
        -> Result<bool, CallbackFailure> {
        self.perform_long_click_at_shared(receiver.as_view_object(), x, y)
    }
    #[inline(never)]
    unsafe fn perform_long_click_at_shared(&self, receiver: &dyn ViewObject, x: f32, y: f32)
        -> Result<bool, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).long_click_x = x;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).long_click_y = y;
        let handled = receiver.perform_long_click()?;
        // Normal-only reset, matching the original overload's failure prefix.
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).long_click_x = f32::NAN;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).long_click_y = f32::NAN;
        Ok(handled)
    }
    /// Original View.performLongClick's listener/context-menu/tooltip/haptic order.
    /// # Safety
    /// Same original UI receiver and listener/source through failure and release.
    #[inline(always)]
    pub unsafe fn perform_long_click_super<O: ViewObject + ?Sized>(&self, receiver: &O) -> Result<bool, CallbackFailure> {
        self.perform_long_click_super_shared(receiver.as_view_object())
    }
    #[inline(never)]
    unsafe fn perform_long_click_super_shared(&self, receiver: &dyn ViewObject) -> Result<bool, CallbackFailure> {
        let x = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).long_click_x;
        let y = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).long_click_y;
        receiver.send_accessibility_event(2)?;
        let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .long_click_listener.clone();
        let mut handled = false;
        let mut haptic = true;
        if let Some(listener) = listener {
            let root = listener.source_root()?;
            let view = self.reference()?;
            let result = (|| {
                handled = listener.on_long_click(&view)?;
                if handled { haptic = listener.on_long_click_use_default_haptic_feedback(&view)?; }
                Ok::<_, CallbackFailure>(())
            })();
            // Keep tuple drop order on success as well as on failure; closures
            // alone do not specify the order of independently captured values.
            let _guard = (view, listener, root);
            result?;
        }
        if !handled {
            let point = (!x.is_nan() && !y.is_nan()).then_some([x, y]);
            handled = unsafe { self.show_context_menu(point)? };
        }
        if !handled && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & super::tooltip::TOOLTIP != 0 {
            handled = unsafe { self.show_long_click_tooltip(x, y)? };
        }
        if handled && haptic { self.perform_haptic_feedback(0, 0)?; }
        Ok(handled)
    }

}

impl View {
    pub(crate) fn on_unhandled_key_event(&self, _event: &KeyEvent) -> Result<bool, CallbackFailure> {
        if self.has_unhandled_key_listener() {
            return Err(construction::unpaired("actual registered View.OnUnhandledKeyEventListener callback"));
        }
        Ok(false)
    }
}
impl ViewGroup {
    pub(super) unsafe fn dispatch_key_pre_ime(&self, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        let flags = self.view.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags;
        if flags & (2 | 0x10) == (2 | 0x10) {
            let view = self.view.reference()?;
            return view.allocation()?.on_key_pre_ime(event.key_code(), event);
        }
        if let Some(child) = self.focused_child()? {
            if child.view().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags & 0x10 != 0 {
                return child.allocation()?.dispatch_key_event_pre_ime(event);
            }
        }
        Ok(false)
    }
    pub(super) unsafe fn dispatch_unhandled_key(&self, event: &KeyEvent) -> Result<Option<ViewReference>, CallbackFailure> {
        if !self.view.has_unhandled_key_listener()
            && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).child_unhandled_key_listeners <= 0 {
            return Ok(None);
        }
        // This original virtual key-dispatch entry accepts the same receiver
        // once. The private ordered-list helper only borrows that acceptance.
        let receiver = self.view.reference()?;
        if let Some(ordered) = receiver.with_read(|read| self.build_ordered_child_list(read))? {
            let result = (|| {
                for index in (0..ordered.size()).rev() {
                    if let Some(consumer) = ordered.with_child(index, |child| child.dispatch_unhandled_key_event(event))? {
                        return Ok(Some(consumer));
                    }
                }
                Ok(None)
            })();
            // Original finally clears the original shared list even after an error.
            ordered.clear();
            if let Some(consumer) = result? { return Ok(Some(consumer)); }
        } else {
            let count = self.child_count();
            for index in (0..count).rev() {
                if let Some(consumer) = self.with_child_at(index, |child| {
                    child.ok_or_else(native_throwable_sdk::null_pointer_failure)?.dispatch_unhandled_key_event(event)
                })? { return Ok(Some(consumer)); }
            }
        }
        if self.view.on_unhandled_key_event(event)? { return self.view.reference().map(Some); }
        Ok(None)
    }
}

impl View {
    /// Original View.requestRectangleOnScreen(rectangle, immediate): each parent receives the
    /// rectangle in its child's content coordinates, then it moves into the parent's.
    /// # Safety
    /// Same original hierarchy on its UI owner through every parent callback RETURN.
    pub unsafe fn request_rectangle_on_screen(&self, rectangle: [i32; 4], immediate: bool)
        -> Result<bool, CallbackFailure> {
        let Some(mut parent) = self.parent()? else { return Ok(false); };
        let mut child = self.reference()?;
        let mut position = rectangle.map(|value| value as f32);
        let mut scrolled = false;
        loop {
            let mut rect = position.map(|value| value as i32);
            scrolled |= parent.request_child_rectangle_on_screen(&child, &mut rect, immediate)?;
            let Some(parent_view) = parent.field_view() else { break; };
            let [dx, dy] = child.view().content_offset_in_parent().map(|offset| offset as f32);
            position = [position[0] + dx, position[1] + dy, position[2] + dx, position[3] + dy];
            child = parent_view.reference()?;
            match parent_view.parent()? { Some(next) => parent = next, None => break }
        }
        Ok(scrolled)
    }
    /// Original View.onKeyPreIme superclass body.
    /// # Safety
    /// Same original hierarchy/event/source until RETURN.
    pub unsafe fn on_key_pre_ime_super(&self, _code:i32, _event:&KeyEvent)->Result<bool,CallbackFailure>{Ok(false)}
}
