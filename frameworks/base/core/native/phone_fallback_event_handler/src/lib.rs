// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/PhoneFallbackEventHandler.java
// Copyright (C) 2008 The Android Open Source Project

//! Original PhoneFallbackEventHandler's selected ordinary-key policy path.
//! Media, call, camera and search actions retain their explicit unpaired boundary.
use crate::native_audio_manager_client::AudioManagerForView;
use native_handler_runtime::CallbackFailure;
use crate::native_key_event::KeyEvent;
use crate::native_view::ViewBinding;
use crate::native_view_context::ViewContext;
use std::sync::{Arc, Mutex};

/// One original policy object per Root, with its OWN Context and AudioManager
/// slot. It does not use ViewRootImpl's separate mView-Context audio cache.
pub struct PhoneFallbackEventHandler {
    context: Arc<dyn ViewContext>,
    view: Mutex<Option<ViewBinding>>,
    audio_manager: Mutex<Option<Arc<dyn AudioManagerForView>>>,
}
impl PhoneFallbackEventHandler {
    /// Original constructor only stores its incoming Context after null fields.
    pub fn new(context: Arc<dyn ViewContext>) -> Self {
        Self { context, view: Mutex::new(None), audio_manager: Mutex::new(None) }
    }
    /// Original mView assignment. The same allocation is owned directly;
    /// Root already owns this handler's original Context. No field subscription
    /// is needed to keep a second copy of the same View and Context alive.
    pub fn set_view(&self, value: Option<ViewBinding>) {
        let old = std::mem::replace(&mut *self.view.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), value);
        drop(old); // actual class/owner retirement never runs under storage
    }
    fn audio_manager(&self) -> Result<Arc<dyn AudioManagerForView>, CallbackFailure> {
        if self.audio_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            let manager = self.context.audio_manager()?;
            let retired = std::mem::replace(&mut *self.audio_manager.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), manager);
            drop(retired);
        }
        self.audio_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original receiver lookup precedes the AudioManager method's key-code
    /// and uptime reads. It does not perform the Root navigation-repeat query.
    /// # Safety
    /// Same original UI Root/Context/event and independent source through RETURN.
    pub unsafe fn pre_dispatch_key_event(&self, event: &KeyEvent) -> Result<(), CallbackFailure> {
        let manager = self.audio_manager()?;
        manager.pre_dispatch_key_event(event.key_code(), i32::MIN)
    }
    /// Original ordinary-key/default branch after the real state query/update.
    /// # Safety
    /// Same original UI Root/View/event and full source through callback/CF release.
    pub unsafe fn dispatch_key_event(&self, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        let action = event.action();
        let code = event.key_code();
        let value = self.view.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = value.rooted()?;
        let state = view.view().key_dispatcher_state();
        if action != 0 { if let Some(state) = state { state.handle_up_event(event)?; } }
        match code {
            24 | 25 | 164 => {
                if action != 0 && event.is_canceled() { return Ok(true); }
                Err(unpaired("PhoneFallbackEventHandler actual volume-key action"))
            }
            79 | 85 | 86 | 87 | 88 | 89 | 90 | 126 | 127 | 130 | 222 =>
                Err(unpaired("PhoneFallbackEventHandler actual media-key action")),
            5 | 27 => Err(unpaired("PhoneFallbackEventHandler actual call/camera policy")),
            84 if action == 0 => Err(unpaired("PhoneFallbackEventHandler actual SEARCH policy")),
            _ => Ok(false),
        }
    }
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
