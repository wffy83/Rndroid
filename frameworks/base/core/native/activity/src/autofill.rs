// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Activity-owned AutofillClientController state used by its lifecycle.
//! A non-null/compat-enabled AutofillManager branch needs the actual Context fetcher;
//! it is not inferred from absent Native code or supplied with a successful no-op.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity::{ActivityApplication, ActivityBase, ActivityBaseReference};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

pub(super) struct AutofillClientController {
    activity: Weak<ActivityBase>,
    fields: Mutex<Fields>,
}
struct Fields {
    last_autofill_id: i32,
    reset_needed: bool,
    ignore_first_resume_pause: bool,
    // Original nullable mAutofillPopupWindow. Its show producer is not admitted
    // by the Home pointer query/hide path; a present value is never fake-hidden.
    popup_window: Option<native_application_abi::LocalFieldValue>,
}

impl AutofillClientController {
    pub(super) fn on_activity_created(&self, state: &crate::native_bundle_object::BundleReference)
        -> Result<(), CallbackFailure> {
        let reset_needed = state.get_boolean("@android:autofillResetNeeded", false)?;
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).reset_needed = reset_needed;
        let last_id = state.get_int("android:lastAutofillId", i32::MAX / 2)?;
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).last_autofill_id = last_id;
        let reset_needed = self.fields.lock().unwrap_or_else(|error| error.into_inner()).reset_needed;
        if reset_needed { return Err(unpaired("AutofillManager.onCreate")); }
        Ok(())
    }
    pub(super) fn on_save_instance_state(&self, state: &crate::native_bundle_object::BundleReference)
        -> Result<(), CallbackFailure> {
        let last_id = self.fields.lock().unwrap_or_else(|error| error.into_inner()).last_autofill_id;
        state.put_int(Some("android:lastAutofillId"), last_id)?;
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).reset_needed {
            state.put_boolean(Some("@android:autofillResetNeeded"), true)?;
            return Err(unpaired("AutofillManager.onSaveInstanceState"));
        }
        Ok(())
    }
    pub(super) fn next_autofill_id(&self) -> i32 {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        if fields.last_autofill_id == i32::MAX - 1 {
            fields.last_autofill_id = i32::MAX / 2;
        }
        fields.last_autofill_id = fields.last_autofill_id.wrapping_add(1);
        fields.last_autofill_id
    }

    fn new(activity: &ActivityBaseReference) -> Arc<Self> {
        Arc::new(Self { activity: Arc::downgrade(&activity.0), fields: Mutex::new(Fields {
            // View.LAST_APP_AUTOFILL_ID, not a newly invented zero ID.
            last_autofill_id: i32::MAX / 2, reset_needed: false,
            ignore_first_resume_pause: false, popup_window: None }) })
    }

    fn activity(&self) -> Result<ActivityBaseReference, CallbackFailure> {
        self.activity.upgrade().map(ActivityBaseReference)
            .ok_or_else(|| unpaired("released Activity's AutofillClientController"))
    }

    pub(super) fn on_activity_attached(&self, application: &dyn ActivityApplication)
        -> Result<(), CallbackFailure> {
        // This original call only copies the SAME nullable options reference from the
        // actual Application into the attached Context. It does not query a manager.
        let options = application.autofill_options()?;
        self.activity()?.0.context.set_autofill_options(options)
    }

    pub(super) fn on_activity_started(&self) -> Result<(), CallbackFailure> {
        if !self.fields.lock().unwrap_or_else(|error| error.into_inner()).reset_needed {
            return Ok(());
        }
        Err(unpaired("AutofillManager.onVisibleForAutofill"))
    }

    pub(super) fn on_activity_resumed(&self) -> Result<(), CallbackFailure> {
        // enableAutofillCompatibilityIfNeeded occurs BEFORE testing resetNeeded.
        let options = self.activity()?.0.context.autofill_options()?;
        if options.as_ref().map_or(false, |options| options.compat_mode_enabled) {
            return Err(unpaired("Context AutofillManager lookup/enableCompatibilityMode"));
        }
        let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        if fields.reset_needed && !fields.ignore_first_resume_pause {
            return Err(unpaired("Activity current focus/AutofillManager.notifyViewEntered"));
        }
        Ok(())
    }

    pub(super) fn on_activity_perform_resume(&self, followed_by_pause: bool)
        -> Result<(), CallbackFailure> {
        let ignored = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if !fields.reset_needed { return Ok(()); }
            fields.ignore_first_resume_pause = followed_by_pause;
            fields.ignore_first_resume_pause
        };
        if ignored && debug() {
            // Original DEBUG only evaluates the controller's Object.toString on this
            // reached branch. Do not substitute Activity metadata or a pointer string.
            return Err(unpaired("AutofillClientController DEBUG Object.toString/Log.v"));
        }
        Ok(())
    }

    pub(super) fn on_activity_paused(&self) -> Result<(), CallbackFailure> {
        let ignore = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if !fields.reset_needed { return Ok(()); }
            fields.ignore_first_resume_pause
        };
        if !ignore {
            return Err(unpaired("Activity current focus/AutofillManager.notifyViewExited"));
        }
        if debug() {
            return Err(unpaired("AutofillClientController DEBUG Object.toString/Log.v"));
        }
        self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .ignore_first_resume_pause = false;
        Ok(())
    }

    pub(super) fn on_activity_destroyed(&self) -> Result<(), CallbackFailure> {
        // Preserve the original short-circuit: isFinishing is read before resetNeeded.
        let callback = self.activity()?.paired_callback()?;
        // The original Activity.isFinishing invocation is virtual. Both actual callers
        // are the paired owner's synchronous superclass/performDestroy path.
        if unsafe { callback.is_finishing()? }
            && self.fields.lock().unwrap_or_else(|error| error.into_inner()).reset_needed {
            return Err(unpaired("AutofillManager.onActivityFinishing"));
        }
        Ok(())
    }

    pub(super) fn on_activity_stopped(&self,
        intent: Option<&Arc<Mutex<crate::native_intent::ParcelledIntent>>>,
        _changing_configurations: bool) -> Result<(), CallbackFailure> {
        // The resetNeeded branch precedes every Intent dereference and uses the real
        // manager. It must not consult restoration keys first or expire a fake response.
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).reset_needed {
            return Err(unpaired("AutofillManager.onInvisibleForAutofill"));
        }
        let Some(intent) = intent else { return Ok(()); };
        // Original short-circuit: the second key is inspected only when the first exists.
        if has_restore_extra(intent, RESTORE_SESSION_TOKEN)?
            && has_restore_extra(intent, RESTORE_CROSS_ACTIVITY)? {
            return Err(unpaired("AutofillManager.onPendingSaveUi/restoreSaveUi receiver"));
        }
        Ok(())
    }

    pub(super) fn on_activity_finish(&self,
        intent: Option<&Arc<Mutex<crate::native_intent::ParcelledIntent>>>)
        -> Result<(), CallbackFailure> {
        // The original Intent null/hasExtra guard is independent of resetNeeded.
        let Some(intent) = intent else { return Ok(()); };
        if has_restore_extra(intent, RESTORE_SESSION_TOKEN)? {
            return Err(unpaired("AutofillManager.onPendingSaveUi/restoreSaveUi receiver"));
        }
        Ok(())
    }
}

const RESTORE_SESSION_TOKEN: &str = "android.view.autofill.extra.RESTORE_SESSION_TOKEN";
const RESTORE_CROSS_ACTIVITY: &str = "android.view.autofill.extra.RESTORE_CROSS_ACTIVITY";

fn has_restore_extra(intent: &Arc<Mutex<crate::native_intent::ParcelledIntent>>, name: &str)
    -> Result<bool, CallbackFailure> {
    // This is Intent.hasExtra's original mExtras delegation after the short Intent field
    // borrow has ended. No Sync-only type validator or consumer-side key mask is used.
    let extras = intent.lock().unwrap_or_else(|error| error.into_inner()).extras.clone();
    extras.map_or(Ok(false), |extras| extras.contains_key(Some(name)))
}

// The original class's static final DEBUG captures liblog policy once, not once per
// event or Activity. This is its own class state, not a second Activity/manager cache.
fn debug() -> bool {
    static DEBUG: once_cell::sync::OnceCell<bool> = once_cell::sync::OnceCell::new();
    *DEBUG.get_or_init(|| crate::native_log_output::is_loggable("autofill_client", 3))
}

impl ActivityBaseReference {
    pub(super) fn autofill_controller(&self) -> Arc<AutofillClientController> {
        let mut controller = self.0.autofill_controller.lock()
            .unwrap_or_else(|error| error.into_inner());
        controller.get_or_insert_with(|| {
            // First class use initializes the original static DEBUG before its instance.
            let _ = debug();
            AutofillClientController::new(self)
        }).clone()
    }
}

impl crate::native_autofill_manager_reference::AutofillClient for AutofillClientController {
    fn is_fill_ui_showing(&self) -> Result<bool, CallbackFailure> {
        let popup = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .popup_window.clone();
        match popup {
            None => Ok(false),
            Some(_popup) => Err(unpaired("AutofillPopupWindow.isShowing")),
        }
    }
    fn request_hide_fill_ui(&self) -> Result<bool, CallbackFailure> {
        let popup = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .popup_window.clone();
        match popup {
            None => Ok(false),
            // Original dismissal must succeed before clearing the field.
            Some(_popup) => Err(unpaired("AutofillPopupWindow.dismiss")),
        }
    }
    fn component_name(&self) -> Result<crate::native_intent::Utf16ComponentName, CallbackFailure> {
        let activity = self.activity()?;
        let component = activity.component_name().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(crate::native_intent::Utf16ComponentName::from_utf16(
            component.package_name().to_utf16_vec(), component.class_name().to_utf16_vec()))
    }
    fn activity_reference(&self) -> Result<native_application_abi::Reference, CallbackFailure> {
        // A getter/active escape retains the original component/image. The Context's
        // inward controller reference itself does not create Context -> Activity cycles.
        Ok(self.activity()?.paired_callback()?.as_reference())
    }
}

#[derive(Debug)]
struct AutofillUnpaired(&'static str);
impl std::fmt::Display for AutofillUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Native Activity has not paired the original {} receiver", self.0)
    }
}
impl std::error::Error for AutofillUnpaired {}
fn unpaired(method: &'static str) -> CallbackFailure {
    CallbackFailure::new(AutofillUnpaired(method))
}

