// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ActivityThread's real main-H lifecycle bodies; APP dispatch remains in the same component.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::activity_client_record::{ActivityClientRecord, ON_START, ON_RESUME, ON_PAUSE, ON_STOP, ON_DESTROY};
use super::activity_main_dispatcher::MainActivityThreadDispatcher;
use super::activity_transaction_actions::{PendingTransactionActions, StopInfo};
use crate::native_activity_options::ActivityOptionsReference;
use native_handler_runtime::CallbackFailure;
use std::rc::Rc;

impl MainActivityThreadDispatcher {
    pub(super) fn perform_restart_activity(&self, record: &Rc<ActivityClientRecord>,
        start: bool) -> Result<(), CallbackFailure> {
        if !record.stopped() { return Ok(()); }
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { activity.base_reference().perform_restart(activity.callbacks(), start)?; }
        if start { record.set_state(ON_START); }
        Ok(())
    }

    pub(super) fn report_stop(&self, pending: &PendingTransactionActions)
        -> Result<(), CallbackFailure> {
        let info = pending.stop_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Same original StopInfo Runnable on the SAME main H. Clearing PendingActions
        // cannot destroy this queued consumer or its Activity/image/state graph.
        let info = unsafe { crate::native_handler_runtime_owner::MainQueueLocalLease::from_main_rc(info) };
        let owner = self.owner();
        let handler = super::lock_unpoisoned(&owner.main_handler).as_ref()
            .expect("reportStop executes on the published same H").handler().clone();
        let root = owner;
        match native_handler_runtime::HandlerExecutor::new(&handler).execute_fallible(move || {
            let _root = root;
            unsafe { info.borrow_on_owner().run() }
        }) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    // Original handleResumeActivity. The initial `a` is intentionally distinct from
    // later r.activity reads: synchronous APP/Window callbacks can change the Record.
    // WindowManagerGlobal and the actual ViewRoot receivers are paired separately;
    // this H body never manufactures a Root, a detached-window result or an ACK.
    pub(super) fn handle_resume_activity(&self, record: &Rc<ActivityClientRecord>,
        final_state_request: bool, is_forward: bool, should_send_compat_fake_focus: bool,
        reason: &str) -> Result<(), CallbackFailure> {
        // unscheduleGcIdler is only ART/GC bookkeeping and has no Native substitute.
        self.set_some_activities_changed();
        if !self.perform_resume_activity(record, final_state_request, reason)? {
            super::activity_transaction_executor::activity_window_diag("handleResume.skip.perform_resume", Some(record.ident()),
                format_args!("state={}", record.lifecycle_state()), None);
            return Ok(());
        }
        if self.owner().activity_destroy_item(record.token()).is_some() {
            super::activity_transaction_executor::activity_window_diag("handleResume.skip.destroy_scheduled", Some(record.ident()),
                format_args!("state={}", record.lifecycle_state()), None);
            return Ok(());
        }
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = activity.base_reference();
        const FORWARD: i32 = 0x100;
        let forward_bit = if is_forward { FORWARD } else { 0 };
        let mut will_be_visible = !base.started_activity();
        if !will_be_visible {
            will_be_visible = crate::native_activity_task_manager_framework::activity_client::ActivityClient::
                get_instance().will_activity_be_visible(base.activity_token().as_ref())?;
        }
        super::activity_transaction_executor::activity_window_diag("handleResume.window_gate", Some(record.ident()),
            format_args!("window_present={} finished={} will_be_visible={} window_added={}",
                record.window().is_some(), base.is_finished(), will_be_visible, base.window_added()), None);
        if record.window().is_none() && !base.is_finished() && will_be_visible {
            let current = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let window_reference = unsafe { current.callbacks().get_window()? };
            unsafe { record.set_window_from_sdk(window_reference.as_ref()
                .map(crate::native_activity::ActivityObjectReference::as_reference))?; }
            let window = record.window().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let view = unsafe { window.borrow_on_owner().get_decor_view()? };
            unsafe { view.view().set_visibility(4 /* View.INVISIBLE */)?; }
            let manager_reference = unsafe { activity.callbacks().get_window_manager()? };
            let attributes = unsafe { window.borrow_on_owner().window().attributes_reference() };
            // The strong View projection above and Activity's decor retain this same allocation.
            base.set_decor(Some(&view));
            attributes.attributes().window_type.store(1 /* TYPE_BASE_APPLICATION */,
                std::sync::atomic::Ordering::Relaxed);
            attributes.attributes().soft_input_mode.fetch_or(forward_bit,
                std::sync::atomic::Ordering::Relaxed);
            if record.preserve_window() {
                base.set_window_added(true);
                record.set_preserve_window(false);
                if let Some(root) = view.view().view_root()? {
                    unsafe { root.notify_child_rebuilt()?; }
                }
            }
            if base.visible_from_client() {
                if !base.window_added() {
                    // The original assignment precedes addView and is not rolled back.
                    base.set_window_added(true);
                    let manager = manager_reference.as_ref()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let manager = unsafe { crate::native_window_manager_impl::WindowManagerImpl::
                        from_sdk_reference(manager.as_reference())? };
                    // Same main-H Rc record; the outward lease retains this whole APP record.
                    let manager = manager.reference(Some(record.activity_config_callback()))?;
                    unsafe { manager.add_view(Some(&view), &attributes)?; }
                } else {
                    unsafe { activity.callbacks().on_window_attributes_changed(&attributes)?; }
                }
            }
        } else if !will_be_visible {
            record.set_hide_for_now(true);
        }
        self.cleanup_pending_remove_windows(record, false)?;

        // These are the original r.activity dereferences after cleanup, not the
        // earlier `a` snapshot. Each active reference preserves its same image root.
        let current = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !current.base_reference().is_finished() && will_be_visible {
            let current = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if current.base_reference().decor()?.is_some() && !record.hide_for_now() {
                let window = record.window().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let view = unsafe { window.borrow_on_owner().get_decor_view()? };
                let root = view.view().view_root()?;
                let attributes = match root.as_ref() {
                    Some(root) => unsafe { root.window_attributes() },
                    None => unsafe { window.borrow_on_owner().window().attributes_reference() },
                };
                let soft_input = attributes.attributes().soft_input_mode.load(
                    std::sync::atomic::Ordering::Relaxed);
                if soft_input & FORWARD != forward_bit {
                    attributes.attributes().soft_input_mode.store((soft_input & !FORWARD) | forward_bit,
                        std::sync::atomic::Ordering::Relaxed);
                    let current = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if current.base_reference().visible_from_client() {
                        // Java uses the earlier `a` for this virtual manager getter.
                        let manager = unsafe { activity.callbacks().get_window_manager()? }
                            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let manager = unsafe { crate::native_window_manager_impl::WindowManagerImpl::
                            from_sdk_reference(manager.as_reference())? };
                        // Same main-H Rc record; the outward lease retains this whole APP record.
                        let manager = manager.reference(Some(record.activity_config_callback()))?;
                        let view = unsafe { window.borrow_on_owner().get_decor_view()? };
                        unsafe { manager.update_view_layout(&view, Some(&attributes))?; }
                    }
                }
                let current = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                current.base_reference().set_visible_from_server(true);
                self.adjust_visible_activity_count(1);
                let current = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if current.base_reference().visible_from_client() {
                    unsafe { current.base_reference().make_visible(current.callbacks())?; }
                }
                if should_send_compat_fake_focus {
                    match root {
                        Some(root) => unsafe { root.dispatch_compat_fake_focus()?; },
                        None => {
                            let decor = unsafe { window.borrow_on_owner().get_decor_view()? };
                            decor.view().fake_focus_after_attaching_to_window();
                        }
                    }
                }
            }
        }
        self.main_reference().enqueue_resumed_activity_for_idle(record.clone())
            .map_err(CallbackFailure::new)
    }

    // Original performResumeActivity, before handleResumeActivity's Window suffix.
    // The Record's factory component stays rooted through all APP callbacks and the
    // Exception catch. Nonempty delivery still needs its actual virtual API receiver;
    // its existing retained transport is not discarded or replaced by an empty list.
    pub(super) fn perform_resume_activity(&self, record: &Rc<ActivityClientRecord>,
        final_state_request: bool, reason: &str) -> Result<bool, CallbackFailure> {
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = activity.base_reference();
        if base.is_finished() {
            super::activity_transaction_executor::activity_window_diag("performResume.skip.finished", Some(record.ident()),
                format_args!("state={}", record.lifecycle_state()), None);
            return Ok(false);
        }
        if record.lifecycle_state() == ON_RESUME {
            if !final_state_request {
                let message = "Trying to resume activity which is already resumed";
                let failure = native_throwable_sdk::illegal_state_message(
                    Some(&message.to_utf16_vec()));
                slog_exception(message, &failure)?;
                crate::native_log_output::error_record(crate::native_log_output::SYSTEM, "ActivityThread",
                    &record.state_string()?);
            }
            return Ok(false);
        }
        if final_state_request {
            record.set_hide_for_now(false);
            base.clear_started_activity();
        }
        let result = (|| {
            unsafe { activity.callbacks().on_state_not_saved()?; }
            base.note_fragment_state_not_saved()?;
            self.check_and_block_for_network_access()?;
            if let Some(intents) = record.pending_new_intents() {
                self.deliver_new_intents(record, &intents)?;
                record.clear_pending_new_intents();
            }
            if let Some(results) = record.pending_results() {
                if !results.is_empty() {
                    return Err(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "ActivityThread nonempty deliverResults virtual consumer is not paired")));
                }
                record.clear_pending_results();
            }
            let reason_units: Vec<u16> = reason.to_utf16_vec();
            unsafe { base.perform_resume(activity.callbacks(), record.starts_not_resumed(),
                Some(&reason_units))?; }
            record.clear_saved_state();
            record.set_state(ON_RESUME);
            self.report_top_resumed_activity_changed(record, record.top_resumed_activity(),
                "topWhenResuming")
        })();
        if let Err(failure) = result {
            super::activity_transaction_executor::activity_window_diag("performResume.callback_error", Some(record.ident()),
                format_args!("before_original_instrumentation_catch"), Some(&failure));
            self.activity_exception(record, failure,
                || Ok(format!("Unable to resume activity {}: ", record.component_short_string()?)),
                false)?;
        }
        Ok(true)
    }

    pub(super) fn deliver_new_intents(&self, record: &ActivityClientRecord,
        intents: &crate::native_application_thread_client::launch_activity_transport::PendingNewIntents)
        -> Result<(), CallbackFailure> {
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = activity.base_reference();
        let callbacks = activity.callbacks();
        for intent in intents {
            let intent = intent.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let info = record.activity_info();
            let protected = super::service_delivery::is_protected_component(info.exported, info.permission.as_deref())?;
            let context = unsafe { callbacks.get_base_context()? }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let source = base.typed_base_for_reference(context.as_reference())?.attribution_source()?;
            {
                let mut value = intent.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                value.prepare_to_enter_process(protected, &source).map_err(|error| match error {
                    crate::native_intent::ProcessEntryError::Parcel(status) =>
                        native_binder_death::failure::status_to_callback_failure(status.into()),
                    crate::native_intent::ProcessEntryError::Original(original) => original,
                    other => CallbackFailure::new(other),
                })?;
            }
            base.note_fragment_state_not_saved()?;
            unsafe { base.instrumentation()?.call_activity_on_new_intent(callbacks, intent.referrer.clone(), || {
                let value = intent.intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                crate::native_intent_sdk_owner::copy_delivered_intent(&value)
            })?; }
        }
        Ok(())
    }

    pub(super) fn handle_destroy_activity(&self, record: &Rc<ActivityClientRecord>,
        finishing: bool, config_changes: i32, get_non_config_instance: bool, reason: &str)
        -> Result<(), CallbackFailure> {
        self.perform_destroy_activity(record, finishing, config_changes,
            get_non_config_instance, reason)?;
        super::activity_transaction_executor::activity_window_diag("handleDestroy.after_perform_destroy", Some(record.ident()),
            format_args!("finishing={finishing} preserve_window={}", record.preserve_window()), None);
        self.cleanup_pending_remove_windows(record, finishing)?;
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = activity.base_reference();
        // Both are the actual Activity virtual getter/field, in original order. The
        // returned SDK lease keeps its component/image rooted through every projection,
        // synchronous Window callback and returned CF; it is not stored in pending fields.
        let manager_reference = unsafe { activity.callbacks().get_window_manager()? };
        if let Some(view) = base.decor()? {
            if base.visible_from_server() { self.adjust_visible_activity_count(-1); }
            let window_token = view.view().get_window_token()?;
            if base.window_added() {
                if record.preserve_window() {
                    record.set_pending_remove_window(record.window());
                    let manager = manager_reference.as_ref().map(|reference| unsafe {
                        crate::native_window_manager_impl::WindowManagerImpl::from_sdk_reference(
                            reference.as_reference())
                    }).transpose()?;
                    record.set_pending_remove_window_manager(manager);
                    let window = record.window()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    unsafe {
                        let _window_root = crate::native_phone_window::PhoneWindow::sdk_reference(&window)?;
                        window.borrow_on_owner().clear_content_view()?;
                    }
                } else {
                    if let Some(root) = view.view().get_view_root_impl()? {
                        unsafe { root.set_activity_config_callback(None); }
                    }
                    let manager_reference = manager_reference.as_ref()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let manager = unsafe {
                        crate::native_window_manager_impl::WindowManagerImpl::from_sdk_reference(
                            manager_reference.as_reference())?
                    };
                    // The executing main-H record remains rooted after mActivities removal.
                    let manager_root = manager.reference(Some(record.activity_config_callback()))?;
                    super::activity_transaction_executor::activity_window_diag("handleDestroy.remove_view.enter", Some(record.ident()),
                        format_args!("immediate=true"), None);
                    let result = unsafe { manager_root.remove_view_immediate(&view) };
                    super::activity_transaction_executor::activity_window_diag("handleDestroy.remove_view.return", Some(record.ident()),
                        format_args!("ok={}", result.is_ok()), result.as_ref().err());
                    result?;
                }
            }
            let global = crate::native_window_manager_global_registry::WindowManagerGlobal::get_instance();
            if let Some(token) = window_token.as_ref().filter(|_| record.pending_remove_window().is_none()) {
                let who = unsafe { activity.callbacks().actual_class_name() };
                unsafe { global.close_all(Some(token), Some(&who), Some("Activity"))?; }
            } else if record.pending_remove_window().is_some() {
                let who = unsafe { activity.callbacks().actual_class_name() };
                unsafe { global.close_all_except_view(Some(record.token()), &view,
                    Some(&who), Some("Activity"))?; }
            }
            base.set_decor(None);
        }
        if record.pending_remove_window().is_none() {
            let who = unsafe { activity.callbacks().actual_class_name() };
            unsafe { crate::native_window_manager_global_registry::WindowManagerGlobal::get_instance()
                .close_all(Some(record.token()), Some(&who), Some("Activity"))?; }
        }
        let context_reference = unsafe { activity.callbacks().get_base_context()? };
        if let Some(reference) = context_reference.as_ref() {
            let typed_base = base.typed_base_for_reference(reference.as_reference())?;
            if let Some(context) = typed_base.as_any()
                .downcast_ref::<crate::native_context_impl::NativeApplicationContext>() {
                let who = unsafe { activity.callbacks().actual_class_name() };
                // Original scheduleFinalCleanup posts H119 and ignores post=false.
                // ACK waits for this scheduling call, not for the later H119 execution.
                unsafe { context.schedule_final_cleanup(&who, "Activity")?; }
            }
        }
        if finishing {
            super::activity_transaction_executor::activity_window_diag("ActivityClient.activityDestroyed.enter", Some(record.ident()),
                format_args!(""), None);
            let result = crate::native_activity_task_manager_framework::activity_client::ActivityClient::get_instance()
                .activity_destroyed(Some(record.token()));
            super::activity_transaction_executor::activity_window_diag("ActivityClient.activityDestroyed.return", Some(record.ident()),
                format_args!("ok={}", result.is_ok()), result.as_ref().err());
            result?;
            self.remove_new_activity(record);
            // The idle callback runs after this transaction drops its leases
            // and after the main queue processes the pending Context cleanup.
            if record.pending_remove_window().is_none() {
                self.request_finished_activity_purge();
            }
        }
        self.set_some_activities_changed();
        Ok(())
    }

    pub(super) fn cleanup_pending_remove_windows(&self, record: &Rc<ActivityClientRecord>,
        force: bool) -> Result<(), CallbackFailure> {
        if record.preserve_window() && !force { return Ok(()); }
        if let Some(window) = record.pending_remove_window() {
            // Original dereferences mPendingRemoveWindowManager before getDecorView.
            // Field borrows finish before promotion and any Window/client callback.
            let manager = record.pending_remove_window_manager()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // Same main-H Rc record roots the callback while its whole-record lease is retained.
            let manager_root = manager.reference(Some(record.activity_config_callback()))?;
            let _window_root = unsafe { crate::native_phone_window::PhoneWindow::sdk_reference(&window)? };
            let view = unsafe { window.borrow_on_owner().get_decor_view()? };
            unsafe { manager_root.remove_view_immediate(&view)?; }
            // Java evaluates getDecorView again after removeViewImmediate, permitting
            // its real synchronous detach callbacks to change the underlying Window.
            let view = unsafe { window.borrow_on_owner().get_decor_view()? };
            if let Some(token) = view.view().get_window_token()? {
                let activity = record.activity()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let who = unsafe { activity.callbacks().actual_class_name() };
                unsafe { crate::native_window_manager_global_registry::WindowManagerGlobal::get_instance()
                    .close_all(Some(&token), Some(&who), Some("Activity"))?; }
            }
        }
        // These are sequential original writes, not a finally or synthetic rollback.
        // The second field remains intact if an earlier real cleanup failed.
        record.set_pending_remove_window(None);
        record.set_pending_remove_window_manager(None);
        Ok(())
    }

    pub(super) fn perform_destroy_activity(&self, record: &Rc<ActivityClientRecord>,
        finishing: bool, config_changes: i32, get_non_config_instance: bool, _reason: &str)
        -> Result<(), CallbackFailure> {
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = activity.base_reference();
        base.add_configuration_change_flags(config_changes);
        if finishing { base.set_finished(true); }
        self.perform_pause_activity_if_needed(record, "destroy")?;
        if !record.stopped() { self.call_activity_on_stop(record, false, "destroy")?; }
        if get_non_config_instance {
            let retained = unsafe { base.retain_non_configuration_instances(activity.callbacks())? };
            record.set_last_non_configuration_instances(retained);
        }
        let result = (|| {
            base.clear_called();
            let instrumentation = self.owner().instrumentation()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { instrumentation.call_activity_on_destroy(&base, activity.callbacks())?; }
            if !base.was_super_called() {
                return Err(super::activity_configuration::super_not_called(&format!(
                    "Activity {} did not call through to super.onDestroy()", record.safe_component_short_string())));
            }
            if let Some(window) = record.window() {
                // The original resident r.window aliases the virtual resume getter.
                // Its outward root is held only for this active call, outside the
                // record's field borrow and through any returned owned CF.
                unsafe {
                    let _window_root = crate::native_phone_window::PhoneWindow::sdk_reference(&window)?;
                    window.borrow_on_owner().close_all_panels()?;
                }
            }
            Ok(())
        })();
        if let Err(failure) = result {
            super::activity_transaction_executor::activity_window_diag("performDestroy.callback_error", Some(record.ident()),
                format_args!("before_original_instrumentation_catch"), Some(&failure));
            self.activity_exception(record, failure,
                || Ok(format!("Unable to destroy activity {}: ", record.safe_component_short_string())), true)?;
        }
        record.set_state(ON_DESTROY);
        self.schedule_purge_idler()?;
        self.splash_screen_token_destroyed(Some(record.token()))?;
        let removed = self.remove_activity_record(record.token());
        drop(removed);
        // The existing native StrictMode VM policy excludes only Java/ART activity
        // class instance counting/GC; no fake class or native heap-count substitute.
        Ok(())
    }

    #[allow(clippy::too_many_arguments)] // Preserve original ActivityThread's eight parameters.
    pub(super) fn handle_pause_activity(&self, record: &Rc<ActivityClientRecord>,
        finished: bool, user_leaving: bool, config_changes: i32, auto_entering_pip: bool,
        pending: &PendingTransactionActions, reason: &str) -> Result<(), CallbackFailure> {
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if user_leaving {
            let instrumentation = self.owner().instrumentation()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe {
                instrumentation.call_activity_on_picture_in_picture_requested(activity.callbacks())?;
                instrumentation.call_activity_on_user_leaving(activity.callbacks())?;
            }
        }
        let base = activity.base_reference();
        base.add_configuration_change_flags(config_changes);
        if auto_entering_pip {
            base.set_auto_entering_picture_in_picture();
        }
        self.perform_pause_activity(record, finished, reason, Some(pending))?;
        // The original test is re-evaluated after onPause. Do not cache the target SDK
        // before dispatch or replace QueuedWork's real shared completion with an H post.
        if record.is_pre_honeycomb()? { crate::native_queued_work::wait_to_finish()?; }
        self.set_some_activities_changed();
        Ok(())
    }

    pub(super) fn handle_top_resumed_activity_changed(&self, record: &Rc<ActivityClientRecord>,
        on_top: bool, _reason: &str) -> Result<(), CallbackFailure> {
        if record.top_resumed_activity() == on_top {
            let message = format!("Activity top position already set to onTop={on_top}");
            if !crate::native_build_time_owner::is_debuggable()? {
                crate::native_log_output::warning_record(crate::native_log_output::SYSTEM, "ActivityThread", &message);
                return Ok(());
            }
            // Original debuggable workaround logs the error but proceeds with the writer.
            crate::native_log_output::error_record(crate::native_log_output::SYSTEM, "ActivityThread", &message);
        }
        record.set_top_resumed_activity(on_top);
        if record.lifecycle_state() == ON_RESUME {
            self.report_top_resumed_activity_changed(record, on_top, "topStateChangedWhenResumed")?;
        }
        Ok(())
    }

    // These core bodies are shared by the same real Pause, Stop and Destroy handlers;
    // none creates another component, changes its Record publication, or posts to H.
    pub(super) fn report_top_resumed_activity_changed(&self, record: &ActivityClientRecord,
        on_top: bool, reason: &str) -> Result<(), CallbackFailure> {
        if record.last_reported_top_resumed_state() == on_top { return Ok(()); }
        // The original writer precedes the virtual callback, including on failure.
        record.set_last_reported_top_resumed_state(on_top);
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reason: Vec<u16> = reason.to_utf16_vec();
        unsafe { activity.base_reference().perform_top_resumed_activity_changed(
            activity.callbacks(), on_top, Some(&reason)) }
    }

    pub(super) fn perform_pause_activity_if_needed(&self, record: &Rc<ActivityClientRecord>,
        _reason: &str) -> Result<(), CallbackFailure> {
        if record.paused() { return Ok(()); }
        // Top-state loss is outside the following try/catch and precedes onPause.
        self.report_top_resumed_activity_changed(record, false, "pausing")?;
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = activity.base_reference();
        let result = (|| {
            base.clear_called();
            let instrumentation = self.owner().instrumentation()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { instrumentation.call_activity_on_pause(&base, activity.callbacks())?; }
            if !base.was_super_called() {
                return Err(super::activity_configuration::super_not_called(&format!(
                    "Activity {} did not call through to super.onPause()", record.safe_component_short_string())));
            }
            Ok(())
        })();
        if let Err(failure) = result {
            super::activity_transaction_executor::activity_window_diag("performPause.callback_error", Some(record.ident()),
                format_args!("before_original_instrumentation_catch"), Some(&failure));
            self.activity_exception(record, failure,
                || Ok(format!("Unable to pause activity {}: ", record.safe_component_short_string())), true)?;
        }
        record.set_state(ON_PAUSE);
        Ok(())
    }

    pub(super) fn perform_pause_activity(&self, record: &Rc<ActivityClientRecord>,
        finished: bool, reason: &str, pending: Option<&PendingTransactionActions>)
        -> Result<Option<crate::native_bundle_object::BundleReference>, CallbackFailure> {
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = activity.base_reference();
        if record.paused() {
            if base.is_finished() { return Ok(None); }
            let message = format!("Performing pause of activity that is not resumed: {}",
                record.component_short_string()?);
            let failure = native_throwable_sdk::runtime_exception_message(Some(
                &message.to_utf16_vec()));
            slog_exception(&message, &failure)?;
        }
        if finished { base.set_finished(true); }
        let should_save_state = !base.is_finished() && record.is_pre_honeycomb()?;
        if should_save_state { self.call_activity_on_save_instance_state(record)?; }
        self.perform_pause_activity_if_needed(record, reason)?;

        // Remove the original list under its own monitor, then notify outside it.
        // Null listeners remain real null entries until the original dereference.
        if let Some(listeners) = self.owner().on_pause_listeners.remove(activity.callbacks()) {
            for listener in &listeners {
                let listener = listener.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                unsafe { listener.on_paused(activity.callbacks())?; }
            }
        }
        let old_state = pending.and_then(PendingTransactionActions::old_state);
        if old_state.is_some() && record.is_pre_honeycomb()? { record.set_saved_state(old_state); }
        Ok(if should_save_state { record.state() } else { None })
    }

    pub(super) fn call_activity_on_save_instance_state(&self, record: &ActivityClientRecord)
        -> Result<(), CallbackFailure> {
        let state = crate::native_bundle_object::BundleReference::new();
        record.set_saved_state(Some(state.clone()));
        state.set_allow_fds(false);
        let persistable = record.is_persistable();
        let persistent = if persistable {
            let persistent = crate::native_persistable_bundle::PersistableBundle::new();
            record.set_persistent_state(Some(persistent.clone()));
            Some(persistent)
        } else { None };
        let instrumentation = self.owner().instrumentation()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // This helper has no catch. Both original state assignments survive a failure.
        unsafe { instrumentation.call_activity_on_save_instance_state(activity.callbacks(),
            &state, persistent.as_ref(), persistable) }
    }

    pub(super) fn call_activity_on_stop(&self, record: &Rc<ActivityClientRecord>,
        save_state: bool, reason: &str) -> Result<(), CallbackFailure> {
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = activity.base_reference();
        let should_save_state = save_state && !base.is_finished() && record.state().is_none()
            && !record.is_pre_honeycomb()?;
        let is_pre_p = record.is_pre_p()?;
        if should_save_state && is_pre_p { self.call_activity_on_save_instance_state(record)?; }
        let reason: Vec<u16> = reason.to_utf16_vec();
        if let Err(failure) = unsafe {
            base.perform_stop(activity.callbacks(), record.preserve_window(), Some(&reason))
        } {
            super::activity_transaction_executor::activity_window_diag("performStop.callback_error", Some(record.ident()),
                format_args!("before_original_instrumentation_catch"), Some(&failure));
            self.activity_exception(record, failure,
                || Ok(format!("Unable to stop activity {}: ", record.component_short_string()?)), true)?;
        }
        record.set_state(ON_STOP);
        if should_save_state && !is_pre_p { self.call_activity_on_save_instance_state(record)?; }
        Ok(())
    }

    fn perform_stop_activity_inner(&self, record: &Rc<ActivityClientRecord>,
        info: Option<&StopInfo>, save_state: bool, final_state_request: bool, reason: &str)
        -> Result<(), CallbackFailure> {
        if record.stopped() {
            let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if activity.base_reference().is_finished() { return Ok(()); }
            if !final_state_request {
                let message = format!("Performing stop of activity that is already stopped: {}",
                    record.component_short_string()?);
                let failure = native_throwable_sdk::runtime_exception_message(Some(
                    &message.to_utf16_vec()));
                slog_exception(&message, &failure)?;
                // The second diagnostic's two virtual bool getters are evaluated
                // only after the first Slog.e has completed.
                let message = record.state_string()?;
                crate::native_log_output::error(
                    crate::native_log_output::SYSTEM, "ActivityThread", &message);
            }
        }
        self.perform_pause_activity_if_needed(record, reason)?;
        if let Some(info) = info {
            let result = (|| {
                let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                // Same derived Activity virtual onCreateDescription; the original
                // null super result must come from that reader, not H's default.
                let description = unsafe { activity.callbacks().on_create_description()? };
                info.set_description(description);
                Ok(())
            })();
            if let Err(failure) = result {
                self.activity_exception(record, failure,
                    || Ok(format!("Unable to save state of activity {}: ",
                        record.component_short_string()?)), false)?;
            }
        }
        self.call_activity_on_stop(record, save_state, reason)
    }

    pub(super) fn handle_stop_activity(&self, record: &Rc<ActivityClientRecord>,
        config_changes: i32, pending: &PendingTransactionActions,
        final_state_request: bool, reason: &str) -> Result<(), CallbackFailure> {
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        activity.base_reference().add_configuration_change_flags(config_changes);
        let info = StopInfo::new();
        self.perform_stop_activity_inner(record, Some(&info), true, final_state_request, reason)?;
        self.update_visibility(record, false)?;
        if !record.is_pre_honeycomb()? { crate::native_queued_work::wait_to_finish()?; }
        info.set_activity(record.clone());
        info.set_state(record.state());
        info.set_persistent_state(record.persistent_state());
        // Original assignment occurs after all callbacks and pending writes, even
        // when performStop returned early for an already stopped finished Activity.
        pending.set_stop_info(info);
        self.set_some_activities_changed();
        Ok(())
    }

    // The catch category is a positive producer fact. Unknown Native failures and Error
    // leave unchanged; a callback success is not evidence that onException consumed one.
    fn activity_exception(&self, record: &ActivityClientRecord, failure: CallbackFailure,
        prefix: impl FnOnce() -> Result<String, CallbackFailure>,
        rethrow_super_not_called: bool) -> Result<(), CallbackFailure> {
        if rethrow_super_not_called && native_throwable_sdk::catch_membership(&failure)
            == Some(native_throwable_sdk::CatchMembership::SuperNotCalled) {
            return Err(failure);
        }
        if !super::startup_error::is_exception(&failure) { return Err(failure); }
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let instrumentation = self.owner().instrumentation()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let reference = activity.callbacks().as_reference();
        if instrumentation.on_exception(Some(&reference), &failure) { Ok(()) }
        else { Err(super::startup_error::wrap_exception(prefix()?, failure)) }
    }

    pub(super) fn handle_start_activity(&self, record: &Rc<ActivityClientRecord>,
        pending: Option<&PendingTransactionActions>, options: Option<&ActivityOptionsReference>)
        -> Result<(), CallbackFailure> {
        // Reading r.activity is not a dereference. The original stopped check wins over
        // an Activity null failure; the actual mFinished access follows that check.
        let activity = record.activity();
        if !record.stopped() {
            let message: Vec<u16> = "Can't start activity that is not stopped.".to_utf16_vec();
            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
        }
        let activity = activity.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = activity.base_reference();
        if base.is_finished() { return Ok(()); }
        // unscheduleGcIdler carried only the removed Java/ART GC mechanism.
        if let Some(options) = options { base.set_pending_options(Some(options.clone())); }
        let reason: Vec<u16> = "handleStartActivity".to_utf16_vec();
        // This actual H invocation roots the factory's once-created main-local capability.
        unsafe { base.perform_start(activity.callbacks(), Some(&reason))?; }
        record.set_state(ON_START);
        let Some(pending) = pending else { return Ok(()); };

        if pending.should_restore_instance_state() {
            let state = record.state();
            let persistent = record.persistent_state();
            let persistable = record.is_persistable();
            if (persistable && (state.is_some() || persistent.is_some()))
                || (!persistable && state.is_some()) {
                let instrumentation = self.owner().instrumentation()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                unsafe { instrumentation.call_activity_on_restore_instance_state(activity.callbacks(),
                    state.as_ref(), persistent.as_ref(), persistable)?; }
            }
        }
        if pending.should_call_on_post_create() {
            base.clear_called();
            const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;
            native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("onPostCreate"));
            let instrumentation = self.owner().instrumentation()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let state = record.state();
            let persistent = record.persistent_state();
            unsafe { instrumentation.call_activity_on_post_create(activity.callbacks(), state.as_ref(),
                persistent.as_ref(), record.is_persistable())?; }
            // Java ends this trace only after successful dispatch, not in a new finally.
            native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
            if !base.was_super_called() {
                let intent = record.intent();
                let component = { super::lock_unpoisoned(&intent).value.component.clone() };
                let component = component.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                return Err(super::activity_configuration::super_not_called(&format!(
                    "Activity {} did not call through to super.onPostCreate()", component.to_short_string())));
            }
        }
        self.update_visibility(record, true)?;
        self.set_some_activities_changed();
        Ok(())
    }

    pub(super) fn update_visibility(&self, record: &Rc<ActivityClientRecord>, show: bool)
        -> Result<(), CallbackFailure> {
        let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let base = activity.base_reference();
        // PhoneWindow may already have a decor while Activity.mDecor is still null. Only
        // this original field controls updateVisibility, never a Window-derived substitute.
        let Some(_decor) = base.decor()? else { return Ok(()); };
        if show {
            if !base.visible_from_server() {
                base.set_visible_from_server(true);
                self.adjust_visible_activity_count(1);
                if base.visible_from_client() {
                    unsafe { base.make_visible(activity.callbacks())?; }
                }
            }
        } else if base.visible_from_server() {
            base.set_visible_from_server(false);
            self.adjust_visible_activity_count(-1);
            unsafe { base.set_decor_visibility(activity.callbacks(), 4 /* View.INVISIBLE */)?; }
        }
        Ok(())
    }
}


fn slog_exception(message: &str, failure: &CallbackFailure) -> Result<(), CallbackFailure> {
    let Some(readout) = native_throwable_sdk::borrowed_readout(failure) else {
        // A failed constructor is not the exception which Java would have logged.
        return Err(failure.clone());
    };
    let tag: Vec<u16> = "ActivityThread".to_utf16_vec();
    let text: Vec<u16> = message.to_utf16_vec();
    unsafe { crate::native_log_output::write_exception_utf16(
        crate::native_log_output::SYSTEM, 6, &tag, &text, readout) }
        .map(|_| ())
        .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
}
