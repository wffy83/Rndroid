// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Activity's nonvirtual perform bodies over the factory's original base and component.
//! A virtual table return never substitutes for the original Framework super callback.
#[cfg(native_framework_libcore)]
use crate::{native_event_log_client, native_trace_client};
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity::{ActivityBaseReference, ActivityCallbackReference, ActivityNonConfiguration};
use native_application_abi::ActivityEvent;
use native_event_log_client::EventItem;
use native_handler_runtime::CallbackFailure;
use std::sync::{atomic::Ordering, Arc};

const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;

impl ActivityBaseReference {
    pub(in crate::native_activity) unsafe fn perform_user_leaving(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        callback.on_user_interaction()?;
        callback.on_user_leave_hint()
    }

    /// Original Activity retainNonConfigurationInstances suffix for inherited Activity hosts.
    /// The FragmentController visits its actual loader/fragment fields before the null test.
    /// # Safety
    /// `callback` belongs to this exact Activity on its original MAIN owner.
    pub unsafe fn retain_non_configuration_instances(&self, callback: &ActivityCallbackReference)
        -> Result<Option<Arc<ActivityNonConfiguration>>, CallbackFailure> {
        let activity = callback.retain_non_configuration_instance()?;
        let fragments = self.0.fragments.retain_non_configuration()?;
        let voice = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .voice_interactor.clone();
        if voice.is_some() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "VoiceInteractor.retainInstance requires its original Activity host")));
        }
        Ok((activity.is_some() || fragments.is_some())
            .then(|| Arc::new(ActivityNonConfiguration {
                activity: activity.map(|value| crate::native_handler_runtime_owner::MainQueueLocalLease::from_main_rc(
                    std::rc::Rc::new(value),
                )),
                fragments,
            })))
    }
    /// Original performTopResumedActivityChanged invokes the APP override before its
    /// event log. It is neither a full resume nor a writer of mResumed/mCalled.
    /// # Safety
    /// callback names this factory base's real component on its original callback owner.
    pub unsafe fn perform_top_resumed_activity_changed(&self,
        callback: &ActivityCallbackReference, is_top_resumed: bool, reason: Option<&[u16]>)
        -> Result<(), CallbackFailure> {
        callback.on_top_resumed_activity_changed(is_top_resumed)?;
        let ident = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).ident;
        let component = self.component()?;
        let items = [EventItem::Int32(ident), EventItem::String(component.class_name()),
            reason.map_or(EventItem::Null, EventItem::StringUtf16)];
        let tag = if is_top_resumed { 30064 } else { 30065 };
        let _ = native_event_log_client::write_event_array(tag, Some(&items));
        Ok(())
    }

    /// Original performCreate: both overloads converge here and only an actual non-null
    /// persistentState selects the two-argument APP override. No successful transport
    /// writes mCalled or substitutes Activity.onCreate's original superclass body.
    /// # Safety
    /// callback names the factory's same actual base/component on its original owner.
    pub unsafe fn perform_create(&self, callback: &ActivityCallbackReference,
        state: Option<&crate::native_bundle_object::BundleReference>,
        persistent_state: Option<&crate::native_persistable_bundle::PersistableBundle>)
        -> Result<(), CallbackFailure> {
        self.begin_perform_trace("performCreate")?;
        let activity = callback.as_reference();
        let mut state_reference = state.map(crate::native_bundle_object::BundleReference::as_reference);
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PreCreated, &activity,
            state_reference.as_mut())?;
        self.0.can_enter_picture_in_picture.store(true, Ordering::Relaxed);
        let windowing_mode = self.resources_configuration()?.window.windowing_mode;
        self.0.in_multi_window_mode.store(windowing_mode != 1 && windowing_mode != 0,
            Ordering::Relaxed);
        self.0.in_picture_in_picture_mode.store(windowing_mode == 2, Ordering::Relaxed);
        // Original getResources is evaluated again for this Boolean, not taken from a
        // cached H configuration or merged with the preceding virtual resource read.
        let resources = callback.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let dock = resources.boolean(native_system_resources_client::styleables::CONFIG_DOCKBIGOVERLAYWINDOWS)
            .map_err(crate::native_activity::resource_failure)?;
        self.0.should_dock_big_overlays.store(dock, Ordering::Relaxed);
        self.restore_current_permission_request(state)?;
        let start_time = native_handler_runtime::uptime_millis() as i64;
        callback.on_create(state, persistent_state)?;
        let duration = (native_handler_runtime::uptime_millis() as i64).wrapping_sub(start_time);
        self.write_lifecycle_event(30057, Some(&"performCreate".to_utf16_vec()),
            duration)?;
        self.0.transition_state.read_state(state)?;
        let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context: std::sync::Arc<dyn crate::native_window::WindowContext> = self.0.window_context.lock()
            .unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(|| perform_unpaired("attached Activity Window Context"))?;
        let no_display = window.borrow_on_owner().window().with_window_style(&context, |style|
            style.get_boolean_classified(native_system_resources_client::styleables::WINDOW_WINDOWNODISPLAY,
                false))?;
        self.0.visible_from_client.store(!no_display, Ordering::Relaxed);
        self.0.fragments.dispatch_activity_created()?;
        self.set_enter_activity_options()?;
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PostCreated, &activity,
            state_reference.as_mut())?;
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(())
    }

    /// Original performStart over the same base/component. The dynamic-linker warning
    /// branch remains explicitly incomplete, not a fabricated null warning or exception.
    /// # Safety
    /// callback is this same factory base/component on its original calling owner.
    pub unsafe fn perform_start(&self, callback: &ActivityCallbackReference,
        reason: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.begin_perform_trace("performStart")?;
        let activity = callback.as_reference();
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PreStarted, &activity, None)?;
        self.set_enter_activity_options()?;
        self.0.fragments.note_state_not_saved()?;
        self.0.called.store(false, Ordering::Relaxed);
        self.0.fragments.exec_pending_actions()?;
        let start_time = native_handler_runtime::uptime_millis() as i64;
        self.instrumentation()?.call_activity_on_start(callback)?;
        let duration = (native_handler_runtime::uptime_millis() as i64).wrapping_sub(start_time);
        self.write_lifecycle_event(30059, reason, duration)?;
        if !self.0.called.load(Ordering::Relaxed) {
            return Err(self.super_not_called("onStart")?);
        }
        self.0.fragments.dispatch_start()?;
        self.0.fragments.report_loader_start()?;
        let application = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .application.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if application.application_debuggable()? {
            // Original getDlWarning is evaluated only here. Neither source defaults nor
            // class metadata stand in for the attached ApplicationInfo flags or warning.
            return Err(perform_unpaired("debuggable Activity.getDlWarning/AlertDialog"));
        }
        struct AngleActivityContext<'a>(&'a crate::native_context_theme_wrapper::ContextThemeWrapper);
        impl crate::native_graphics_environment::AngleContext for AngleActivityContext<'_> {
            fn package_name(&self) -> Result<String, CallbackFailure> {
                self.0.package_name()
            }
            fn content_resolver(&self)
                -> Result<native_application_abi::ContentResolver, CallbackFailure> {
                self.0.content_resolver()
            }
            fn user_id(&self) -> Result<i32, CallbackFailure> { self.0.user_id() }
        }
        crate::native_graphics_environment::show_angle_in_use_dialog_box(
            &AngleActivityContext(&self.0.context))?;
        self.0.transition_state.enter_ready()?;
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PostStarted, &activity, None)?;
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(())
    }

    /// Original performResume including Instrumentation's actual prefix, invisible-UI
    /// warning/target gate and the independent onPostResume super-call check.
    /// # Safety
    /// callback is the same factory component/base pair on its original synchronous owner.
    pub unsafe fn perform_resume(&self, callback: &ActivityCallbackReference,
        followed_by_pause: bool, reason: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.begin_perform_trace("performResume")?;
        let activity = callback.as_reference();
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PreResumed, &activity, None)?;
        self.0.fragments.exec_pending_actions()?;
        let old_non_config = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .last_non_configuration_instances.take();
        drop(old_non_config);
        self.autofill_controller().on_activity_perform_resume(followed_by_pause)?;
        self.0.called.store(false, Ordering::Relaxed);
        let start_time = native_handler_runtime::uptime_millis() as i64;
        let instrumentation = self.instrumentation()?;
        instrumentation.call_activity_on_resume(self, callback)?;
        let duration = (native_handler_runtime::uptime_millis() as i64).wrapping_sub(start_time);
        self.write_lifecycle_event(30022, reason, duration)?;
        if !self.0.called.load(Ordering::Relaxed) {
            return Err(self.super_not_called("onResume")?);
        }
        if !self.0.visible_from_client.load(Ordering::Relaxed) && !self.is_finished() {
            let _ = crate::native_log_output::warning_record(crate::native_log_output::MAIN, "Activity",
                "An activity without a UI must call finish() before onResume() completes");
            if self.0.context.application_target_sdk()? > 22 {
                let message = format!("Activity {} did not call finish() prior to onResume() completing",
                    self.component()?.to_short_string());
                return Err(native_throwable_sdk::illegal_state_message(
                    Some(&message.to_utf16_vec())));
            }
        }
        self.0.called.store(false, Ordering::Relaxed);
        self.0.fragments.dispatch_resume()?;
        self.0.fragments.exec_pending_actions()?;
        callback.on_post_resume()?;
        if !self.0.called.load(Ordering::Relaxed) {
            return Err(self.super_not_called("onPostResume")?);
        }
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PostResumed, &activity, None)?;
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(())
    }

    /// Original attached Instrumentation shared with ActivityThread.
    pub fn instrumentation(&self) -> Result<std::sync::Arc<crate::native_activity::Instrumentation>, CallbackFailure> {
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).instrumentation.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(in crate::native_activity) unsafe fn perform_new_intent(&self, callback: &ActivityCallbackReference,
        intent: &native_application_abi::Reference) -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(1 << 5, Some("performNewIntent"));
        self.0.can_enter_picture_in_picture.store(true, Ordering::Relaxed);
        callback.on_new_intent(intent)?;
        native_trace_client::trace_end(1 << 5);
        Ok(())
    }

    fn restore_current_permission_request(&self,
        state: Option<&crate::native_bundle_object::BundleReference>) -> Result<(), CallbackFailure> {
        if let Some(state) = state {
            self.0.has_current_permissions_request.store(
                state.get_boolean("android:hasCurrentPermissionsRequest", false)?, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Original performRestoreInstanceState: actual virtual callback precedes managed
    /// dialogs. Only the persistent overload skips that suffix for a null saved Bundle.
    /// # Safety
    /// Same component/code and actual nullable state objects on the synchronous owner.
    pub unsafe fn perform_restore_instance_state(&self, callback: &ActivityCallbackReference,
        state: Option<&crate::native_bundle_object::BundleReference>,
        persistent: Option<&crate::native_persistable_bundle::PersistableBundle>, persistent_overload: bool)
        -> Result<(), CallbackFailure> {
        callback.on_restore_instance_state(state, persistent, persistent_overload)?;
        if !persistent_overload || state.is_some() { self.restore_managed_dialogs(state)?; }
        Ok(())
    }

    fn restore_managed_dialogs(&self, state: Option<&crate::native_bundle_object::BundleReference>)
        -> Result<(), CallbackFailure> {
        let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let dialogs = state.get_bundle("android:savedDialogs")?;
        match dialogs {
            None => Ok(()),
            Some(_dialogs) => Err(perform_unpaired("Activity.restoreManagedDialogs positive dialog state")),
        }
    }

    /// Original performSaveInstanceState around the actual derived callback. The persistent
    /// overload deliberately omits ActivityTransitionState.saveState, as in AOSP.
    /// # Safety
    /// Same main-local Activity/image and original state allocations survive all callbacks.
    pub unsafe fn perform_save_instance_state(&self, callback: &ActivityCallbackReference,
        state: &crate::native_bundle_object::BundleReference,
        persistent: Option<&crate::native_persistable_bundle::PersistableBundle>, persistent_overload: bool)
        -> Result<(), CallbackFailure> {
        let activity = callback.as_reference();
        let mut reference = state.as_reference();
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PreSaveInstanceState,
            &activity, Some(&mut reference))?;
        callback.on_save_instance_state(Some(state), persistent, persistent_overload)?;
        let dialogs = self.0.destroy_fields.lock().unwrap_or_else(|error| error.into_inner())
            .managed_dialogs.as_ref().map(Vec::len);
        if dialogs.map_or(false, |count| count > 0) {
            return Err(perform_unpaired("Activity.saveManagedDialogs positive Dialog state"));
        }
        if !persistent_overload { self.0.transition_state.save_state(state)?; }
        if self.0.has_current_permissions_request.load(Ordering::Relaxed) {
            state.put_boolean(Some("android:hasCurrentPermissionsRequest"), true)?;
        }
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PostSaveInstanceState,
            &activity, Some(&mut reference))
    }

    unsafe fn set_enter_activity_options(&self) -> Result<(), CallbackFailure> {
        let (options, window) = {
            let options = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
                .pending_options.take();
            let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone();
            (options, window)
        };
        // Java evaluates getActivityOptions (take/null) before entering TransitionState,
        // even when getWindow is null. Do not discard this original failure prefix.
        // Keep both actual leases until the entire synchronous call completes. No Record
        // field lookup or early options drop substitutes the original launch-local roots.
        let borrowed = window.as_ref().map(|window| window.borrow_on_owner());
        self.0.transition_state.set_enter_activity_options(borrowed, options)
    }

    /// Activity.java performPause, including the failure prefixes and target-SDK gate.
    /// Trace.traceEnd is the original normal-return suffix, not an invented finally.
    /// # Safety
    /// callback is this exact base's actual factory component, on its original owner.
    /// The caller retains that component/image for the whole synchronous invocation.
    pub unsafe fn perform_pause(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        self.begin_perform_trace("performPause")?;
        let activity = callback.as_reference();
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PrePaused, &activity, None)?;
        self.0.do_report_fully_drawn.store(false, Ordering::Relaxed);
        self.0.fragments.dispatch_pause()?;
        self.0.called.store(false, Ordering::Relaxed);
        let start_time = native_handler_runtime::uptime_millis() as i64;
        callback.on_pause()?;
        let duration = (native_handler_runtime::uptime_millis() as i64).wrapping_sub(start_time);
        self.write_lifecycle_event(30021, Some(&"performPause".to_utf16_vec()),
            duration)?;
        self.0.resumed.store(false, Ordering::Relaxed);
        if !self.0.called.load(Ordering::Relaxed)
            && self.0.context.application_target_sdk()? >= 9 {
            return Err(self.super_not_called("onPause")?);
        }
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PostPaused, &activity, None)?;
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(())
    }

    /// Original performRestart clears the same roots' stopped state before its
    /// Activity stopped predicate. No storage loan crosses a Window or APP callback.
    /// # Safety
    /// callback retains this same factory-created component on its original main owner.
    pub unsafe fn perform_restart(&self, callback: &ActivityCallbackReference, start: bool)
        -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("performRestart"));
        self.0.can_enter_picture_in_picture.store(true, Ordering::Relaxed);
        self.0.fragments.note_state_not_saved()?;
        let (token, parent) = {
            let fields = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner());
            (fields.token.clone(), fields.parent.clone())
        };
        if token.is_some() && parent.is_none() {
            crate::native_window_manager_global_registry::WindowManagerGlobal::get_instance()
                .set_stopped_state(token.as_ref(), false)?;
        }
        if self.0.stopped.load(Ordering::Relaxed) {
            self.0.stopped.store(false, Ordering::Relaxed);
            {
                let _monitor = self.0.managed_cursors.enter();
                if !self.0.managed_cursor_objects.lock()
                    .unwrap_or_else(|error| error.into_inner()).is_empty() {
                    return Err(perform_unpaired("ManagedCursor requery/released/updated"));
                }
            }
            self.0.called.store(false, Ordering::Relaxed);
            let start_time = native_handler_runtime::uptime_millis() as i64;
            self.instrumentation()?.call_activity_on_restart(callback)?;
            let duration = (native_handler_runtime::uptime_millis() as i64).wrapping_sub(start_time);
            self.write_lifecycle_event(30058,
                Some(&"performRestart".to_utf16_vec()), duration)?;
            if !self.0.called.load(Ordering::Relaxed) {
                return Err(self.super_not_called("onRestart")?);
            }
            if start {
                self.perform_start(callback, Some(&"performRestart".to_utf16_vec()))?;
            }
        }
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(())
    }

    /// Original performStop over the same base. The original WindowManagerGlobal stop
    /// branch is not replaced by setting Activity's boolean or destroying the Window peer.
    /// # Safety
    /// callback is this exact factory-returned component on its original main owner.
    pub unsafe fn perform_stop(&self, callback: &ActivityCallbackReference,
        preserve_window: bool, reason: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.begin_perform_trace("performStop")?;
        self.0.do_report_fully_drawn.store(false, Ordering::Relaxed);
        self.0.fragments.do_loader_stop(
            self.0.changing_configurations.load(Ordering::Relaxed))?;
        self.0.can_enter_picture_in_picture.store(false, Ordering::Relaxed);
        if !self.0.stopped.load(Ordering::Relaxed) {
            let activity = callback.as_reference();
            self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PreStopped, &activity, None)?;
            let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone();
            if let Some(window) = window { window.borrow_on_owner().close_all_panels()?; }
            if !preserve_window {
                let (token, parent) = {
                    let fields = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner());
                    (fields.token.clone(), fields.parent.clone())
                };
                if token.is_some() && parent.is_none() {
                    crate::native_window_manager_global_registry::WindowManagerGlobal::get_instance()
                        .set_stopped_state(token.as_ref(), true)?;
                }
            }
            self.0.fragments.dispatch_stop()?;
            self.0.called.store(false, Ordering::Relaxed);
            let start_time = native_handler_runtime::uptime_millis() as i64;
            self.instrumentation()?.call_activity_on_stop(callback)?;
            let duration = (native_handler_runtime::uptime_millis() as i64).wrapping_sub(start_time);
            self.write_lifecycle_event(30049, reason, duration)?;
            if !self.0.called.load(Ordering::Relaxed) {
                return Err(self.super_not_called("onStop")?);
            }
            {
                let _monitor = self.0.managed_cursors.enter();
                let objects = self.0.managed_cursor_objects.lock()
                    .unwrap_or_else(|error| error.into_inner());
                if !objects.is_empty() {
                    return Err(perform_unpaired("ManagedCursor.deactivate/released"));
                }
            }
            self.0.stopped.store(true, Ordering::Relaxed);
            self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PostStopped, &activity, None)?;
        }
        self.0.resumed.store(false, Ordering::Relaxed);
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(())
    }

    /// Activity.java performDestroy. Explicit Window/Fragment/loader/voice lifecycle is
    /// distinct from final component/image release, and no super-check is invented here.
    /// # Safety
    /// callback is the same factory base/component pair on its original main owner.
    pub unsafe fn perform_destroy(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        self.begin_perform_trace("performDestroy")?;
        let activity = callback.as_reference();
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PreDestroyed, &activity, None)?;
        self.0.destroyed.store(true, Ordering::Relaxed);
        let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        window.borrow_on_owner().destroy()?;
        self.0.fragments.dispatch_destroy()?;
        let start_time = native_handler_runtime::uptime_millis() as i64;
        callback.on_destroy()?;
        let duration = (native_handler_runtime::uptime_millis() as i64).wrapping_sub(start_time);
        self.write_lifecycle_event(30060, Some(&"performDestroy".to_utf16_vec()),
            duration)?;
        self.0.fragments.do_loader_destroy()?;
        let voice = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .voice_interactor.clone();
        if voice.is_some() {
            // A real VoiceInteractor is not detached by dropping its object/code lease.
            // Preserve all preceding changes and the owned Unknown receiver boundary.
            return Err(CallbackFailure::new(VoiceDetachUnpaired));
        }
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::PostDestroyed, &activity, None)?;
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(())
    }

    pub(super) fn component(&self) -> Result<crate::native_intent::ComponentName, CallbackFailure> {
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).component.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn begin_perform_trace(&self, name: &str) -> Result<(), CallbackFailure> {
        // The original enabled test guards the component dereference and String creation.
        if native_trace_client::is_tag_enabled(TRACE_TAG_WINDOW_MANAGER) {
            let component = self.component()?;
            native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER,
                Some(&format!("{name}:{}", component.class_name())));
        }
        Ok(())
    }

    fn write_lifecycle_event(&self, tag: i32, reason: Option<&[u16]>, duration: i64)
        -> Result<(), CallbackFailure> {
        // Keep the original getComponentName().getClassName dereference at the log site,
        // after the virtual callback and duration read, not as a perform precondition.
        let ident = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).ident;
        let component = self.component()?;
        let items = [EventItem::Int32(ident), EventItem::String(component.class_name()),
            reason.map_or(EventItem::Null, EventItem::StringUtf16), EventItem::Int64(duration)];
        // Original EventLogTags methods intentionally ignore EventLog's signed write result.
        let _ = native_event_log_client::write_event_array(tag, Some(&items));
        Ok(())
    }

    fn super_not_called(&self, method: &str) -> Result<CallbackFailure, CallbackFailure> {
        let component = self.component()?;
        Ok(super_not_called(&format!("Activity {} did not call through to super.{method}()",
            component.to_short_string())))
    }
}

#[derive(Debug)]
struct PerformUnpaired(&'static str);
impl std::fmt::Display for PerformUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Native Activity has not paired the original {} receiver", self.0)
    }
}
impl std::error::Error for PerformUnpaired {}
pub(super) fn perform_unpaired(method: &'static str) -> CallbackFailure {
    CallbackFailure::new(PerformUnpaired(method))
}

#[derive(Debug)]
struct VoiceDetachUnpaired;
impl std::fmt::Display for VoiceDetachUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Activity's non-null VoiceInteractor requires its original detachActivity receiver")
    }
}
impl std::error::Error for VoiceDetachUnpaired {}

/// The original explicit throw uses the shared concrete exception constructor.
fn super_not_called(message: &str) -> CallbackFailure {
    let message: Vec<u16> = message.encode_utf16().collect();
    crate::native_os_exceptions::super_not_called_exception::SuperNotCalledException::with_message(
        Some(&message))
        .map(|exception| exception.into_failure())
        .unwrap_or_else(|failure| failure)
}
