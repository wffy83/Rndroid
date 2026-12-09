// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Activity.attach over the actual launch objects, before Record publication.
use crate::native_activity::{ActivityApplication, ActivityBaseReference, ActivityCallbackReference,
    ActivityMainThread, Instrumentation};
use crate::native_configuration::ConfigurationReference;
use crate::native_context_theme_wrapper::{BaseContext, BaseContextReference};
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::MainQueueLocalLease;
use crate::native_phone_window::{PhoneWindow, PhoneWindowReference};
use std::sync::{Arc, Mutex};

/// Original attach arguments. Nullable fields must come from the Launch/Record producer;
/// neither this base nor H substitutes defaults for a missing sender/Parcelable reader.
pub struct ActivityAttachData {
    /// Actual createActivityContext result, before its outer Activity is published.
    pub context: Arc<dyn BaseContext>,
    /// The original attached ActivityThread main-owner lease.
    pub main_thread: MainQueueLocalLease<dyn ActivityMainThread>,
    /// Same default or selected Instrumentation created by that ActivityThread.
    pub instrumentation: Arc<Instrumentation>,
    /// Original launch Activity token, preserving nullability.
    pub token: Option<binder::SpIBinder>,
    /// Launch record's original Activity identifier.
    pub ident: i32,
    /// Same actual derived Application selected by LoadedApk.makeApplication.
    pub application: Arc<dyn ActivityApplication>,
    /// Launch Intent allocation, not a reconstructed component-only Intent.
    pub intent: Arc<Mutex<crate::native_intent::ParcelledIntent>>,
    /// ActivityInfo produced at the original launch Parcelable boundary.
    pub info: Arc<crate::native_package_manager_internal_client::ResolvedActivity>,
    /// Nullable label loaded from that actual ActivityInfo.
    pub title: Option<Vec<u16>>,
    /// Original nullable embedded parent Activity, not a synthetic root.
    pub parent: Option<ActivityCallbackReference>,
    /// Nullable original embedded Activity identifier.
    pub embedded_id: Option<Vec<u16>>,
    /// Original retained non-configuration result, if supplied by the launch record.
    pub last_non_configuration_instances: Option<std::sync::Arc<crate::native_activity::ActivityNonConfiguration>>,
    /// Original launch configuration allocation.
    pub configuration: ConfigurationReference,
    /// Original nullable launch referrer.
    pub referrer: Option<Vec<u16>>,
    /// Nullable original VoiceInteractor Binder endpoint.
    pub voice_interactor: Option<binder::SpIBinder>,
    /// Same preserved Window, only when the original relaunch producer supplies one.
    pub preserved_window: Option<PhoneWindowReference>,
    /// Inward binding to the launch record's real configuration callback.
    pub activity_config_callback: crate::native_view_root_impl::ActivityConfigCallbackBinding,
    /// Original nullable assist token.
    pub assist_token: Option<binder::SpIBinder>,
    /// Original nullable shareable Activity token.
    pub shareable_activity_token: Option<binder::SpIBinder>,
}

impl ActivityBaseReference {
    /// Original ActivityThread3732 setOuterContext point. This keeps the inward projection
    /// of the once-created component; it neither attaches mBase nor publishes r.activity.
    /// # Safety
    /// callback is this factory base's once-created same-component capability.
    pub unsafe fn set_as_outer_context(&self, callback: &ActivityCallbackReference,
        context: &Arc<dyn BaseContext>) -> Result<(), CallbackFailure> {
        let activity_context = self.window_context_for(callback);
        let outer: Arc<dyn crate::native_context_theme_wrapper::ActivityOuterContext> = activity_context;
        context.set_outer_activity(Arc::downgrade(&outer));
        Ok(())
    }

    pub(super) fn window_context_for(&self, callback: &ActivityCallbackReference)
        -> Arc<crate::native_activity::window_context::ActivityWindowContext> {
        let mut slot = self.0.window_context.lock().unwrap_or_else(|error| error.into_inner());
        slot.get_or_insert_with(|| crate::native_activity::window_context::ActivityWindowContext::new(self, callback)).clone()
    }
    /// # Safety
    /// callback is this factory's once-created same-component capability on the actual
    /// main owner. Launch retains it until the original later r.activity assignment.
    pub unsafe fn attach(&self, callback: &ActivityCallbackReference, data: ActivityAttachData,
        feature_resources: &crate::native_window::DefaultFeatureResources)
        -> Result<(), CallbackFailure> {
        let argument = BaseContextReference::for_activity(data.context.clone(), callback.as_reference());
        callback.attach_base_context(Some(&argument))?;
        self.attach_fragment_host(|| data.context.application_target_sdk())?;
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .activity_info = Some(data.info.clone());

        let activity_context = self.window_context_for(callback);
        let context: Arc<dyn crate::native_window::WindowContext> = activity_context;
        let phone = PhoneWindow::new_main(&context, feature_resources,
            data.preserved_window.as_ref(), data.activity_config_callback.clone())?;
        // mWindow is committed before callback setters/private factory/early attributes.
        // An APP callback failure keeps that same Window and its original mutation prefix.
        let resident = MainQueueLocalLease::from_main_rc(phone.clone());
        // Same original physical mWindow transport, issued before any Decor
        // can escape. Phone/Decor keep only this weak binding resident.
        phone.bind_payload(resident.inward_binding())?;
        let old = self.0.window.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(resident);
        drop(old);
        let window = phone.window_owner();
        window.set_window_controller_callback(Some(self.0.window_controller.clone()));
        window.set_callback(Some(callback.window_callback_reference().inward_binding()));
        window.set_on_window_dismissed_callback(Some(callback.window_dismissed_reference().inward_binding()));
        phone.layout_inflater().set_private_factory(callback.factory2_reference().inward_binding());
        if data.info.activity_soft_input_mode != 0 {
            window.set_soft_input_mode(data.info.activity_soft_input_mode)?;
        }
        if data.info.activity_ui_options != 0 { phone.set_ui_options(data.info.activity_ui_options); }
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .ui_thread = Some(native_thread_client::Thread::current());

        // Independent original field writes do not hold a Rust field lock while resolving
        // the Intent, calling another owner or eventually invoking APP callbacks.
        {
            let mut fields = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner());
            fields.main_thread = Some(data.main_thread.inward_binding());
            fields.instrumentation = Some(data.instrumentation);
            fields.token = data.token;
            fields.assist_token = data.assist_token;
            fields.shareable_activity_token = data.shareable_activity_token;
            fields.ident = data.ident;
            fields.application = Some(data.application.clone());
            fields.intent = Some(data.intent.clone());
            fields.referrer = data.referrer;
        }
        let component = data.intent.lock().unwrap_or_else(|error| error.into_inner()).value.component.clone();
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).component = component.clone();
        let title = data.title.map(crate::native_spannable::PlainText::from_owned);
        let old = {
            let mut fields = self.0.attachment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let old = std::mem::replace(&mut fields.title, title);
            fields.parent = data.parent.as_ref().map(ActivityCallbackReference::inward_binding);
            fields.embedded_id = data.embedded_id;
            fields.last_non_configuration_instances = data.last_non_configuration_instances;
            old
        };
        drop(old);
        if data.voice_interactor.is_some() {
            return Err(unpaired("VoiceInteractor saved-reference/new-constructor receiver"));
        }
        let supplied_manager = data.context.clone().window_manager()?;
        let token = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).token.clone();
        let name = component.ok_or_else(native_throwable_sdk::null_pointer_failure)?.flatten_to_string();
        window.set_window_manager(Some(supplied_manager.owner()), token, Some(name),
            data.info.flags & 0x0200 != 0, || self.0.context.window_manager().map(|manager| manager.owner()))?;
        if let Some(parent) = &data.parent {
            let parent = parent.base_reference();
            let parent_window = parent.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone();
            let container = parent_window.as_ref().map(|window| window.borrow_on_owner().window_owner());
            window.set_container(container.as_ref());
            // Embedded Activity parent/root lifetime and getActivityToken delegation are
            // not proven by a temporary borrowed parent. Do not claim this branch closed.
            return Err(unpaired("embedded Activity parent lifetime/token delegation"));
        }
        {
            let mut fields = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner());
            fields.window_manager = window.window_manager_owner();
            fields.window_config_callback = Some(data.activity_config_callback);
        }
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .current_configuration = Some(data.configuration);
        window.set_color_mode(data.info.activity_color_mode)?;
        window.set_prefer_minimal_post_processing(data.info.flags & 0x02000000 != 0)?;
        self.autofill_controller().on_activity_attached(data.application.as_ref())?;
        self.0.context.set_content_capture_options(data.application.content_capture_options()?)
    }

    /// Original attached mMainThread getter for real Framework receivers. No replacement
    /// mAppThread Binder is constructed; invocation stays on that original main owner.
    /// # Safety
    /// This attached Activity is accessed on its actual main owner.
    pub unsafe fn application_thread(&self) -> Result<binder::SpIBinder, CallbackFailure> {
        let binding = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .main_thread.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // CURRENT retains the original AT and its strong main capability throughout the
        // process. Promote that same capability locally, never a token/current lookup.
        let main = binding.rooted().ok_or_else(||
            unpaired("retired attached ActivityThread main capability"))?;
        Ok(main.borrow_on_owner().application_thread())
    }

    /// Activity.recreate schedules a later transaction on the attached ActivityThread.
    /// The caller retains the Activity and its component through scheduling.
    pub(in crate::native_activity) fn recreate(&self) -> Result<(), CallbackFailure> {
        let (main, token) = {
            let fields = self.0.attachment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.parent.is_some() {
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &"Can only be called on top-level activity".encode_utf16().collect::<Vec<_>>())));
            }
            (fields.main_thread.clone(), fields.token.clone())
        };
        let main = main.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !native_handler_runtime::Looper::is_current_main_thread() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Must be called from main thread".encode_utf16().collect::<Vec<_>>())));
        }
        let main = main.rooted().ok_or_else(|| unpaired("retired attached ActivityThread main capability"))?;
        // The attached ActivityThread has the process main Looper checked above.
        unsafe { main.borrow_on_owner().schedule_relaunch_activity(token.as_ref()) }
    }
}
#[derive(Debug)]
struct AttachUnpaired(&'static str);
impl std::fmt::Display for AttachUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Activity.attach has not paired {}", self.0)
    }
}
impl std::error::Error for AttachUnpaired {}
fn unpaired(receiver: &'static str) -> CallbackFailure { CallbackFailure::new(AttachUnpaired(receiver)) }
