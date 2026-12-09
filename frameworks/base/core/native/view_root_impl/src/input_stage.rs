// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewRootImpl.java
// Copyright (C) 2006 The Android Open Source Project

//! ViewRootImpl's original seven InputStage classes, base processing and
//! AsyncInputStage's same-device deferral list. The concrete onProcess bodies
//! and their setView constructor/writer remain in this same Root owner. Only
//! original event gates are paired here; not-yet-reached input bodies fail explicitly.
//! A resident Stage points inward; an escaped/queued callback must retain the
//! actual Root independently, not keep a permanent Root -> Stage -> Root cycle.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use input_queue::{QueuedInputEvent, DEFERRED, FINISHED, FINISHED_HANDLED};

#[derive(Clone, Copy)]
pub(super) enum Kind { NativePreIme, ViewPreIme, Ime, EarlyPostIme, NativePostIme, ViewPostIme, Synthetic }
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::NativePreIme => "NativePreImeInputStage", Self::ViewPreIme => "ViewPreImeInputStage",
            Self::Ime => "ImeInputStage", Self::EarlyPostIme => "EarlyPostImeInputStage",
            Self::NativePostIme => "NativePostImeInputStage", Self::ViewPostIme => "ViewPostImeInputStage",
            Self::Synthetic => "SyntheticInputStage",
        }
    }
}
#[derive(Default)]
struct AsyncFields { head: Option<Arc<QueuedInputEvent>>, tail: Option<Arc<QueuedInputEvent>>, length: i32 }
struct AsyncInputStage { counter: Vec<u16>, fields: Mutex<AsyncFields> }

pub(super) struct InputStage {
    root: Weak<ViewRootImpl>,
    next: Option<Arc<InputStage>>,
    kind: Kind,
    asynchronous: Option<AsyncInputStage>,
    synthetic: Option<synthetic::SyntheticMembers>,
}
impl InputStage {
    pub(super) unsafe fn new(root: &Arc<ViewRootImpl>, kind: Kind, next: Option<Arc<Self>>,
        trace_counter: Option<Vec<u16>>) -> Result<Arc<Self>, CallbackFailure> {
        let synthetic = if matches!(kind, Kind::Synthetic) {
            Some(synthetic::SyntheticMembers::new(root)?)
        } else { None };
        Ok(Arc::new(Self { root: Arc::downgrade(root), next, kind, synthetic,
            asynchronous: trace_counter.map(|counter| AsyncInputStage {
                counter, fields: Mutex::new(AsyncFields::default()) }) }))
    }
    fn root(&self) -> Arc<ViewRootImpl> {
        self.root.upgrade().expect("active stage has the original complete Root source")
    }
    pub(super) unsafe fn deliver(self: &Arc<Self>, q: Arc<QueuedInputEvent>) -> Result<(), CallbackFailure> {
        if q.flags() & FINISHED != 0 { self.forward(q) }
        else if self.should_drop_input_event(&q)? { self.finish(q, false) }
        else {
            if native_trace_client::is_tag_enabled(8) {
                let name = format!("{} id=0x{:x}", self.kind.name(), q.event()?.id() as u32);
                native_trace_client::trace_begin(8, Some(&name));
            }
            let result = self.process(&q);
            native_trace_client::trace_end(8);
            self.apply(q, result?)
        }
    }
    unsafe fn process(self: &Arc<Self>, q: &Arc<QueuedInputEvent>) -> Result<i32, CallbackFailure> {
        let root = self.root();
        match self.kind {
            Kind::NativePreIme => root.process_native_pre_ime_input(self, q),
            Kind::ViewPreIme => root.process_view_pre_ime_input(q),
            Kind::Ime => root.process_ime_input(self, q),
            Kind::EarlyPostIme => root.process_early_post_ime_input(q),
            Kind::NativePostIme => root.process_native_post_ime_input(self, q),
            Kind::ViewPostIme => root.process_view_post_ime_input(self, q),
            Kind::Synthetic => root.process_synthetic_input(q),
        }
    }
    unsafe fn apply(&self, q: Arc<QueuedInputEvent>, result: i32) -> Result<(), CallbackFailure> {
        match result {
            3 if self.asynchronous.is_some() => {
                q.add_flags(DEFERRED);
                self.asynchronous.as_ref().expect("same AsyncInputStage").enqueue(q);
                Ok(())
            }
            0 => self.forward(q),
            1 => self.finish(q, true),
            2 => self.finish(q, false),
            value => Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("Invalid result: {value}").to_utf16_vec()))),
        }
    }
    pub(super) unsafe fn finish(&self, q: Arc<QueuedInputEvent>, handled: bool) -> Result<(), CallbackFailure> {
        q.add_flags(FINISHED);
        if handled { q.add_flags(FINISHED_HANDLED); }
        self.forward(q)
    }
    pub(super) unsafe fn forward(&self, q: Arc<QueuedInputEvent>) -> Result<(), CallbackFailure> {
        match &self.asynchronous {
            Some(asynchronous) => asynchronous.forward(self, q),
            None => self.deliver_to_next(q),
        }
    }
    unsafe fn deliver_to_next(&self, q: Arc<QueuedInputEvent>) -> Result<(), CallbackFailure> {
        if matches!(self.kind, Kind::Synthetic) && q.flags() & input_queue::RESYNTHESIZED == 0 {
            let event = q.event()?;
            if event.event().as_any().is::<crate::native_motion_event::MotionEvent>() {
                let source = event.source();
                if source & 4 != 0 || source & 16 != 0 {
                    // Original handled-event cancellation is a separate real
                    // synthesizer consumer. Do not forward while silently
                    // omitting it when future input stages become implemented.
                    return Err(window_focus::unpaired(
                        "SyntheticInputStage handled trackball/joystick cancellation is not implemented"));
                }
            }
        }
        if matches!(self.kind, Kind::ViewPostIme) {
            let root = self.root();
            let unbuffered = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .unbuffered_input_dispatch;
            if unbuffered {
                let event = q.event()?;
                if let Some(motion) = event.event().as_any().downcast_ref::<crate::native_motion_event::MotionEvent>() {
                    if motion.is_touch_event() && is_terminal_input_event(&event) {
                        root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                            .unbuffered_input_dispatch = false;
                        root.schedule_consume_batched_input()?;
                    }
                }
            }
        }
        match &self.next {
            Some(next) => next.deliver(q),
            None => self.root().finish_input_event(q),
        }
    }
    pub(super) unsafe fn on_window_focus_changed(&self, focus: bool) -> Result<(), CallbackFailure> {
        if let Some(synthetic) = &self.synthetic { synthetic.on_window_focus_changed(focus)?; }
        if let Some(next) = &self.next { next.on_window_focus_changed(focus)?; }
        Ok(())
    }
    pub(super) unsafe fn on_detached_from_window(&self) -> Result<(), CallbackFailure> {
        if let Some(synthetic) = &self.synthetic { synthetic.on_detached_from_window()?; }
        if let Some(next) = &self.next { next.on_detached_from_window()?; }
        Ok(())
    }
    // Preserve original branch-local live field reads and short-circuiting.
    // Their storage guards must end before the following event virtual getter.
    #[allow(clippy::blocks_in_conditions)]
    pub(super) unsafe fn should_drop_input_event(&self, q: &QueuedInputEvent) -> Result<bool, CallbackFailure> {
        let root = self.root();
        let removed = {
            let fields = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.view.is_none() || !fields.added
        };
        if removed {
            root.log_input_event("Dropping event due to root view being removed: ", &q.event()?);
            return Ok(true);
        }
        let has_focus = root.attach_info.get().expect("original AttachInfo field").has_window_focus
            .load(Ordering::Relaxed);
        let reason = if !has_focus && !q.event()?.is_from_source(2) && !root.is_autofill_ui_showing()? {
            "no window focus"
        } else if root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).stopped {
            "window is stopped"
        } else if {
            let ambient = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_ambient_mode;
            // No Root guard crosses an event virtual getter. Retain the
            // original short-circuit/order rather than snapshotting all fields.
            ambient && !q.event()?.is_from_source(1)
        } {
            "non-button event in ambient mode"
        } else if {
            let paused = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paused_for_transition;
            paused && !is_back(&q.event()?)
        } {
            "paused for transition"
        } else { return Ok(false); };
        let event = q.event()?;
        if is_terminal_input_event(&event) {
            event.event().cancel();
            root.log_input_event(&format!("Cancelling event ({reason}):"), &q.event()?);
            Ok(false)
        } else {
            root.log_input_event(&format!("Dropping event ({reason}):"), &q.event()?);
            Ok(true)
        }
    }
}

impl AsyncInputStage {
    fn enqueue(&self, q: Arc<QueuedInputEvent>) {
        let (count, retired_tail) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &fields.tail {
                None => fields.head = Some(q.clone()),
                Some(tail) => tail.set_next(Some(q.clone())),
            }
            let old = fields.tail.replace(q);
            fields.length = fields.length.wrapping_add(1);
            (fields.length, old)
        };
        drop(retired_tail);
        native_trace_client::trace_counter_utf16(4, Some(&self.counter), i64::from(count));
    }
    fn dequeue(&self, q: &Arc<QueuedInputEvent>, prev: Option<&Arc<QueuedInputEvent>>) {
        let (count, retired_head, retired_tail) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let old_head = match prev {
                None => std::mem::replace(&mut fields.head, q.next()),
                Some(prev) => { prev.set_next(q.next()); None },
            };
            let old_tail = if fields.tail.as_ref().map_or(false, |tail| Arc::ptr_eq(tail, q)) {
                std::mem::replace(&mut fields.tail, prev.cloned())
            } else { None };
            q.set_next(None);
            fields.length = fields.length.wrapping_sub(1);
            (fields.length, old_head, old_tail)
        };
        drop(retired_head); drop(retired_tail);
        native_trace_client::trace_counter_utf16(4, Some(&self.counter), i64::from(count));
    }
    unsafe fn forward(&self, stage: &InputStage, q: Arc<QueuedInputEvent>) -> Result<(), CallbackFailure> {
        q.clear_flags(DEFERRED);
        let mut current = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).head.clone();
        if current.is_none() { return stage.deliver_to_next(q); }
        let device = q.event()?.event().device_id();
        let mut prev = None;
        let mut blocked = false;
        while let Some(curr) = &current {
            if Arc::ptr_eq(curr, &q) { break; }
            if !blocked && device == curr.event()?.event().device_id() { blocked = true; }
            prev = current.clone();
            current = curr.next();
        }
        if blocked {
            if current.is_none() { self.enqueue(q); }
            return Ok(());
        }
        if let Some(curr) = &current {
            let next = curr.next();
            self.dequeue(&q, prev.as_ref());
            current = next;
        }
        stage.deliver_to_next(q)?;
        // No stage/Root field guard crosses delivery. Reentrant calls see and
        // mutate the same live list; next/prev are the original local references.
        while let Some(curr) = current {
            if device == curr.event()?.event().device_id() {
                if curr.flags() & DEFERRED != 0 { break; }
                let next = curr.next();
                self.dequeue(&curr, prev.as_ref());
                stage.deliver_to_next(curr)?;
                current = next;
            } else {
                let next = curr.next();
                prev = Some(curr);
                current = next;
            }
        }
        Ok(())
    }
}

fn is_back(event: &crate::native_input_event::InputEventReference) -> bool {
    event.event().as_any().downcast_ref::<crate::native_key_event::KeyEvent>()
        .map_or(false, |key| key.key_code() == 4)
}
fn is_terminal_input_event(event: &crate::native_input_event::InputEventReference) -> bool {
    if let Some(key) = event.event().as_any().downcast_ref::<crate::native_key_event::KeyEvent>() {
        key.action() == 1
    } else {
        let action = event.event().as_any().downcast_ref::<crate::native_motion_event::MotionEvent>()
            .expect("original InputConsumer Key/Motion event domain").action();
        action == 1 || action == 3 || action == 10
    }
}
impl ViewRootImpl {
    fn log_input_event(&self, prefix: &str, event: &crate::native_input_event::InputEventReference) {
        let tag = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tag.clone();
        let mut text = prefix.to_utf16_vec();
        if let Some(key) = event.event().as_any().downcast_ref::<crate::native_key_event::KeyEvent>() {
            text.extend(key.to_string_utf16());
        } else {
            text.extend(event.event().as_any().downcast_ref::<crate::native_motion_event::MotionEvent>()
                .expect("original received event domain").to_string_utf16());
        }
        let _written = native_log_println::println_buffer(crate::native_log_output::SYSTEM, 5, &tag, &text);
    }
}
