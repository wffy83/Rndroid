// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Activity.java's two-level lifecycle callback dispatch, not a replacement lifecycle owner.
use crate::native_activity::ActivityBaseReference;
use crate::native_application::ActivityLifecycleCallback;
use native_application_abi::{ActivityEvent, Reference};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

impl ActivityBaseReference {
    /// The real Activity callback list preserves duplicate registrations.
    pub fn register_activity_lifecycle_callbacks(&self,
        callback: Arc<dyn ActivityLifecycleCallback>) {
        self.0.lifecycle_callbacks.lock().unwrap_or_else(|error| error.into_inner())
            .push(callback);
    }

    /// Removes the first default Object.equals identity; an in-flight snapshot remains live.
    pub fn unregister_activity_lifecycle_callbacks(&self, observer: &Arc<dyn ActivityLifecycleCallback>) {
        let removed = {
            let mut callbacks = self.0.lifecycle_callbacks.lock()
                .unwrap_or_else(|error| error.into_inner());
            callbacks.iter().position(|callback| Arc::ptr_eq(callback, observer))
                .map(|index| callbacks.remove(index))
        };
        drop(removed);
    }

    /// Runs the original Application/local ordering. The local snapshot is taken at its
    /// original point, so registration during the preceding Application dispatch is visible.
    /// # Safety
    /// activity is this same base's paired derived object; state is the original borrowed
    /// Bundle object. Both leases and callback code remain live throughout synchronous calls.
    pub(in crate::native_activity) unsafe fn dispatch_activity_lifecycle_callbacks(&self, event: ActivityEvent,
        activity: &Reference, mut state: Option<&mut Reference>) -> Result<(), CallbackFailure> {
        use ActivityEvent::*;
        let application_first = matches!(event, PreCreated | Created | PreStarted | Started
            | PreResumed | Resumed | PrePaused | PreStopped | PreSaveInstanceState
            | PreDestroyed | ConfigurationChanged);
        let reverse = matches!(event, PrePaused | Paused | PostPaused | PreStopped | Stopped
            | PostStopped | PreSaveInstanceState | SaveInstanceState | PostSaveInstanceState
            | PreDestroyed | Destroyed | PostDestroyed);

        if application_first {
            self.dispatch_application_callbacks(event, activity, state.as_deref_mut())?;
        }
        let callbacks = self.0.lifecycle_callbacks.lock()
            .unwrap_or_else(|error| error.into_inner()).clone();
        if reverse {
            for callback in callbacks.iter().rev() {
                callback.dispatch(event, activity, state.as_deref_mut())?;
            }
        } else {
            for callback in &callbacks { callback.dispatch(event, activity, state.as_deref_mut())?; }
        }
        if !application_first {
            self.dispatch_application_callbacks(event, activity, state)?;
        }
        Ok(())
    }

    unsafe fn dispatch_application_callbacks(&self, event: ActivityEvent,
        activity: &Reference, state: Option<&mut Reference>) -> Result<(), CallbackFailure> {
        let application = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .application.clone();
        match application {
            Some(application) => application.dispatch_activity_lifecycle_callbacks(event, activity, state),
            // Activity.java handles an early configuration notification before mApplication
            // assignment specially. Other lifecycle calls retain their real null failure.
            None if event == ActivityEvent::ConfigurationChanged => Ok(()),
            None => Err(native_throwable_sdk::null_pointer_failure()),
        }
    }
}
