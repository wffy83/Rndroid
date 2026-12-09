// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ActivityThread.H's thread-affine record fields and actual main dispatch target.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_utf16::EncodeUtf16 as _;
use super::activity_client_record::ActivityClientRecord;
use super::{lock_unpoisoned, ActivityThreadDispatcher, ActivityThreadEvent, BinderArrayMap,
    NativeProfilerState};
use binder::SpIBinder;
use native_handler_runtime::{CallbackFailure, LocalTypedEventDispatcher, Looper,
    LooperError, TypedEventDispatcher};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::{Rc, Weak as LocalWeak};
use std::sync::{Arc, Weak};

const TRIM_MEMORY_UI_HIDDEN: i32 = 20;

struct PublishedActivityRecord {
    record: Rc<ActivityClientRecord>,
    _configuration: crate::native_view_root_impl::ActivityConfigCallbackReference,
}

pub(super) struct MainActivityThreadDispatcher {
    // Both original attach paths publish the existing process-current strong AT reference
    // before callbacks. This back edge must not cycle through Context/Backup's H sender.
    owner: Weak<ActivityThreadDispatcher>,
    // The H invocation borrows &self. Launch needs this same main-owned Rc while creating
    // the record's Weak back edge; it must not allocate a second H or use CURRENT as a map.
    this: LocalWeak<Self>,
    // The sole original mActivities/mNewActivities fields. There is no shadow token registry
    // or copied Activity state. Binder event producers do not own/clone this Rc target.
    activities: RefCell<BinderArrayMap<PublishedActivityRecord>>,
    new_activities: RefCell<VecDeque<Rc<ActivityClientRecord>>>,
    // The original ActivityThread fields used by lifecycle/visibility, on the same main H.
    // No Window/APP success or Binder enqueue is used to infer these values.
    some_activities_changed: Cell<bool>,
    num_visible_activities: Cell<i32>,
    purge_idle_registration: Cell<Option<native_handler_runtime::IdleHandlerToken>>,
    finished_activity_purge_pending: Cell<bool>,
    transaction_executor: super::activity_transaction_executor::TransactionExecutor,
    // Original executeTransaction flag, separate from Binder/H transactions.
    is_executing_local_transaction: Cell<bool>,
}

impl MainActivityThreadDispatcher {
    pub(super) fn new(owner: Arc<ActivityThreadDispatcher>) -> Rc<Self> {
        Rc::new_cyclic(|this| Self { owner: Arc::downgrade(&owner), this: this.clone(),
            activities: RefCell::new(BinderArrayMap::default()),
            new_activities: RefCell::new(VecDeque::new()),
            some_activities_changed: Cell::new(false),
            num_visible_activities: Cell::new(0),
            purge_idle_registration: Cell::new(None),
            finished_activity_purge_pending: Cell::new(false),
            transaction_executor: super::activity_transaction_executor::TransactionExecutor::new(),
            is_executing_local_transaction: Cell::new(false) })
    }

    pub(super) fn main_reference(&self) -> Rc<Self> {
        self.this.upgrade().expect("actual H invocation roots the same main dispatcher")
    }

    pub(super) fn owner(&self) -> Arc<ActivityThreadDispatcher> {
        self.owner.upgrade().expect("original sCurrentActivityThread retains main H owner")
    }

    pub(super) fn is_system(&self) -> bool { self.owner().system_thread }

    fn handle_set_core_settings(&self,
        value: Arc<Option<crate::native_bundle_object::BundleReference>>) -> Result<(), CallbackFailure> {
        // H.SET_CORE_SETTINGS: traceEnd is a normal-only tail, not a finally.
        native_trace_client::trace_begin(native_trace_client::TAG_ACTIVITY_MANAGER, Some("setCoreSettings"));
        let result = (|| {
            let owner = self.owner();
            owner.core_settings.replace(value.as_ref().clone());
            // onCoreSettingsChange is main-thread only; the nullable assignment
            // above survives even when the following original dereference throws.
            let settings = owner.core_settings.original()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let previous = crate::native_view::debug_view_attributes();
            let package = settings.get_string("debug_view_attributes_application_package")?
                .unwrap_or_default();
            crate::native_view::set_debug_view_attributes_application_package(package.clone());
            let current = owner.current_package_name().unwrap_or_else(|| "<unknown-app>".to_owned());
            let enabled = settings.get_int("debug_view_attributes", 0)? != 0
                || package == current.to_utf16_vec();
            crate::native_view::set_debug_view_attributes(enabled);
            if previous != enabled {
                crate::native_log_output::info(crate::native_log_output::MAIN, "ActivityThread",
                    "Relaunch all activities: onCoreSettingsChange");
                // This is the actual live mActivities, not a guessed empty
                // process or a shadow list. The normal initial SET precedes
                // bind/launch. A later nonempty relaunch still needs its real
                // transaction path and must not be reported as success.
                if !self.activities.borrow().entries.is_empty() {
                    return Err(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "ActivityThread.scheduleRelaunchActivityIfPossible for core-settings change is unpaired")));
                }
            }
            Ok(())
        })();
        result?;
        native_trace_client::trace_end(native_trace_client::TAG_ACTIVITY_MANAGER);
        Ok(())
    }

    #[allow(dead_code)] // Original lazy SplashScreen constructor is not a Home consumer.
    pub(super) fn register_splash_screen_manager(&self,
        manager: std::sync::Arc<dyn super::SplashScreenManagerGlobal>) {
        let owner = self.owner();
        let _this = owner.system_contexts.lock();
        let previous = lock_unpoisoned(&owner.splash_screen_global).replace(manager);
        drop(previous);
    }

    pub(super) fn splash_screen_token_destroyed(&self, token: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        let owner = self.owner();
        // system_contexts already carries the original ActivityThread.this monitor.
        // Its RefCell map is not borrowed while this same manager is called.
        let _this = owner.system_contexts.lock();
        let manager = lock_unpoisoned(&owner.splash_screen_global).clone();
        if let Some(manager) = manager { unsafe { manager.token_destroyed(token)?; } }
        Ok(())
    }

    pub(super) fn is_handle_splash_screen_exit(&self, token: Option<&SpIBinder>)
        -> Result<bool, CallbackFailure> {
        let owner = self.owner();
        let _this = owner.system_contexts.lock();
        let manager = lock_unpoisoned(&owner.splash_screen_global).clone();
        match manager {
            None => Ok(false), // Original short circuit precedes even the token read.
            Some(manager) => unsafe { manager.contains_exit_listener(token) },
        }
    }

    pub(super) fn schedule_purge_idler(&self) -> Result<(), CallbackFailure> {
        if self.purge_idle_registration.get().is_none() {
            let queue = Looper::current_queue().ok_or(LooperError::WrongThread)
                .map_err(CallbackFailure::new)?;
            let idler = Rc::new(super::activity_idle::RootedPurgeIdler {
                owner: self.main_reference(),
                _thread: self.owner(),
                registration: Cell::new(None),
            });
            let registration = queue.add_local_idle_handler(idler.clone())
                .map_err(CallbackFailure::new)?;
            idler.registration.set(Some(registration));
            self.purge_idle_registration.set(Some(registration));
        }
        // This original Context's attach-time slot contains the exact H created next
        // to this dispatcher. Borrow it only now: a resident strong H back-edge here
        // would cycle through H's main-local dispatcher binding.
        let handler = self.owner().application_context.main_thread_handler()
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        handler.remove_messages(161 /* H.PURGE_RESOURCES */);
        Ok(())
    }

    pub(super) fn unschedule_purge_idler(&self) -> Result<(), CallbackFailure> {
        if let Some(registration) = self.purge_idle_registration.get() {
            let queue = Looper::current_queue().ok_or(LooperError::WrongThread)
                .map_err(CallbackFailure::new)?;
            self.purge_idle_registration.set(None);
            queue.remove_idle_handler(registration);
        }
        self.finished_activity_purge_pending.set(false);
        let handler = self.owner().application_context.main_thread_handler()
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        handler.remove_messages(161 /* H.PURGE_RESOURCES */);
        Ok(())
    }

    pub(super) fn request_finished_activity_purge(&self) {
        if self.num_visible_activities.get() == 0 && self.purge_idle_registration.get().is_some() {
            self.finished_activity_purge_pending.set(true);
        }
    }

    pub(super) fn purge_from_idle(&self, registration: native_handler_runtime::IdleHandlerToken) {
        if self.purge_idle_registration.get() != Some(registration) { return; }
        self.purge_idle_registration.set(None);
        let finished = self.finished_activity_purge_pending.replace(false);
        let force_all = finished && self.num_visible_activities.get() == 0 &&
            mallopt_all_trim_level().is_ok_and(|threshold| threshold <= TRIM_MEMORY_UI_HIDDEN);
        super::activity_idle::purge_pending_resources(force_all);
    }

    pub(super) fn execute_local_transaction(&self,
        transaction: super::activity_transaction::ClientTransaction)
        -> Result<(), CallbackFailure> {
        self.is_executing_local_transaction.set(true);
        // The original finally always writes false, including reentry; it does not
        // clear the executor's pending actions after a skipped or failed transaction.
        struct LocalExecution<'a>(&'a Cell<bool>);
        impl Drop for LocalExecution<'_> {
            fn drop(&mut self) { self.0.set(false); }
        }
        let _local = LocalExecution(&self.is_executing_local_transaction);
        transaction.pre_execute(&self.owner())?;
        self.transaction_executor.execute(self, &transaction)
    }

    pub(super) fn set_some_activities_changed(&self) {
        self.some_activities_changed.set(true);
    }

    pub(super) fn adjust_visible_activity_count(&self, change: i32) {
        let count = self.num_visible_activities.get().wrapping_add(change);
        self.num_visible_activities.set(count);
        if count > 0 { self.finished_activity_purge_pending.set(false); }
    }

    // performLaunchActivity publishes r after makeApplicationInner and before Activity.attach,
    // under the original ResourcesManager object monitor. This is not a launch substitute.
    pub(super) fn publish_launched_record(&self, record: Rc<ActivityClientRecord>) {
        let token = record.token().clone();
        let configuration = record.activity_config_callback();
        let previous = crate::native_resources_manager::with_object_monitor(|| {
            self.activities.borrow_mut().insert(token, PublishedActivityRecord {
                record, _configuration: configuration,
            })
        });
        drop(previous);
    }

    pub(super) fn activity_record(&self, token: &SpIBinder) -> Option<Rc<ActivityClientRecord>> {
        self.activities.borrow().get(token).map(|published| published.record.clone())
    }

    // The real destroy/relaunch receiver removes its same record. Dropping this map entry
    // does not revoke a FIFO/snapshot reference or call APP onDestroy/finish as compensation.
    pub(super) fn remove_activity_record(&self, token: &SpIBinder) -> Option<Rc<ActivityClientRecord>> {
        crate::native_resources_manager::with_object_monitor(|| {
            self.activities.borrow_mut().remove(token)
        }).map(|published| published.record)
    }

    // Only handleResumeActivity's normal Window/visibility suffix invokes this. No invocation
    // is added on mere launch, transaction acceptance, Window failure or synthetic first frame.
    pub(super) fn enqueue_resumed_activity_for_idle(
        self: &Rc<Self>, record: Rc<ActivityClientRecord>,
    ) -> Result<(), LooperError> {
        self.new_activities.borrow_mut().push_back(record);
        // Original append precedes Looper.myQueue()/addIdleHandler, even on a failed prefix.
        let queue = Looper::current_queue().ok_or(LooperError::WrongThread)?;
        queue.add_local_idle_handler(Rc::new(super::activity_idle::Idler::new(self.clone())))?;
        Ok(())
    }

    pub(super) fn take_next_new_activity(&self) -> Option<Rc<ActivityClientRecord>> {
        self.new_activities.borrow_mut().pop_front()
    }

    pub(super) fn remove_new_activity(&self, record: &Rc<ActivityClientRecord>) {
        let removed = {
            let mut activities = self.new_activities.borrow_mut();
            activities.iter().position(|old| Rc::ptr_eq(old, record))
                .and_then(|index| activities.remove(index))
        };
        // Keep an executing transaction's real whole Record rooted after removal.
        drop(removed);
    }

    pub(super) fn stop_profiling_at_activity_idle(&self) -> bool {
        let owner = self.owner();
        if lock_unpoisoned(&owner.state).bound.is_none() { return false; }
        let profiler = owner.crash_runtime.as_ref()
            .expect("bound ActivityThread has its original Profiler field");
        // The actual accepted bind carrier has no ProfilerInfo/profileFd. Its original
        // concrete states are null/Inactive, not an invented successful active profiler.
        let stop = match &*lock_unpoisoned(&profiler.profiler) {
            NativeProfilerState::Absent | NativeProfilerState::Inactive => false,
        };
        stop
    }

    pub(super) fn stop_activity_profiling(&self) {
        self.owner().crash_runtime.as_ref()
            .expect("bound ActivityThread has its original Profiler field").stop_profiling();
    }
}

impl crate::native_activity::ActivityMainThread for MainActivityThreadDispatcher {
    fn schedule_relaunch_activity(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        let Some(record) = token.and_then(|token| self.activity_record(token)) else {
            return Ok(());
        };
        self.schedule_relaunch_activity_if_possible(&record, !record.stopped())
    }

    fn activity(&self, token: Option<&SpIBinder>) -> Option<native_application_abi::Reference> {
        token.and_then(|token| self.activity_record(token))
            .and_then(|record| record.activity())
            .map(|activity| activity.callbacks().as_reference())
    }
    fn activity_task_fragment_token(&self, token: Option<&SpIBinder>) -> Option<SpIBinder> {
        token.and_then(|token| self.activity_record(token))
            .and_then(|record| record.task_fragment_token())
    }
    fn application_thread(&self) -> SpIBinder {
        // Activity.attach receives this existing ActivityThread only after attach installed
        // its one mAppThread. The local lease changes transport/lifetime, not Binder identity.
        lock_unpoisoned(&self.owner().application_thread_binder)
            .as_ref().expect("ActivityThread.attach installed original mAppThread")
            .clone()
    }

    fn peek_code_package(&self, package: &str)
        -> Result<Option<Arc<dyn std::any::Any + Send + Sync>>, CallbackFailure> {
        let owner = self.owner();
        Ok(crate::native_resources_manager::with_object_monitor(|| {
            owner.loaded_packages.peek_code_package(package, owner.application_context.user_id())
                .map(|loaded| loaded as Arc<dyn std::any::Any + Send + Sync>)
        }))
    }

    fn system_code_package(&self)
        -> Result<Arc<dyn std::any::Any + Send + Sync>, CallbackFailure> {
        // The framework LoadedApk/getSystemContext factory projection is not currently
        // published by this receiver. A miss must not silently choose the APP's bound entry.
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Instrumentation getSystemContext().mPackageInfo factory is not paired")))
    }
}

fn mallopt_all_trim_level() -> Result<i32, CallbackFailure> {
    native_system_properties::get_int("debug.am.run_mallopt_all_trim_level", TRIM_MEMORY_UI_HIDDEN)
        .map_err(CallbackFailure::new)
}

impl MainActivityThreadDispatcher {
    fn handle_trim_memory(&self,level:i32)->Result<(),CallbackFailure>{
        let owner=self.owner();
        owner.ensure_bound("scheduleTrimMemory");
        let tag=native_trace_client::TAG_ACTIVITY_MANAGER;
        if native_trace_client::is_tag_enabled(tag) {
            native_trace_client::trace_begin(tag, Some(&format!("trimMemory: {level}")));
        }
        let callbacks:Result<(),CallbackFailure>=(||{
            if level>=80 { crate::native_property_invalidated_cache::on_trim_memory(); }
            let (applications,activities,services)=crate::native_resources_manager::with_object_monitor(||{
                let activities=self.activities.borrow().entries.iter().rev()
                    .filter_map(|entry|entry.value.record.activity())
                    .filter(|activity|!activity.base_reference().is_finished()).collect::<Vec<_>>();
                (super::application_publication::all(),activities,owner.service_callbacks())
            });
            let providers=owner.local_provider_callbacks();
            for application in applications {
                application.on_trim_memory(level)?;
            }
            for activity in activities { unsafe { activity.callbacks().on_trim_memory(level)?; } }
            for service in services {
                lock_unpoisoned(&service.instance).on_trim_memory(level)?;
            }
            for provider in providers { lock_unpoisoned(&provider).on_trim_memory(level)?; }
            Ok(())
        })();
        native_trace_client::trace_end(tag);
        callbacks?;
        // Original tail runs only after all component callbacks return successfully.
        crate::native_window_manager_global_registry::trim_memory(level);
        // debug.am.run_gc_trim_level controls a VM mechanism; Native never adds GC.
        // Release allocator pages after the original UI-hidden callbacks complete.
        // Keep the ordinary purge independently selectable for measurement.
        let force_all = mallopt_all_trim_level()? <= level;
        if force_all || native_system_properties::get_int("debug.am.run_mallopt_trim_level",i32::MAX)
            .map_err(CallbackFailure::new)?<=level {
            self.unschedule_purge_idler()?;
            super::activity_idle::purge_pending_resources(force_all);
        }
        Ok(())
    }
}

impl LocalTypedEventDispatcher<ActivityThreadEvent> for MainActivityThreadDispatcher {
    fn try_dispatch(&self, event: ActivityThreadEvent) -> Result<(), CallbackFailure> {
        if let ActivityThreadEvent::TrimMemory(level)=event { return self.handle_trim_memory(level); }
        if let ActivityThreadEvent::SetCoreSettings(value) = event {
            return self.handle_set_core_settings(value);
        }
        if let ActivityThreadEvent::EnterAnimationComplete(token) = event {
            let record = token.as_ref().and_then(|token| self.activity_record(token));
            if let Some(record) = record {
                let activity = record.activity().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                // Clone the actual map value before the virtual callback; no RefCell borrow
                // spans APP/Window reentry. Both same-record and image roots remain live.
                unsafe { activity.base_reference()
                    .dispatch_enter_animation_complete(activity.callbacks())?; }
            }
            return Ok(());
        }
        if let ActivityThreadEvent::ExecuteClientTransaction(transaction) = event {
            // Original H.EXECUTE_TRANSACTION; preExecute already ran on the sender.
            return self.transaction_executor.execute(self, &transaction);
        }
        if let ActivityThreadEvent::RelaunchActivity(token) = event {
            return self.handle_relaunch_activity_locally(&token);
        }
        // Existing Service/provider/receiver events retain their original owner and typed
        // failure bodies. Launch/Resume transaction receiver binding is a separate pending
        // part of this same B0 batch, not synthesized by these idle-state methods.
        self.owner().try_dispatch(event)
    }
}
