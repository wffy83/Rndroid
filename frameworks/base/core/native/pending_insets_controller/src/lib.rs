// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/PendingInsetsController.java
// Copyright (C) 2019 The Android Open Source Project

//! Original PendingInsetsController pending requests, dummy state and replay.
//! Its fields remain separate from the attached InsetsController. No requests
//! are posted, reordered, snapshotted or treated as a second Insets authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_insets_controller::{InsetsController, ControllableInsetsChangedListener,
    ControllerReference, ControlLoggingListenerReference};
use crate::native_insets_state::InsetsState;
use crate::native_pending_insets_controller_reference::PendingInsetsControllerReference;
use std::sync::{Arc, Mutex};

const KEEP_BEHAVIOR: i32 = -1;
const DEFAULT_VISIBLE: i32 = !8;
#[derive(Clone, Copy)]
enum Request { Show(i32), Hide(i32) }
struct Fields {
    requests: Vec<Request>,
    appearance: i32,
    appearance_mask: i32,
    behavior: i32,
    animations_disabled: bool,
    replayed: Option<Arc<InsetsController>>,
    listeners: Vec<Option<Arc<dyn ControllableInsetsChangedListener>>>,
    caption_height: i32,
    logging_listener: Option<ControlLoggingListenerReference>,
    requested_visible_types: i32,
}

/// This original pending controller, including the same constructor-created dummy State.
pub struct PendingInsetsController {
    dummy_state: Arc<Mutex<InsetsState>>,
    fields: Mutex<Fields>,
}
impl PendingInsetsController {
    /// Original field initialization, before any DecorView constructor-body callbacks.
    pub fn new() -> Arc<Self> {
        Arc::new(Self { dummy_state: Arc::new(Mutex::new(InsetsState::new())),
            fields: Mutex::new(Fields { requests: Vec::new(), appearance: 0,
                appearance_mask: 0, behavior: KEEP_BEHAVIOR, animations_disabled: false,
                replayed: None, listeners: Vec::new(), caption_height: 0,
                logging_listener: None, requested_visible_types: DEFAULT_VISIBLE }) })
    }
    /// Same allocation for View's inward interface, without depending back on this full crate.
    pub fn reference(self: &Arc<Self>) -> PendingInsetsControllerReference {
        unsafe { PendingInsetsControllerReference::from_original_instance(self.clone()) }
    }
    /// Owner-only type interpretation of the same allocation, never a state clone.
    pub fn from_reference(reference: &PendingInsetsControllerReference) -> Arc<Self> {
        reference.original_instance().clone().downcast::<Self>()
            .expect("leaf producer retains actual PendingInsetsController")
    }
    fn replayed(&self) -> Option<Arc<InsetsController>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replayed.clone()
    }
    /// Original show either delegates immediately or commits request then requested mask.
    /// # Safety
    /// Same original main owner and complete View/Root/component/image retained.
    pub unsafe fn show(&self, types: i32) -> Result<(), CallbackFailure> {
        if let Some(controller) = self.replayed() { controller.show_from_api(types) }
        else {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.requests.push(Request::Show(types));
            fields.requested_visible_types |= types;
            Ok(())
        }
    }
    /// Original hide's pending request and requested mask, with no early visibility override.
    /// # Safety
    /// Same actual main owner and full component/image through delegated callbacks.
    pub unsafe fn hide(&self, types: i32) -> Result<(), CallbackFailure> {
        if let Some(controller) = self.replayed() { controller.hide_from_api(types) }
        else {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.requests.push(Request::Hide(types));
            fields.requested_visible_types &= !types;
            Ok(())
        }
    }
    /// Pending appearance and mask accumulate independently until replay.
    /// # Safety
    /// Same main owner and complete View/Root/image through any actual Host call.
    pub unsafe fn set_system_bars_appearance(&self, appearance: i32, mask: i32)
        -> Result<(), CallbackFailure> {
        if let Some(controller) = self.replayed() {
            controller.set_system_bars_appearance(appearance, mask)
        } else {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.appearance = (fields.appearance & !mask) | (appearance & mask);
            fields.appearance_mask |= mask;
            Ok(())
        }
    }
    /// Requested appearance, delegated only after actual attachment.
    pub fn system_bars_appearance(&self) -> i32 {
        match self.replayed() { Some(controller) => controller.system_bars_appearance(),
            None => self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).appearance }
    }
    /// Original caption setter always updates this pending member, even after attachment.
    pub fn set_caption_insets_height(&self, height: i32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).caption_height = height;
    }
    /// Same requested behavior or immediate delegated Host setter.
    /// # Safety
    /// Same original main owner and complete component/image through any callbacks.
    pub unsafe fn set_system_bars_behavior(&self, behavior: i32) -> Result<(), CallbackFailure> {
        if let Some(controller) = self.replayed() { controller.set_system_bars_behavior(behavior) }
        else {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).behavior = behavior;
            Ok(())
        }
    }
    /// KEEP_BEHAVIOR maps to the original BEHAVIOR_DEFAULT (1).
    pub fn system_bars_behavior(&self) -> i32 {
        match self.replayed() {
            Some(controller) => controller.system_bars_behavior(),
            None => match self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).behavior {
                KEEP_BEHAVIOR => 1, behavior => behavior,
            },
        }
    }
    /// Same original animation-disable member or actual attached controller field.
    pub fn set_animations_disabled(&self, disabled: bool) {
        if let Some(controller) = self.replayed() { controller.set_animations_disabled(disabled); }
        else { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animations_disabled = disabled; }
    }
    /// Always returns this same dummy State, including after replayAndAttach.
    pub fn state(&self) -> Arc<Mutex<InsetsState>> { self.dummy_state.clone() }
    /// Same pending/default mask or attached controller query.
    pub fn requested_visible_types(&self) -> i32 {
        match self.replayed() { Some(controller) => controller.requested_visible_types(),
            None => self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).requested_visible_types }
    }
    /// Append precedes the immediate pending-instance callback; a null callback
    /// therefore throws only after its original list entry has been committed.
    /// # Safety
    /// `source` is the actual whole caller component/image, retained through
    /// synchronous callback, possible escape and final release on the main owner.
    pub unsafe fn add_on_controllable_insets_changed_listener(self: &Arc<Self>,
        listener: Option<Arc<dyn ControllableInsetsChangedListener>>, source: Reference)
        -> Result<(), CallbackFailure> {
        if let Some(controller) = self.replayed() {
            return controller.add_on_controllable_insets_changed_listener(listener);
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .listeners.push(listener.clone());
        let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reference = ControllerReference::from_pending(self.reference(), source);
        listener.on_controllable_insets_changed(&reference, 0)
    }
    /// Original ArrayList.remove uses the argument's equals and removes the first match.
    /// # Safety
    /// Same main owner/component/image through listener equality and release.
    pub unsafe fn remove_on_controllable_insets_changed_listener(&self,
        listener: Option<&dyn ControllableInsetsChangedListener>) -> Result<(), CallbackFailure> {
        if let Some(controller) = self.replayed() {
            return controller.remove_on_controllable_insets_changed_listener(listener);
        }
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).listeners.len();
        for index in 0..count {
            let existing = self.listener(index)?;
            let equal = match (listener, existing.as_ref()) {
                (None, None) => true,
                (Some(listener), Some(existing)) => listener.equals(existing.as_ref())?,
                _ => false,
            };
            if equal {
                let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .listeners.remove(index);
                drop(old);
                break;
            }
        }
        Ok(())
    }
    /// Same original nullable logging listener; only normal replay clears this member.
    pub fn set_system_driven_insets_animation_logging_listener(&self,
        listener: Option<ControlLoggingListenerReference>) {
        if let Some(controller) = self.replayed() {
            controller.set_system_driven_insets_animation_logging_listener(listener);
        } else {
            let old = std::mem::replace(&mut self.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).logging_listener, listener);
            drop(old);
        }
    }
    fn listener(&self, index: usize)
        -> Result<Option<Arc<dyn ControllableInsetsChangedListener>>, CallbackFailure> {
        let (listener, length) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.listeners.get(index).cloned(), fields.listeners.len())
        };
        listener.ok_or_else(|| index_failure(index, length))
    }
    /// Original replayAndAttach reads each live field/list entry at its original
    /// point. Callback failure leaves the pending prefix and prevents resets/attachment.
    /// # Safety
    /// Same actual main owner and complete Decor/Root/component/image through all callbacks.
    pub unsafe fn replay_and_attach(&self, controller: &Arc<InsetsController>)
        -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).behavior != KEEP_BEHAVIOR {
            let behavior = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).behavior;
            controller.set_system_bars_behavior(behavior)?;
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).appearance_mask != 0 {
            let (appearance, mask) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.appearance, fields.appearance_mask)
            };
            controller.set_system_bars_appearance(appearance, mask)?;
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).caption_height != 0 {
            let height = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).caption_height;
            controller.set_caption_insets_height(height)?;
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).animations_disabled {
            controller.set_animations_disabled(true);
        }
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).requests.len();
        for index in 0..count {
            let (request, length) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.requests.get(index).copied(), fields.requests.len())
            };
            match request.ok_or_else(|| index_failure(index, length))? {
                Request::Show(types) => controller.show_from_api(types)?,
                Request::Hide(types) => controller.hide_from_api(types)?,
            }
        }
        let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).listeners.len();
        for index in 0..count {
            controller.add_on_controllable_insets_changed_listener(self.listener(index)?)?;
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).logging_listener.is_some() {
            let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .logging_listener.clone();
            controller.set_system_driven_insets_animation_logging_listener(listener);
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).requests.clear();
        let old_listeners = std::mem::take(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).listeners);
        drop(old_listeners);
        let old_logging = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.behavior = KEEP_BEHAVIOR;
            fields.appearance = 0;
            fields.appearance_mask = 0;
            fields.animations_disabled = false;
            fields.logging_listener.take()
        };
        drop(old_logging);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .requested_visible_types = DEFAULT_VISIBLE;
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replayed, Some(controller.clone()));
        drop(old);
        // Caption height is deliberately NOT reset by the original method.
        Ok(())
    }
    /// Original detach clears only the replayed-controller reference.
    pub fn detach(&self) {
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replayed.take();
        drop(old);
    }
}
fn index_failure(index: usize, length: usize) -> CallbackFailure {
    native_throwable_sdk::index_out_of_bounds_message(Some(&
        format!("Index {index} out of bounds for length {length}").to_utf16_vec()))
}
