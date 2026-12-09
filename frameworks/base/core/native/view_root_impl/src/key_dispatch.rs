// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same Root's original key consumers and lazily cached AudioManager.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_input_event::InputEvent;
use crate::native_key_event::KeyEvent;
use crate::native_rect::Rect;

pub(super) struct UnhandledKeyManager {
    dispatched: bool,
    captured: crate::native_sparse_array::SparseArray<Weak<crate::native_view::View>>,
    current_receiver: Option<Weak<crate::native_view::View>>,
}
impl UnhandledKeyManager {
    pub(super) fn new() -> Self { Self { dispatched: true, captured: crate::native_sparse_array::SparseArray::new(), current_receiver: None } }
}
impl ViewRootImpl {
    pub(super) unsafe fn perform_focus_navigation(&self, root: &ViewReference, key: &KeyEvent)
        -> Result<bool, CallbackFailure> {
        let (direction, sound) = match (key.key_code(), key.has_no_modifiers()) {
            (21, true) => (17, 1), // FOCUS_LEFT
            (19, true) => (33, 2), // FOCUS_UP
            (22, true) => (66, 3), // FOCUS_RIGHT
            (20, true) => (130, 4), // FOCUS_DOWN
            (61, true) => (2, 4), // FOCUS_FORWARD
            (61, false) if key.has_modifiers(1)? => (1, 2), // FOCUS_BACKWARD
            _ => return Ok(false),
        };
        let Some(focused) = root.find_focus()? else {
            return unsafe { root.allocation()?.restore_default_focus() };
        };
        let next = unsafe { focused.view().focus_search(direction)? };
        if let Some(next) = next.filter(|next| !next.same_instance(&focused)) {
            let mut previous = focused.with_read(|read| unsafe { focused.allocation()?.focused_rectangle(read) })?;
            if let Some(group) = root.allocation()?.inherited_group() {
                group.offset_descendant_rect_to_my_coords(focused.view(), &mut previous)?;
                group.offset_rect_into_descendant_coords(next.view(), &mut previous)?;
            }
            let [left, top, right, bottom] = previous;
            let previous = Rect { left, top, right, bottom };
            if unsafe { next.allocation()?.request_focus(direction, Some(&previous))? } {
                let sound = if key.repeat_count() > 0 { sound + 4 } else { sound };
                unsafe { self.play_root_sound_effect(sound)? };
                return Ok(true);
            }
        }
        unsafe { root.allocation()?.dispatch_unhandled_move(&focused, direction) }
    }

    pub(super) fn pre_dispatch_root_key(&self, event: &KeyEvent) -> Result<(), CallbackFailure> {
        self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_receiver = None;
        if event.action() == 1 {
            let code = event.key_code();
            let index = self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .captured.index_of_key(code);
            if index >= 0 {
                let slot = self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .captured.value_at_compacted(index)?;
                let receiver=match slot {
                    crate::native_sparse_array::SparseValue::Null=>None,
                    crate::native_sparse_array::SparseValue::Value(receiver)=>Some(receiver),
                    crate::native_sparse_array::SparseValue::Deleted=>return Err(native_throwable_sdk::class_cast_message(Some(
                        &"java.lang.Object cannot be cast to java.lang.ref.WeakReference".to_utf16_vec()))),
                };
                self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_receiver = receiver;
                // Original valueAt assignment precedes removeAt. Removal marks
                // DELETED/mGarbage, preserving mSize until its next original GC gate.
                let retired = self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .captured.remove_at(index);
                drop(retired?);
            }
        }
        Ok(())
    }
    pub(super) unsafe fn pre_view_dispatch_root_key(&self, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dispatched = false;
        if self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_receiver.is_none() {
            let code = event.key_code();
            let mut manager = self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            manager.current_receiver = manager.captured.get(code);
        }
        let current = self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_receiver.clone();
        if let Some(current) = current {
            let target = current.upgrade();
            if event.action() == 1 {
                self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_receiver = None;
            }
            if let Some(target) = target {
                if target.is_attached_to_window() {
                    target.reference()?.view().on_unhandled_key_event(event)?;
                }
            }
            return Ok(true); // Original consumes even an expired captured target.
        }
        Ok(false)
    }
    pub(super) unsafe fn dispatch_root_unhandled_key(&self, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        if self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dispatched { return Ok(false); }
        native_trace_client::trace_begin(8, Some("UnhandledKeyEvent dispatch"));
        let result = (|| {
            self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dispatched = true;
            let view = self.live_view()?;
            let consumer = view.allocation()?.dispatch_unhandled_key_event(event)?;
            if event.action() == 0 {
                let code = event.key_code();
                if let Some(consumer) = consumer.as_ref().filter(|_| !KeyEvent::is_modifier_key(code)) {
                    let weak = Arc::downgrade(consumer.view());
                    // Delegate the original keys/value-array growth and partial
                    // OOME prefix to the one SparseArray owner, not a VRI map.
                    let retired = self.unhandled_key_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .captured.put(code, weak);
                    drop(retired?);
                }
            }
            Ok(consumer.is_some())
        })();
        native_trace_client::trace_end(8);
        result
    }
    unsafe fn key_audio_manager(&self) -> Result<Arc<dyn crate::native_audio_manager_client::AudioManagerForView>, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.is_none() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"getAudioManager called when there is no mView".to_utf16_vec())));
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).audio_manager.is_none() {
            let view = self.live_view()?;
            let context = view.view().context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let manager = context.audio_manager()?;
            let retired = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).audio_manager, manager);
            drop(retired);
            // Original publication precedes this query; a failing query leaves
            // the cached manager and previous navigation-repeat flag in place.
            let manager = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).audio_manager.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let enabled = manager.navigation_repeat_sound_effects_enabled()?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fast_scroll_sound_effects_enabled = enabled;
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).audio_manager.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(super) unsafe fn play_root_sound_effect(&self, effect: i32) -> Result<(), CallbackFailure> {
        let display = self.display.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if display.flags() & (1 << 10) != 0 { return Ok(()); } // FLAG_TOUCH_FEEDBACK_DISABLED.
        self.check_thread()?;
        let result = (|| {
            let manager = self.key_audio_manager()?;
            let repeats = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fast_scroll_sound_effects_enabled;
            if repeats && (5..=8).contains(&effect) {
                return manager.play_sound_effect(crate::native_view::sound_effect::next_navigation_repeat_audio_effect(), -2);
            }
            let audio_effect = match effect { 0 => 0, 4 | 8 => 2, 1 | 5 => 3, 3 | 7 => 4, 2 | 6 => 1,
                _ => return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &format!("unknown effect id {effect} not defined in android.view.SoundEffectConstants").to_utf16_vec()))),
            };
            manager.play_sound_effect(audio_effect, -2)
        })();
        match result {
            Err(failure) if native_throwable_sdk::has_catch_membership(&failure, native_throwable_sdk::CatchMembership::IllegalState) => {
                // Java evaluates the tag argument before Throwable.toString.
                let tag = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag.clone();
                let mut message = "FATAL EXCEPTION when attempting to play sound effect: ".to_utf16_vec();
                message.extend(native_throwable_sdk::callback_failure_to_string(&failure)?);
                let _written = native_log_println::println_buffer(crate::native_log_output::MAIN, 6, &tag, &message);
                native_throwable_sdk::print_callback_failure(&failure)
            }
            other => other,
        }
    }
}

impl ViewRootImpl {
    pub(super) unsafe fn ensure_touch_mode(&self,in_touch:bool)->Result<bool,CallbackFailure>{
        let attach=self.attach_info.get().expect("original AttachInfo assigned");
        if attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_touch_mode==in_touch{return Ok(false);}
        // This original input acceptance retains the same canonical Root once,
        // after the unchanged scalar gate and before WMS/observer callbacks.
        let owned=self.rooted().owned()?;
        let result=(||{
            let manager=crate::native_window_manager_global::get_window_manager_service_platform().map_err(|failure|match failure{
                crate::native_window_manager_global_client::Error::Binder(status)=>native_binder_failure_sdk::status_to_callback_failure(status),
                crate::native_window_manager_global_client::Error::Animation(failure)=>failure,
            })?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            manager.set_in_touch_mode(in_touch,ConfigurationRoot::display_id(self)?)
        })();
        if let Err(failure)=result {
            if native_binder_death::is_remote_callback_failure(&failure){
                return Err(native_throwable_sdk::runtime_exception_declared_cause("java.lang.RuntimeException",&failure));
            }
            return Err(failure);
        }
        self.ensure_touch_mode_locally(&owned,in_touch)
    }
    pub(super) unsafe fn check_leaving_touch_mode_key(&self,event:&KeyEvent)->Result<bool,CallbackFailure>{
        if !self.attach_info.get().expect("original AttachInfo assigned").fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).in_touch_mode{return Ok(false);}
        if !matches!(event.action(),0|2){return Ok(false);}
        if event.flags()&4!=0{return Ok(false);}
        if event.has_no_modifiers() && matches!(event.key_code(),19|20|21|22|23|92|93|122|123|61|62|66){
            return self.ensure_touch_mode(false);
        }
        let device_id = event.device_id();
        let device = crate::native_input_manager_global::device_for_key_character_map(device_id)?
            .ok_or_else(|| native_throwable_sdk::runtime_exception_declared_message(
                "android.view.KeyCharacterMap$UnavailableException",
                Some(&format!("Could not load key character map for device {device_id}").to_utf16_vec())))?;
        if device.mapped_unicode_character(event.key_code(), KeyEvent::normalize_meta_state(event.meta_state())) > 0 {
            self.ensure_touch_mode(false)?;
        }
        Ok(false)
    }
}
