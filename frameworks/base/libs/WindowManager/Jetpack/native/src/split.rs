// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! OEM SplitController's constructor, rules and original empty transaction prefix.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{abi::{Rule, SplitCallback}, data_producer::Consumer,
    folding::{CommonFoldingFeature, DeviceStateFoldingFeatureProducer}, layout::WindowLayoutComponent,
    owner::{boundary, current_application}};
use native_framework::{native_activity::{ActivityBaseReference, ActivityMonitor, Instrumentation},
    native_activity_task_manager_framework::{activity_client::ActivityClient, window_organizer},
    native_application::{register_activity_lifecycle_callbacks, ActivityLifecycleCallback},
    native_activity_thread_package_manager, native_application_abi::{ActivityEvent, Reference},
    native_handler_runtime::{CallbackFailure, Handler, Looper}, native_monitor_client::Monitor,
    native_system_properties, native_throwable_sdk};
use binder::{binder_impl::BorrowedParcel, StatusCode};
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex, atomic::{AtomicI32, Ordering}};

static ENABLE_SHELL_TRANSITIONS: Lazy<bool> = Lazy::new(||
    native_system_properties::get_boolean("persist.wm.debug.shell_transit", true)
        .expect("original boolean SystemProperties reader has no failure branch"));

pub(crate) fn initialize_class() {
    // Original `new SplitController` initializes this class before evaluating
    // its constructor arguments. Failed construction does not reset the snapshot.
    let _ = *ENABLE_SHELL_TRANSITIONS;
}

struct EmptyTransaction { origin: AtomicI32 }
struct State {
    monitor: Monitor,
    rules: Mutex<Vec<Rule>>,
    callback: Mutex<Option<SplitCallback>>,
    // Original mCurrentTransaction. It is not an always-successful WCT delegate.
    transaction: Mutex<Option<Arc<EmptyTransaction>>>,
    // Original initially empty SparseArray. No creation writer is supplied by this
    // construction-only surface; matching/nonempty WCT remains separately unpaired.
    task_containers: Mutex<Vec<native_framework::native_application_abi::LocalFieldValue>>,
    _handler: Handler,
    _layout: Arc<WindowLayoutComponent>,
}

/// Same SplitController object plus its original inner Binder's outward lease.
/// The Binder owns State; State never owns the Binder, preventing an ARC self-cycle.
/// Escaped Binder/lifecycle/producer leases keep partial construction alive too.
pub struct SplitController { state: Arc<State>, organizer: window_organizer::TaskFragmentOrganizer }
struct OrganizerCallback { state: Arc<State> }
impl window_organizer::TaskFragmentOrganizerCallback for OrganizerCallback {
    fn on_transaction_ready(&self, _data: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
        // No TaskFragmentTransaction is produced by an empty WCT or registration.
        // Do not acknowledge a nonempty transaction outside this admitted surface.
        let _same_partial_controller = &self.state;
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}
struct ActivityStartMonitor;
impl ActivityMonitor for ActivityStartMonitor {
    fn ignore_matching_specific_intents(&self) -> bool { true }
}

impl SplitController {
    pub(crate) fn new(layout: Arc<WindowLayoutComponent>, folding: Arc<DeviceStateFoldingFeatureProducer>)
        -> Result<Arc<Self>, CallbackFailure> {
        let handler = Handler::new_on_queue(Looper::main_queue().as_ref())?;
        let state = Arc::new(State { monitor: Monitor::new(), rules: Mutex::new(Vec::new()),
            callback: Mutex::new(None), transaction: Mutex::new(None), task_containers: Mutex::new(Vec::new()),
            _handler: handler, _layout: layout });
        let organizer = window_organizer::TaskFragmentOrganizer::new(Arc::new(OrganizerCallback { state: state.clone() }));
        let owner = Arc::new(Self { state, organizer });
        // SplitPresenter's super/field prefix creates this actual organizer first.
        // register does not clear identity; ATMS owns the retained registration.
        owner.organizer.register()?;
        if !*ENABLE_SHELL_TRANSITIONS {
            return Err(boundary("Original legacy split RemoteAnimation registration is not paired"));
        }
        // TransactionManager is already initialized with its original null current record.
        // The first ActivityThread read occurs AFTER presenter registration.
        let thread = native_activity_thread_package_manager::current_activity_thread()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let application = current_application()?;
        register_activity_lifecycle_callbacks(&application, owner.clone());
        let instrumentation = Instrumentation::from_owner(thread.get_instrumentation()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        instrumentation.add_monitor(Arc::new(ActivityStartMonitor));
        let target = owner.clone();
        let callback: Arc<Consumer<Vec<CommonFoldingFeature>>> = Arc::new(move |features| target.folding_changed(features));
        folding.add(callback)?;
        Ok(owner)
    }
    /// Original Component.setEmbeddingRules: retains all translated same-rule predicates.
    pub fn set_rules(&self, rules: &[Rule]) {
        let _lock = self.state.monitor.enter();
        // Java clears first, then adds all; releasing old predicates must complete
        // under the same recursive monitor, before the newly supplied set is retained.
        let old = std::mem::take(&mut *self.state.rules.lock().unwrap_or_else(|e| e.into_inner()));
        drop(old);
        self.state.rules.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(rules);
    }
    /// Original setSplitInfoCallback replaces mEmbeddingCallback before its update.
    pub fn set_callback(&self, callback: SplitCallback) -> Result<(), CallbackFailure> {
        let _lock = self.state.monitor.enter();
        let old = self.state.callback.lock().unwrap_or_else(|e| e.into_inner()).replace(callback);
        drop(old);
        self.update_callback()
    }
    fn update_callback(&self) -> Result<(), CallbackFailure> {
        if self.state.callback.lock().unwrap_or_else(|e| e.into_inner()).is_none() { return Ok(()); }
        if !self.state.task_containers.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            return Err(boundary("Original nonempty SplitInfo state is outside construction surface"));
        }
        // Original current=[] and mLastReported=[] compare equal. No synthetic
        // initial empty callback is made, despite a callback having been registered.
        Ok(())
    }
    fn start_transaction(&self) -> Result<Arc<EmptyTransaction>, CallbackFailure> {
        let previous = self.state.transaction.lock().unwrap_or_else(|e| e.into_inner()).take();
        if previous.is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"The previous transaction has not been applied or aborted,".to_utf16_vec())));
        }
        let transaction = Arc::new(EmptyTransaction { origin: AtomicI32::new(0) });
        *self.state.transaction.lock().unwrap_or_else(|e| e.into_inner()) = Some(transaction.clone());
        Ok(transaction)
    }
    fn apply_empty(&self, transaction: &Arc<EmptyTransaction>) -> Result<(), CallbackFailure> {
        let mut current = self.state.transaction.lock().unwrap_or_else(|e| e.into_inner());
        if !current.as_ref().map_or(false, |value| Arc::ptr_eq(value, transaction)) {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"This transaction has already been apply() or abort().".to_utf16_vec())));
        }
        // TaskFragmentOrganizer.applyTransaction returns before getController when WCT.isEmpty.
        // This genuine empty record is not used for any nonempty update branch.
        *current = None;
        Ok(())
    }
    fn folding_changed(&self, _features: &[CommonFoldingFeature]) -> Result<(), CallbackFailure> {
        let _lock = self.state.monitor.enter();
        let transaction = self.start_transaction()?;
        if !self.state.task_containers.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
            return Err(boundary("Original occupied TaskContainer folding update is not paired"));
        }
        self.apply_empty(&transaction)
    }
    /// Original unregister consumes no replacement Binder identity. Constructor failures
    /// do not invoke this as compensation; later explicit users call the original method.
    // Preserve the original explicit organizer operation; the selected component surface
    // does not invoke it. Drop/death must not acquire an automatic unregister compensation.
    #[allow(dead_code)]
    pub fn unregister_organizer(&self) -> Result<(), CallbackFailure> {
        self.organizer.unregister()
    }
    fn empty_containers(&self) -> Result<(), CallbackFailure> {
        if self.state.task_containers.lock().unwrap_or_else(|e| e.into_inner()).is_empty() { Ok(()) }
        else { Err(boundary("Window occupied TaskContainer/WCT suffix is outside the selected Home path")) }
    }
    unsafe fn task_fragment_token(activity: &ActivityBaseReference)
        -> Result<Option<binder::SpIBinder>, CallbackFailure> {
        let thread = native_activity_thread_package_manager::current_activity_thread()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(thread.activity_task_fragment_token(activity.activity_token().as_ref()))
    }
    unsafe fn matched_rule(&self, activity: &Reference, kind: u32, always_expand: bool)
        -> Result<Option<Rule>, CallbackFailure> {
        // Original set iteration retains each rule across its SDK predicate invocation.
        // Never keep an extra Rust field guard while that foreign callback can reenter.
        let rules = self.state.rules.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for rule in rules {
            if rule.kind != kind || (kind == 0 && rule.always_expand != always_expand) { continue; }
            let mut matched = false;
            let failure = (rule.matches_activity)(rule.object.as_ptr(),
                &crate::predicate::activity_view(activity), &mut matched);
            if !failure.is_null() { return Err(CallbackFailure::from_owned_handle(failure)); }
            if matched { return Ok(Some(rule)); }
        }
        Ok(None)
    }
    fn check_parent_bounds(rule: &Rule, config: &native_framework::native_configuration::Configuration) -> bool {
        let density = if config.density_dpi > 0 { config.density_dpi as f32 / 160.0 } else { 1.0 };
        let rect = if config.window.bounds.right > config.window.bounds.left
            && config.window.bounds.bottom > config.window.bounds.top {
            config.window.bounds
        } else {
            config.window.max_bounds
        };
        let (width, height) = if rect.right > rect.left && rect.bottom > rect.top {
            (rect.right - rect.left, rect.bottom - rect.top)
        } else if config.screen_width_dp > 0 && config.screen_height_dp > 0 {
            ((config.screen_width_dp as f32 * density + 0.5) as i32,
             (config.screen_height_dp as f32 * density + 0.5) as i32)
        } else {
            return false;
        };
        if width <= 0 || height <= 0 { return false; }
        let dp_to_px = |dp: i32| (dp as f32 * density + 0.5) as i32;
        if rule.min_width_dp > 0 && width < dp_to_px(rule.min_width_dp) { return false; }
        if rule.min_height_dp > 0 && height < dp_to_px(rule.min_height_dp) { return false; }
        if rule.min_smallest_width_dp > 0 && width.min(height) < dp_to_px(rule.min_smallest_width_dp) {
            return false;
        }
        let max_ratio = if height >= width {
            rule.max_aspect_ratio_portrait
        } else {
            rule.max_aspect_ratio_landscape
        };
        if max_ratio < 0.0 {
            return false;
        }
        if max_ratio > 0.0 {
            let ratio = width.max(height) as f32 / width.min(height) as f32;
            if ratio > max_ratio { return false; }
        }
        true
    }
    unsafe fn placeholder(&self, reference: &Reference, activity: &ActivityBaseReference)
        -> Result<(), CallbackFailure> {
        if activity.virtual_is_finishing()? { return Ok(()); }
        self.empty_containers()?;
        if let Some(rule) = self.matched_rule(reference, 1, false)? {
            // Original SplitController.launchPlaceholderIfNecessary ->
            // SplitPresenter.computeSplitAttributes checks rule.checkParentMetrics(taskWindowMetrics).
            // When parent bounds do not satisfy minWidthDp/minHeightDp/minSmallestWidthDp/maxAspectRatio,
            // SplitPresenter returns EXPAND_CONTAINERS_ATTRIBUTES and shouldShowSplit is false.
            let config = activity.resources_configuration()?;
            if Self::check_parent_bounds(&rule, &config) {
                return Err(boundary("Window matched placeholder launch/nonempty WCT is outside the selected Home path"));
            }
        }
        Ok(())
    }
    unsafe fn resolve_created(&self, reference: &Reference, activity: &ActivityBaseReference)
        -> Result<(), CallbackFailure> {
        // Original PIP test invokes virtual Resources first; finishing is short-circuited.
        if activity.resources_configuration()?.window.windowing_mode == 2
            || activity.virtual_is_finishing()? { return Ok(()); }
        self.empty_containers()?;
        if Self::task_fragment_token(activity)?.is_some() {
            let mut message = "Activity is in a TaskFragment that is not recorded by the organizer. r="
                .to_utf16_vec();
            message.extend(activity.virtual_object_to_string()?.unwrap_or_else(|| "null".to_utf16_vec()));
            native_framework::native_log_output::record_utf16(0, 3,
                &"SplitController".to_utf16_vec(), &message);
            return Ok(());
        }
        if self.matched_rule(reference, 0, true)?.is_some() {
            return Err(boundary("Window matched expand/nonempty WCT is outside the selected Home path"));
        }
        self.placeholder(reference, activity)?;
        // Empty genuine containers imply no requested split or active split, but do
        // NOT skip the original ActivityClient/ATMS query of the physical same Task.
        let below = ActivityClient::get_instance().get_activity_token_below(activity.activity_token().as_ref())?;
        if let Some(below) = below {
            let thread = native_activity_thread_package_manager::current_activity_thread()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let _same_below_activity = thread.get_activity(Some(&below));
            // Selected tracker contains Activity/PlaceholderRule, not SplitPairRule;
            // original pair-rule scan and then absent active-split both return false.
        }
        Ok(())
    }
}
impl ActivityLifecycleCallback for SplitController {
    unsafe fn dispatch(&self, event: ActivityEvent, activity_reference: &Reference, _state: Option<&mut Reference>)
        -> Result<(), CallbackFailure> {
        if !matches!(event, ActivityEvent::PreCreated | ActivityEvent::PostCreated
            | ActivityEvent::ConfigurationChanged | ActivityEvent::PostDestroyed) { return Ok(()); }
        let activity = ActivityBaseReference::from_borrowed_activity_reference(activity_reference)
            .ok_or_else(|| boundary("Window Activity reference is not issued by its original owner"))?;
        if activity.is_child() { return Ok(()); }
        let _lock = self.state.monitor.enter();
        match event {
            ActivityEvent::PreCreated => {
                let _activity_token = activity.activity_token();
                if Self::task_fragment_token(&activity)?.is_none() { return Ok(()); }
                self.empty_containers()
            }
            ActivityEvent::PostCreated => {
                let transaction = self.start_transaction()?;
                transaction.origin.store(1 /* TRANSIT_OPEN */, Ordering::Relaxed);
                self.resolve_created(activity_reference, &activity)?;
                self.update_callback()?;
                self.apply_empty(&transaction)
            }
            ActivityEvent::ConfigurationChanged => {
                let transaction = self.start_transaction()?;
                if !activity.virtual_is_finishing()?
                    && activity.resources_configuration()?.window.windowing_mode != 2 {
                    self.placeholder(activity_reference, &activity)?;
                }
                self.apply_empty(&transaction)
            }
            ActivityEvent::PostDestroyed => {
                if !activity.virtual_is_finishing()? { return Ok(()); }
                let _activity_token = activity.activity_token();
                self.empty_containers()?;
                self.update_callback()
            }
            _ => unreachable!("selected original lifecycle callbacks"),
        }
    }
}
