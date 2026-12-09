// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Activity's original default back method reference and checker. The registered inward
//! object does not close an Rc cycle; every outward or active callback roots the same
//! factory component using its one existing capability, including before publication.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity::{ActivityBaseReference, ActivityCallbackBinding, ActivityCallbackReference};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

struct DefaultBackCallback(ActivityCallbackBinding);
impl crate::native_phone_window::SystemBackCallback for DefaultBackCallback {
    fn is_animation_callback(&self) -> bool { false }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let _activity = self.0.retain()?;
        // This original method-reference has no Object.toString override. Its Native
        // implementation-form name and identity belong to this allocation, not Activity,
        // a fresh callback wrapper, or an invented Java synthetic lambda class.
        Ok(format!("{}@{:x}", std::any::type_name::<Self>(), self as *const Self as usize)
            .to_utf16_vec())
    }
    fn retain_activity(&self) -> Result<native_application_abi::SourceLease, CallbackFailure> {
        Ok(self.0.retain()?.source_lease())
    }
    unsafe fn on_back_invoked(&self) -> Result<(), CallbackFailure> {
        // Original Activity.onBackInvoked: ATMS decides between moving the task to back,
        // an organizer intercept and RequestFinishCallback.requestFinish.
        let activity = self.0.retain()?;
        let base = activity.base_reference();
        let callback = crate::native_activity_task_manager_framework::request_finish_callback::
            BnRequestFinishCallback::new_binder(RequestFinishCallback {
                activity: self.0.clone(), handler: base.handler().clone() },
            binder::BinderFeatures::default());
        let callback = callback.as_binder();
        crate::native_activity_task_manager_framework::activity_client::ActivityClient::get_instance()
            .on_back_pressed(base.activity_token().as_ref(), Some(&callback))?;
        // isTaskRoot() && AutofillClientController.onActivityBackPressed(mIntent). That
        // controller acts only for EXTRA_RESTORE_SESSION_TOKEN, so the pure task-root query
        // is reached only when the restore branch could run; both are unpaired there.
        let intent = base.launch_intent();
        let restore = match intent {
            Some(intent) => {
                let intent = intent.lock().unwrap_or_else(|error| error.into_inner());
                match intent.extras.as_ref() {
                    Some(extras) => extras.contains_key(
                        Some("android.view.autofill.extra.RESTORE_SESSION_TOKEN"))?,
                    None => false,
                }
            }
            None => false,
        };
        if restore { return Err(CallbackFailure::new(BackPressedReceiverUnpaired)); }
        Ok(())
    }
}

/// Original Activity.RequestFinishCallback: a weak Activity reference and its mHandler.
struct RequestFinishCallback {
    activity: ActivityCallbackBinding,
    handler: native_handler_runtime::Handler,
}
impl binder::Interface for RequestFinishCallback {}
impl crate::native_activity_task_manager_framework::request_finish_callback::IRequestFinishCallback
    for RequestFinishCallback {
    fn request_finish(&self) -> binder::Result<()> {
        use crate::native_handler_runtime_owner::{CallbackToken, HandlerError, MessageOptions};
        // activity.mHandler.post(activity::finishAfterTransition); the weak reference is
        // resolved on the Activity's own thread, where a released Activity posts nothing.
        let handler = unsafe { crate::native_handler_runtime_owner::handler_from_owned_native_handle(
            self.handler.clone().into_owned_native_handle()) };
        match handler.typed(Arc::new(FinishAfterTransition)).send(self.activity.clone(),
            MessageOptions { callback_token: Some(CallbackToken::new()), ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(_) => Err(binder::StatusCode::UNKNOWN_ERROR.into()),
        }
    }
}

struct FinishAfterTransition;
impl crate::native_handler_runtime_owner::TypedEventDispatcher<ActivityCallbackBinding> for FinishAfterTransition {
    fn dispatch(&self, _: ActivityCallbackBinding) { unreachable!("original fallible finishAfterTransition"); }
    fn try_dispatch(&self, activity: ActivityCallbackBinding)
        -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        let result = (|| {
            let Some(activity) = activity.try_retain()? else { return Ok(()); };
            // Original Activity.finishAfterTransition.
            unsafe { activity.base_reference().finish_after_transition(&activity) }
        })();
        result.map_err(|failure| unsafe {
            crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(failure.into_owned_handle())
        })
    }
}

impl ActivityBaseReference {
    pub(super) fn predictive_back_enabled(&self) -> Result<bool, CallbackFailure> {
        // Original Activity.onCreate and Root's checker share this class slot and
        // policy. Clone the actual attached Context facet, not a fresh adapter.
        let context = self.0.window_context.lock().unwrap_or_else(|error| error.into_inner())
            .clone().ok_or_else(|| CallbackFailure::new(BackContextUnpaired))?;
        crate::native_window_on_back_invoked_dispatcher::is_on_back_invoked_callback_enabled(
            Some(context.as_ref()))
    }

    /// # Safety
    /// The original Activity callback is executing on its component/PhoneWindow owner.
    pub(super) unsafe fn register_default_back_callback(&self, activity: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        let callback: Arc<dyn crate::native_phone_window::SystemBackCallback> =
            Arc::new(DefaultBackCallback(activity.inward_binding()));
        let old = self.0.destroy_fields.lock().unwrap_or_else(|error| error.into_inner())
            .default_back_callback.replace(callback.clone());
        drop(old);
        // Assignment precedes getOnBackInvokedDispatcher and remains after its failure.
        self.back_window()?.borrow_on_owner().register_system_back_callback(callback)
    }

    /// # Safety
    /// The original Activity destruction callback is on its PhoneWindow owner.
    pub(super) unsafe fn unregister_default_back_callback(&self) -> Result<(), CallbackFailure> {
        let callback = self.0.destroy_fields.lock().unwrap_or_else(|error| error.into_inner())
            .default_back_callback.clone();
        if let Some(callback) = callback {
            self.back_window()?.borrow_on_owner().unregister_system_back_callback(&callback)?;
            let old = self.0.destroy_fields.lock().unwrap_or_else(|error| error.into_inner())
                .default_back_callback.take();
            drop(old);
        }
        Ok(())
    }

    fn back_window(&self)
        -> Result<crate::native_handler_runtime_owner::MainQueueLocalLease<crate::native_phone_window::PhoneWindow>,
            CallbackFailure> {
        self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
                &"OnBackInvokedDispatcher are not available on non-visual activities"
                    .to_utf16_vec())))
    }
}

#[derive(Debug)]
struct BackPressedReceiverUnpaired;
impl std::fmt::Display for BackPressedReceiverUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Activity.onBackInvoked needs its original ActivityClient.onBackPressed receiver")
    }
}
impl std::error::Error for BackPressedReceiverUnpaired {}

#[derive(Debug)]
struct BackContextUnpaired;
impl std::fmt::Display for BackContextUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Activity.onCreate has no original attached Window Context")
    }
}
impl std::error::Error for BackContextUnpaired {}
