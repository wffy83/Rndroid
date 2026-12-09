// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original main-H ActivityClientRecord; this is not a separate Activity authority.
use super::app_image_components::NativeImageActivity;
use super::activity_main_dispatcher::MainActivityThreadDispatcher;
use super::size_configuration_buckets::SizeConfigurationBuckets;
use super::activity_config_callback::{ActivityConfigCallback, ActivityConfigCallbackReference};
use binder::SpIBinder;
use crate::native_activity::{ActivityBaseReference, ActivityCallbackReference, ActivityNonConfiguration};
use crate::native_configuration::{Configuration, ConfigurationReference};
use crate::native_bundle_object::BundleReference as Bundle;
use crate::native_persistable_bundle::PersistableBundle;
use crate::native_package_manager_internal_client::ResolvedActivity;
use std::sync::{Arc, Mutex};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

// Original ActivityLifecycleItem values, shared by the transaction executor and record.
pub(super) const PRE_ON_CREATE: i32 = 0;
pub(super) const ON_CREATE: i32 = 1;
pub(super) const ON_START: i32 = 2;
pub(super) const ON_RESUME: i32 = 3;
pub(super) const ON_PAUSE: i32 = 4;
pub(super) const ON_STOP: i32 = 5;
pub(super) const ON_DESTROY: i32 = 6;
pub(super) const ON_RESTART: i32 = 7;

// Values supplied by LaunchActivityItem.execute after its actual Parcel/fromBundle read.
// The LoadedApk is the getPackageInfoNoCheck result, not a package-name/default Context.
pub(super) struct LaunchRecordData {
    pub intent: Arc<Mutex<crate::native_intent::ParcelledIntent>>,
    pub ident: i32,
    pub activity_info: Arc<ResolvedActivity>,
    pub override_configuration: Option<ConfigurationReference>,
    pub referrer: Option<Vec<u16>>,
    pub voice_interactor: Option<SpIBinder>,
    pub state: Option<Bundle>,
    pub persistent_state: Option<PersistableBundle>,
    pub pending_results: Option<Vec<Option<Arc<crate::native_application_thread_client::
        launch_activity_transport::ActivityResultInfo>>>>,
    pub pending_new_intents: Option<Vec<Option<Arc<crate::native_application_thread_client::
        launch_activity_transport::ReferrerIntent>>>>,
    pub profiler_info: Option<Arc<native_application_thread_aidl::aidl::android::app::
        nativeactivitythread::NativeProfilerInfo::NativeProfilerInfo>>,
    pub activity_options: Option<crate::native_activity_options::ActivityOptionsReference>,
    pub is_forward: bool,
    pub assist_token: Option<SpIBinder>,
    pub shareable_activity_token: Option<SpIBinder>,
    pub task_fragment_token: Option<SpIBinder>,
    pub launched_from_bubble: bool,
}

// The factory's component and once-created APP callback envelope are one launch
// reference. Before r.activity is published, performLaunchActivity owns this pair;
// afterwards the original whole record owns it. Clones retain the same objects.
#[derive(Clone)]
pub(super) struct LaunchedActivityReference {
    component: Rc<NativeImageActivity>,
    callbacks: ActivityCallbackReference,
}

impl LaunchedActivityReference {
    // The selected image factory has already produced this Rc and its exact base.
    // Creating the capability here once does not publish r.activity or attach it.
    pub(super) fn from_factory_component(component: NativeImageActivity)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        // instantiate returns Self. This is its single Rc wrapping at the real H
        // factory return, before any Activity.attach or Theme callback can run.
        let component = Rc::new(component);
        // The real H invokes this on the published main queue immediately after its
        // successful factory call; no transport or foreign thread invokes this body.
        let callbacks = unsafe { component.launch_callback_reference()? };
        Ok(Self { component, callbacks })
    }

    pub(super) fn callbacks(&self) -> &ActivityCallbackReference { &self.callbacks }
}

impl std::ops::Deref for LaunchedActivityReference {
    type Target = NativeImageActivity;
    fn deref(&self) -> &Self::Target { &self.component }
}

pub(super) struct ActivityClientRecord {
    token: SpIBinder,
    // Message.obj in H.RELAUNCH_ACTIVITY is this stable Binder token.
    pub(super) relaunch_message_token: native_handler_runtime::ObjectToken,
    assist_token: Option<SpIBinder>,
    shareable_activity_token: Option<SpIBinder>,
    task_fragment_token: Option<SpIBinder>,
    ident: i32,
    intent: Arc<Mutex<crate::native_intent::ParcelledIntent>>,
    referrer: Option<Vec<u16>>,
    voice_interactor: Option<SpIBinder>,
    // Original constructor-null embedding and retained-instance fields. Relaunch may
    // write the actual retained object later; launch never invents one for that branch.
    parent: Option<ActivityCallbackReference>,
    embedded_id: Option<Vec<u16>>,
    last_non_configuration_instances: RefCell<Option<Arc<ActivityNonConfiguration>>>,
    activity_info: Arc<ResolvedActivity>,
    package_info: Arc<super::loaded_package::ProcessLoadedPackage>,
    state: RefCell<Option<Bundle>>,
    persistent_state: RefCell<Option<PersistableBundle>>,
    pending_results: RefCell<Option<Vec<Option<Arc<crate::native_application_thread_client::
        launch_activity_transport::ActivityResultInfo>>>>>,
    pending_new_intents: RefCell<Option<Vec<Option<Arc<crate::native_application_thread_client::
        launch_activity_transport::ReferrerIntent>>>>>,
    profiler_info: Option<Arc<native_application_thread_aidl::aidl::android::app::
        nativeactivitythread::NativeProfilerInfo::NativeProfilerInfo>>,
    pending_options: RefCell<Option<crate::native_activity_options::ActivityOptionsReference>>,
    is_forward: bool,
    launched_from_bubble: bool,
    // The same H that creates/attaches this record, not CURRENT or a token search.
    // CURRENT and H's original capability root the AT; this inward edge cannot cycle
    // AT.mActivities -> record -> AT. Active callback references still root the record.
    main_thread: Weak<MainActivityThreadDispatcher>,
    // The actual APP component, its image and its factory-created same base stay together.
    // Rc is intentionally neither Send nor Sync; Binder senders never carry this record.
    activity: RefCell<Option<LaunchedActivityReference>>,
    // Original r.window is assigned from the virtual getWindow only by resume.
    // This resident binding keeps the same PhoneWindow allocation without retaining
    // the outward SDK lease's Context/ActivityConfigCallback roots back to this record.
    window: RefCell<Option<crate::native_handler_runtime_owner::MainQueueLocalLease<
        crate::native_phone_window::PhoneWindow>>>,
    // Original preserved-window members. The inward Window/manager keep their
    // allocations, not their outward Activity/Context/configuration roots; active
    // removal obtains those same roots locally before calling into the owners.
    pending_remove_window: RefCell<Option<crate::native_handler_runtime_owner::MainQueueLocalLease<
        crate::native_phone_window::PhoneWindow>>>,
    pending_remove_window_manager: RefCell<Option<Arc<crate::native_window_manager_impl::WindowManagerImpl>>>,
    lifecycle_state: Cell<i32>,
    // These are ActivityClientRecord's original fields, not states inferred from the
    // component's on_* return or from Binder transaction acceptance.
    paused: Cell<bool>,
    stopped: Cell<bool>,
    hide_for_now: Cell<bool>,
    starts_not_resumed: Cell<bool>,
    top_resumed_activity: Cell<bool>,
    last_reported_top_resumed_state: Cell<bool>,
    created_configuration: RefCell<Option<Configuration>>,
    override_configuration: RefCell<Option<ConfigurationReference>>,
    temporary_configuration: ConfigurationReference,
    size_configurations: RefCell<Option<SizeConfigurationBuckets>>,
    last_reported_windowing_mode: Cell<i32>,
    pending_config_changes: Cell<i32>,
    preserve_window: Cell<bool>,
    // The once-created callback body has only its internal Weak back-edge to this record.
    activity_config_callback: crate::native_view_root_impl::ActivityConfigCallbackBinding,
}

impl ActivityClientRecord {
    // LaunchActivityItem's real receiver creates the record, not a synthetic Home or Idler.
    // Activity remains null until the actual Instrumentation/newActivity factory completes.
    pub(super) fn new(token: SpIBinder, main_thread: &Rc<MainActivityThreadDispatcher>,
        data: LaunchRecordData) -> Result<Rc<Self>, native_handler_runtime::CallbackFailure> {
        // Original constructor gets its code-bearing LoadedApk from the same ActivityThread,
        // after the supplied ActivityInfo/config fields and before its common init().
        // No Package/Resource query or foreign image factory runs under the registry guard.
        let package_info = main_thread.owner().loaded_packages.activity_package(
            &data.activity_info.package_name, (data.activity_info.uid / 100_000) as u32,
            data.activity_info.uid as u32).map_err(native_handler_runtime::CallbackFailure::new)?;
        Ok(Rc::new_cyclic(|record| Self { token, main_thread: Rc::downgrade(main_thread),
            relaunch_message_token: native_handler_runtime::ObjectToken::new(),
            assist_token: data.assist_token,
            shareable_activity_token: data.shareable_activity_token,
            task_fragment_token: data.task_fragment_token,
            ident: data.ident,
            intent: data.intent,
            referrer: data.referrer,
            voice_interactor: data.voice_interactor,
            parent: None,
            embedded_id: None,
            last_non_configuration_instances: RefCell::new(None),
            activity_info: data.activity_info,
            package_info,
            state: RefCell::new(data.state),
            persistent_state: RefCell::new(data.persistent_state),
            pending_results: RefCell::new(data.pending_results),
            pending_new_intents: RefCell::new(data.pending_new_intents),
            profiler_info: data.profiler_info,
            pending_options: RefCell::new(data.activity_options),
            is_forward: data.is_forward,
            launched_from_bubble: data.launched_from_bubble,
            activity: RefCell::new(None),
            window: RefCell::new(None),
            pending_remove_window: RefCell::new(None),
            pending_remove_window_manager: RefCell::new(None),
            lifecycle_state: Cell::new(PRE_ON_CREATE),
            paused: Cell::new(false),
            stopped: Cell::new(false),
            hide_for_now: Cell::new(false),
            starts_not_resumed: Cell::new(false),
            top_resumed_activity: Cell::new(false),
            last_reported_top_resumed_state: Cell::new(false),
            created_configuration: RefCell::new(None),
            override_configuration: RefCell::new(data.override_configuration),
            temporary_configuration: ConfigurationReference::new(),
            size_configurations: RefCell::new(None),
            last_reported_windowing_mode: Cell::new(0),
            pending_config_changes: Cell::new(0),
            preserve_window: Cell::new(false),
            // LaunchItem executes on this same main_thread's published main queue.
            // Only its inward callback link is portable; the captured Record stays Rc-local.
            activity_config_callback: unsafe {
                crate::native_view_root_impl::ActivityConfigCallbackBinding::new(
                    Rc::new(ActivityConfigCallback::new(record.clone()))) } }))
    }

    pub(super) fn token(&self) -> &SpIBinder { &self.token }
    pub(super) fn assist_token(&self) -> Option<SpIBinder> { self.assist_token.clone() }
    pub(super) fn shareable_activity_token(&self) -> Option<SpIBinder> {
        self.shareable_activity_token.clone()
    }
    pub(super) fn task_fragment_token(&self) -> Option<SpIBinder> {
        self.task_fragment_token.clone()
    }
    pub(super) fn ident(&self) -> i32 { self.ident }
    pub(super) fn intent(&self) -> Arc<Mutex<crate::native_intent::ParcelledIntent>> {
        self.intent.clone()
    }
    pub(super) fn activity_info(&self) -> &Arc<ResolvedActivity> { &self.activity_info }
    pub(super) fn package_info(&self) -> &Arc<super::loaded_package::ProcessLoadedPackage> {
        &self.package_info
    }
    pub(super) fn referrer(&self) -> Option<Vec<u16>> { self.referrer.clone() }
    pub(super) fn voice_interactor(&self) -> Option<SpIBinder> { self.voice_interactor.clone() }
    pub(super) fn parent(&self) -> Option<ActivityCallbackReference> { self.parent.clone() }
    pub(super) fn embedded_id(&self) -> Option<Vec<u16>> { self.embedded_id.clone() }
    pub(super) fn last_non_configuration_instances(&self)
        -> Option<Arc<ActivityNonConfiguration>> {
        self.last_non_configuration_instances.borrow().clone()
    }
    pub(super) fn clear_last_non_configuration_instances(&self) {
        let previous = self.last_non_configuration_instances.borrow_mut().take();
        drop(previous);
    }
    pub(super) fn set_last_non_configuration_instances(&self, retained: Option<Arc<ActivityNonConfiguration>>) {
        let previous = self.last_non_configuration_instances.replace(retained);
        drop(previous);
    }
    pub(super) fn configuration_callback_binding(&self)
        -> crate::native_view_root_impl::ActivityConfigCallbackBinding {
        self.activity_config_callback.clone()
    }
    pub(super) fn is_forward(&self) -> bool { self.is_forward }
    pub(super) fn launched_from_bubble(&self) -> bool { self.launched_from_bubble }
    pub(super) fn state(&self) -> Option<Bundle> { self.state.borrow().clone() }
    pub(super) fn persistent_state(&self) -> Option<PersistableBundle> {
        self.persistent_state.borrow().clone()
    }

    pub(super) fn pending_new_intents(&self) -> Option<Vec<Option<Arc<
        crate::native_application_thread_client::launch_activity_transport::ReferrerIntent>>>> {
        self.pending_new_intents.borrow().clone()
    }
    pub(super) fn clear_pending_new_intents(&self) {
        let old = self.pending_new_intents.borrow_mut().take();
        drop(old);
    }
    pub(super) fn pending_results(&self) -> Option<Vec<Option<Arc<
        crate::native_application_thread_client::launch_activity_transport::ActivityResultInfo>>>> {
        self.pending_results.borrow().clone()
    }
    pub(super) fn clear_pending_results(&self) {
        let old = self.pending_results.borrow_mut().take();
        drop(old);
    }

    pub(super) fn prepare_instance_replacement(&self,
        data: crate::native_application_thread_client::launch_activity_transport::ActivityRelaunchData) {
        // r carries the token, saved state and pending decor into the new Activity.
        let replaced_activity = self.activity.borrow_mut().take();
        let replaced_window = self.window.borrow_mut().take();
        self.set_hide_for_now(false);
        if let Some(results) = data.pending_results {
            self.pending_results.borrow_mut().get_or_insert_with(Vec::new).extend(results);
        }
        if let Some(intents) = data.pending_new_intents {
            self.pending_new_intents.borrow_mut().get_or_insert_with(Vec::new).extend(intents);
        }
        self.set_starts_not_resumed(false);
        self.set_override_configuration(data.override_configuration);
        drop(replaced_window);
        drop(replaced_activity);
    }
    pub(super) fn profiler_info(&self) -> Option<Arc<native_application_thread_aidl::aidl::
        android::app::nativeactivitythread::NativeProfilerInfo::NativeProfilerInfo>> {
        self.profiler_info.clone()
    }
    pub(super) fn set_saved_state(&self, value: Option<Bundle>) {
        let previous = self.state.replace(value);
        drop(previous);
    }
    pub(super) fn set_persistent_state(&self, value: Option<PersistableBundle>) {
        let previous = self.persistent_state.replace(value);
        drop(previous);
    }
    pub(super) fn is_pre_honeycomb(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        match self.activity() {
            Some(activity) => Ok(activity.base_reference().application_target_sdk()? < 11),
            None => Ok(false),
        }
    }
    pub(super) fn is_pre_p(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        match self.activity() {
            Some(activity) => Ok(activity.base_reference().application_target_sdk()? < 28),
            None => Ok(false),
        }
    }
    pub(super) fn is_persistable(&self) -> bool {
        self.activity_info.activity_persistable_mode == 2
    }
    pub(super) fn take_pending_options(&self)
        -> Option<crate::native_activity_options::ActivityOptionsReference> {
        self.pending_options.borrow_mut().take()
    }
    pub(super) fn pending_options(&self)
        -> Option<crate::native_activity_options::ActivityOptionsReference> {
        self.pending_options.borrow().clone()
    }
    pub(super) fn clear_saved_state(&self) {
        let old = self.state.borrow_mut().take();
        drop(old);
        let old = self.persistent_state.borrow_mut().take();
        drop(old);
    }

    pub(super) fn lifecycle_state(&self) -> i32 { self.lifecycle_state.get() }

    // ActivityClientRecord.setState writes the state before the legacy flags. Destroy,
    // restart and unrecognized values retain the flags, as in the original switch.
    pub(super) fn set_state(&self, state: i32) {
        self.lifecycle_state.set(state);
        match state {
            ON_CREATE | ON_STOP => { self.paused.set(true); self.stopped.set(true); }
            ON_START | ON_PAUSE => { self.paused.set(true); self.stopped.set(false); }
            ON_RESUME => { self.paused.set(false); self.stopped.set(false); }
            _ => {}
        }
    }

    pub(super) fn paused(&self) -> bool { self.paused.get() }
    pub(super) fn stopped(&self) -> bool { self.stopped.get() }
    pub(super) fn preserve_window(&self) -> bool { self.preserve_window.get() }
    pub(super) fn set_preserve_window(&self, preserve: bool) { self.preserve_window.set(preserve); }
    pub(super) fn window(&self) -> Option<crate::native_handler_runtime_owner::MainQueueLocalLease<
        crate::native_phone_window::PhoneWindow>> {
        self.window.borrow().clone()
    }

    pub(super) fn pending_remove_window(&self) -> Option<crate::native_handler_runtime_owner::MainQueueLocalLease<
        crate::native_phone_window::PhoneWindow>> {
        self.pending_remove_window.borrow().clone()
    }
    pub(super) fn set_pending_remove_window(&self, window: Option<crate::native_handler_runtime_owner::MainQueueLocalLease<
        crate::native_phone_window::PhoneWindow>>) {
        let previous = self.pending_remove_window.replace(window);
        drop(previous);
    }
    pub(super) fn pending_remove_window_manager(&self)
        -> Option<Arc<crate::native_window_manager_impl::WindowManagerImpl>> {
        self.pending_remove_window_manager.borrow().clone()
    }
    pub(super) fn set_pending_remove_window_manager(&self,
        manager: Option<Arc<crate::native_window_manager_impl::WindowManagerImpl>>) {
        let previous = self.pending_remove_window_manager.replace(manager);
        drop(previous);
    }

    // Called only at ActivityThread's original r.window = activity.getWindow() point.
    // The virtual getter result remains rooted while its same-owner binding is adopted;
    // this does not query ActivityBase or turn an unpaired override into a base Window.
    pub(super) unsafe fn set_window_from_sdk(
        &self, reference: Option<&native_application_abi::Reference>,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        let window = reference.map(|reference|
            crate::native_phone_window::PhoneWindow::binding_from_sdk_reference(reference)).transpose()?;
        let previous = self.window.replace(window);
        drop(previous);
        Ok(())
    }
    pub(super) fn pending_config_changes(&self) -> i32 { self.pending_config_changes.get() }
    #[allow(dead_code)] // Original requestRelaunchActivity accumulation, not fresh Home launch.
    pub(super) fn set_pending_config_changes(&self, changes: i32) { self.pending_config_changes.set(changes); }

    // Original diagnostics read the actual field objects when logging. Do not use a
    // cached state string, token registry, Java hash or reconstructed classname/address.
    pub(super) fn state_string(&self) -> Result<String, native_handler_runtime::CallbackFailure> {
        let mut value = format!("ActivityClientRecord{{paused={}, stopped={}, hideForNow={}, startsNotResumed={}, isForward={}, pendingConfigChanges={}, preserveWindow={}",
            self.paused(), self.stopped(), self.hide_for_now(), self.starts_not_resumed(),
            self.is_forward(), self.pending_config_changes(), self.preserve_window());
        if let Some(activity) = self.activity() {
            let base = activity.base_reference();
            // These two getters are virtual in Activity.java. This actual H keeps the
            // same component rooted while evaluating them, in their original order.
            let resumed = base.is_resumed();
            let stopped = base.is_stopped();
            let finished = unsafe { activity.callbacks().is_finishing()? };
            let destroyed = unsafe { activity.callbacks().is_destroyed()? };
            value.push_str(&format!(", Activity{{resumed={}, stopped={}, finished={}, destroyed={}, startedActivity={}, changingConfigurations={}}}",
                resumed, stopped, finished, destroyed,
                base.started_activity(), base.is_changing_configurations()));
        }
        value.push('}');
        Ok(value)
    }
    pub(super) fn component_short_string(&self) -> Result<String, native_handler_runtime::CallbackFailure> {
        let component = { super::lock_unpoisoned(&self.intent).value.component.clone() };
        Ok(component.ok_or_else(native_throwable_sdk::null_pointer_failure)?.to_short_string())
    }
    pub(super) fn safe_component_short_string(&self) -> String {
        let component = { super::lock_unpoisoned(&self.intent).value.component.clone() };
        component.map_or_else(|| "[Unknown]".to_owned(), |component| component.to_short_string())
    }
    pub(super) fn hide_for_now(&self) -> bool { self.hide_for_now.get() }
    pub(super) fn set_hide_for_now(&self, value: bool) { self.hide_for_now.set(value); }
    pub(super) fn starts_not_resumed(&self) -> bool { self.starts_not_resumed.get() }
    #[allow(dead_code)] // Original handleRelaunchActivityInner writer; no relaunch in this batch.
    pub(super) fn set_starts_not_resumed(&self, value: bool) {
        self.starts_not_resumed.set(value);
    }
    pub(super) fn top_resumed_activity(&self) -> bool { self.top_resumed_activity.get() }
    pub(super) fn set_top_resumed_activity(&self, value: bool) {
        self.top_resumed_activity.set(value);
    }
    pub(super) fn last_reported_top_resumed_state(&self) -> bool {
        self.last_reported_top_resumed_state.get()
    }
    pub(super) fn set_last_reported_top_resumed_state(&self, value: bool) {
        self.last_reported_top_resumed_state.set(value);
    }

    pub(super) fn main_thread(&self) -> Rc<MainActivityThreadDispatcher> {
        self.main_thread.upgrade().expect("original CURRENT/main H roots ActivityThread")
    }

    pub(super) fn override_configuration(&self) -> Option<ConfigurationReference> {
        self.override_configuration.borrow().clone()
    }

    pub(super) fn set_override_configuration(&self, value: ConfigurationReference) {
        let previous = self.override_configuration.replace(Some(value));
        drop(previous);
    }

    pub(super) fn temporary_configuration(&self) -> &ConfigurationReference {
        &self.temporary_configuration
    }

    // reportSizeConfigurations' actual Resources result is the only normal launch
    // writer. Null resources result remains null, not a guessed empty qualifier set.
    pub(super) fn set_size_configurations(&self, values: Option<&[Configuration]>) {
        *self.size_configurations.borrow_mut() = values.map(SizeConfigurationBuckets::new);
    }

    pub(super) fn size_configurations(&self) -> Option<SizeConfigurationBuckets> {
        self.size_configurations.borrow().clone()
    }

    pub(super) fn last_reported_windowing_mode(&self) -> i32 {
        self.last_reported_windowing_mode.get()
    }

    pub(super) fn set_last_reported_windowing_mode(&self, mode: i32) {
        self.last_reported_windowing_mode.set(mode);
    }

    // PhoneWindow attachment passes this same callback identity. Outward Window/ViewRoot
    // references keep the returned whole-record lease; the internal field keeps its binding.
    // The original caller is performLaunchActivity/attach on this Record's main queue.
    pub(super) fn activity_config_callback(self: &Rc<Self>) -> ActivityConfigCallbackReference {
        self.activity_config_callback.retain().expect("live ActivityClientRecord callback")
    }

    pub(super) fn activity(&self) -> Option<LaunchedActivityReference> {
        self.activity.borrow().clone()
    }

    // performLaunchActivity keeps this same factory component as its local strong Rc
    // through attach and setTheme, then publishes it at the original point before onCreate.
    // No early r.activity assignment or second component/base construction is used.
    pub(super) fn set_activity(&self, activity: LaunchedActivityReference) {
        // The pair is made before attach/setTheme but enters this field only at the
        // original line 3760, immediately before the Instrumentation onCreate call.
        // Never make a second callback capability while transferring this root.
        assert!(activity.base_reference().same_instance(&activity.callbacks.base_reference()));
        let old = self.activity.replace(Some(activity));
        drop(old);
    }

    pub(super) fn activity_base_reference(&self) -> Option<ActivityBaseReference> {
        self.activity().map(|activity| activity.base_reference())
    }

    // handleLaunchActivity sets this only after performLaunchActivity returned a non-null
    // Activity, before reportSizeConfigurations/pending-actions work. Relaunch retains its
    // original separate writer; this field is not initialized from a fake default config.
    pub(super) fn set_created_configuration(&self, configuration: Configuration) {
        let previous = self.created_configuration.replace(Some(configuration));
        drop(previous);
    }

    pub(super) fn created_configuration(&self) -> Option<Configuration> {
        self.created_configuration.borrow().clone()
    }

    pub(super) fn clear_created_configuration(&self) {
        self.created_configuration.borrow_mut().take();
    }
}

impl crate::native_view_root_impl::ActivityConfigCallbackRecord for ActivityClientRecord {
    fn activity_config_callback_binding(&self) -> crate::native_view_root_impl::ActivityConfigCallbackBinding {
        self.activity_config_callback.clone()
    }
}
