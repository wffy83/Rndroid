// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original default Instrumentation object used by ActivityThread's non-instrumented bind.
//! These bodies are not the APP lifecycle implementation and never imply a super call.
use crate::native_activity::{ActivityBaseReference, ActivityCallbackReference, ActivityMainThread};
use native_application_abi::Reference;
use crate::native_bundle_object::BundleReference as Bundle;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use crate::native_persistable_bundle::PersistableBundle;
use std::sync::{Arc, Mutex};
use std::sync::atomic::Ordering;

/// The original Instrumentation owner. One constructed object is passed through bind and
/// Activity.attach; H must not create a replacement at every lifecycle call. Its original
/// waiting/monitor collections start null, not empty substitutes for registered monitors.
pub struct Instrumentation {
    // Original mThread; basicInit assigns the actual already-created ActivityThread.
    // This opaque lease never exposes or destroys its thread-affine Rc off main.
    // The allocating AT retains its independent strong main slot. Activity -> same
    // Instrumentation -> main-H -> Record is an inward cycle, not an escaped call root.
    thread: Mutex<Option<crate::native_handler_runtime_owner::MainQueueLocalBinding<dyn ActivityMainThread>>>,
    sync: Monitor,
    collections: Mutex<Collections>,
    // Field initialization performs the original new Bundle even on the default path.
    _performance_metrics: Bundle,
    _animation_complete_lock: Monitor,
}

struct Collections {
    waiting_activities: Option<Vec<native_application_abi::LocalFieldValue>>,
    activity_monitors: Option<Vec<Arc<dyn ActivityMonitor>>>,
}

/// Original ActivityMonitor object, retained by Instrumentation's nullable ArrayList.
/// Same-platform extensions supply their actual monitor, not a copied Instrumentation owner.
pub trait ActivityMonitor: Send + Sync {
    /// Original default constructor sets this bit, making match return false before Context,
    /// Activity, IntentFilter and class-name access. Other constructor branches remain explicit.
    fn ignore_matching_specific_intents(&self) -> bool;
}

impl Instrumentation {
    /// Allocator-owned projection of ActivityThread's retained original Instrumentation.
    /// The process-current field owner never interprets this owner crate's Rust layout.
    pub fn from_owner(owner: Arc<dyn std::any::Any + Send + Sync>) -> Result<Arc<Self>, CallbackFailure> {
        owner.downcast::<Self>().map_err(|_| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "Instrumentation reference was not issued by its allocating owner")))
    }
    /// Original addMonitor(ActivityMonitor), holding mSync while initializing and appending.
    /// Duplicate object registrations remain duplicate list entries.
    pub fn add_monitor(&self, monitor: Arc<dyn ActivityMonitor>) {
        let _sync = self.sync.enter();
        self.collections.lock().unwrap_or_else(|e| e.into_inner())
            .activity_monitors.get_or_insert_with(Vec::new).push(monitor);
    }

    /// Original removeMonitor removes the first same-object default-equals entry.
    /// Any already retained dispatch root remains live through the synchronous call.
    pub fn remove_monitor(&self, monitor: &Arc<dyn ActivityMonitor>) {
        let _sync = self.sync.enter();
        let removed = {
            let mut collections = self.collections.lock().unwrap_or_else(|e| e.into_inner());
            collections.activity_monitors.as_mut().and_then(|monitors| {
                monitors.iter().position(|candidate|
                    Arc::as_ptr(candidate).cast::<()>() == Arc::as_ptr(monitor).cast::<()>())
                    .map(|index| monitors.remove(index))
            })
        };
        drop(removed);
    }
    /// Original public Instrumentation() declaration/field initialization. No runner,
    /// instrumented Context, waiting activity or ActivityMonitor is invented here.
    pub fn new() -> Arc<Self> {
        Arc::new(Self { thread: Mutex::new(None), sync: Monitor::new(), collections: Mutex::new(Collections {
            waiting_activities: None, activity_monitors: None }),
            _performance_metrics: Bundle::new(), _animation_complete_lock: Monitor::new() })
    }

    /// Original basicInit changes only mThread. It must not initialize the nullable
    /// instrumentation Context, watchers or queues as if an instrumented bind had run.
    pub fn basic_init(&self,
        thread: crate::native_handler_runtime_owner::MainQueueLocalLease<dyn ActivityMainThread>) {
        let previous = self.thread.lock().unwrap_or_else(|error| error.into_inner())
            .replace(thread.inward_binding());
        drop(previous);
    }

    /// Original newActivity obtains its package from this actual Intent, chooses the
    /// AppComponentFactory through the original mThread, then invokes it synchronously.
    /// The typed invocation is supplied by the allocating platform owner, not an APP Rust
    /// callback: the same LoadedApk/image owns both its factory and component constructor.
    /// ClassLoader is a removed VM implementation mechanism; it is not a new package lookup.
    /// # Safety
    /// Called on the attached main owner; the invocation must consume the selected same
    /// LoadedApk projection and retain the original Intent throughout the factory call.
    pub unsafe fn new_activity<T>(&self, class_name: &str,
        intent: &Arc<Mutex<crate::native_intent::ParcelledIntent>>,
        instantiate: impl FnOnce(Arc<dyn std::any::Any + Send + Sync>, &str,
            &Arc<Mutex<crate::native_intent::ParcelledIntent>>) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        let package = intent.lock().unwrap_or_else(|error| error.into_inner())
            .value.component.as_ref().map(|component| component.package_name().to_owned());
        let Some(package) = package else {
            crate::native_log_output::error_record(crate::native_log_output::MAIN, "Instrumentation",
                "No pkg specified, disabling AppComponentFactory");
            return Err(CallbackFailure::new(InstrumentationCollectionUnpaired(
                "default factory for an Intent without a component package")));
        };
        let binding = self.thread.lock().unwrap_or_else(|error| error.into_inner()).clone();
        let Some(binding) = binding else {
            // The original app-created Instrumentation logs with a new Throwable before
            // using DEFAULT. That unselected producer is not replaced by an empty factory.
            return Err(CallbackFailure::new(InstrumentationCollectionUnpaired(
                "uninitialized Instrumentation Throwable/default factory")));
        };
        let thread = binding.rooted().ok_or_else(|| CallbackFailure::new(
            InstrumentationCollectionUnpaired("retired Instrumentation ActivityThread")))?;
        let main = thread.borrow_on_owner();
        let package = match main.peek_code_package(&package)? {
            Some(package) => package,
            None => main.system_code_package()?,
        };
        // No member/Intent guard spans factory construction, a callback, or its failure.
        // The local main lease and package root remain live until the constructor returns.
        instantiate(package, class_name, intent)
    }

    /// Original default onException returns false; it does not consume or replace the
    /// original exception. Instrumented overrides require their real selected producer.
    pub fn on_exception(&self, _object: Option<&Reference>, _failure: &CallbackFailure) -> bool { false }

    /// Original notification uses this Instrumentation's existing animation-complete lock.
    /// It neither creates a waiter nor substitutes another Activity's completion state.
    pub fn on_enter_animation_complete(&self) {
        self._animation_complete_lock.enter().notify_all();
    }

    /// callActivityOnCreate calls the Activity's nonvirtual performCreate between its
    /// two Instrumentation helpers, not onCreate directly. The persistent overload may
    /// pass null; Activity.performCreate itself selects the override by actual non-nullness.
    /// # Safety
    /// callback is this base's actual factory component on its original calling owner.
    pub unsafe fn call_activity_on_create(&self, base: &ActivityBaseReference,
        callback: &ActivityCallbackReference, state: Option<&Bundle>,
        persistent_state: Option<&PersistableBundle>) -> Result<(), CallbackFailure> {
        self.pre_perform_create()?;
        base.perform_create(callback, state, persistent_state)?;
        self.post_perform_create()
    }

    /// # Safety
    /// The actual original synchronous call is on this component's calling owner.
    pub unsafe fn call_activity_on_start(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> { callback.on_start() }

    /// Original callActivityOnRestart invokes the actual derived receiver.
    /// # Safety
    /// The same Activity component and code are rooted on their original calling owner.
    pub unsafe fn call_activity_on_restart(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> { callback.on_restart() }

    /// Original ReferrerIntent overload restores mReferrer even when the APP throws.
    /// # Safety
    /// Original Instrumentation and its same Activity are live on the main owner.
    pub unsafe fn call_activity_on_new_intent(&self, callback: &ActivityCallbackReference,
        referrer: Option<Vec<u16>>, make_intent: impl FnOnce() -> Result<native_application_abi::Reference, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let base = callback.base_reference();
        let old = std::mem::replace(&mut base.0.attachment.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).referrer, referrer);
        let result = make_intent().and_then(|intent| base.perform_new_intent(callback, &intent));
        let retired = std::mem::replace(&mut base.0.attachment.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).referrer, old);
        drop(retired);
        result
    }

    /// The two original callActivityOnPostCreate overloads invoke the corresponding
    /// virtual Activity method. A null PersistentBundle does not collapse the overload.
    /// # Safety
    /// callback and both borrowed state objects are rooted on their actual callback owner.
    pub unsafe fn call_activity_on_post_create(&self, callback: &ActivityCallbackReference,
        state: Option<&Bundle>, persistent_state: Option<&PersistableBundle>,
        persistent_overload: bool) -> Result<(), CallbackFailure> {
        callback.on_post_create(state, persistent_state, persistent_overload)
    }

    /// mResumed is written here, before the actual APP override. An exception from that
    /// override preserves this prefix; monitors run only after a successful onResume.
    /// # Safety
    /// base and callback name the same factory-produced Activity on its calling owner.
    pub unsafe fn call_activity_on_resume(&self, base: &ActivityBaseReference,
        callback: &ActivityCallbackReference) -> Result<(), CallbackFailure> {
        base.0.resumed.store(true, Ordering::Relaxed);
        callback.on_resume()?;
        self.post_perform_create()
    }

    /// # Safety
    /// The original synchronous call is on this actual component's calling owner.
    pub unsafe fn call_activity_on_stop(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> { callback.on_stop() }

    /// Original Instrumentation invokes the same Activity's nonvirtual save wrapper.
    /// # Safety
    /// The actual component, image and state allocations are rooted on their owner thread.
    pub unsafe fn call_activity_on_save_instance_state(&self, callback: &ActivityCallbackReference,
        state: &Bundle, persistent: Option<&PersistableBundle>, persistent_overload: bool)
        -> Result<(), CallbackFailure> {
        callback.base_reference().perform_save_instance_state(callback, state, persistent, persistent_overload)
    }

    /// Original Instrumentation invokes the same Activity's nonvirtual restore wrapper.
    /// # Safety
    /// The actual component, image and borrowed states are rooted on the synchronous owner.
    pub unsafe fn call_activity_on_restore_instance_state(&self, callback: &ActivityCallbackReference,
        state: Option<&Bundle>, persistent: Option<&PersistableBundle>, persistent_overload: bool)
        -> Result<(), CallbackFailure> {
        callback.base_reference().perform_restore_instance_state(callback, state, persistent, persistent_overload)
    }

    /// Dispatches the first virtual in ActivityThread.performUserLeavingActivity.
    /// # Safety
    /// The rooted callback names the Activity on its original MAIN owner.
    pub unsafe fn call_activity_on_picture_in_picture_requested(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        callback.on_picture_in_picture_requested()
    }

    /// Original Instrumentation callActivityOnUserLeaving enters Activity.performUserLeaving.
    /// # Safety
    /// The rooted callback names the Activity on its original MAIN owner.
    pub unsafe fn call_activity_on_user_leaving(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        callback.base_reference().perform_user_leaving(callback)
    }

    /// Original callActivityOnPause enters the same Activity's nonvirtual performPause;
    /// calling its virtual onPause directly would omit the real prefix and suffix.
    /// # Safety
    /// base/callback are the same factory pair, rooted on their actual synchronous owner.
    pub unsafe fn call_activity_on_pause(&self, base: &ActivityBaseReference,
        callback: &ActivityCallbackReference) -> Result<(), CallbackFailure> {
        base.perform_pause(callback)
    }

    /// Original callActivityOnDestroy enters the nonvirtual performDestroy on this base.
    /// Component/factory destruction is not the Activity's lifecycle callback.
    /// # Safety
    /// The original component, base and image remain rooted on their callback owner.
    pub unsafe fn call_activity_on_destroy(&self, base: &ActivityBaseReference,
        callback: &ActivityCallbackReference) -> Result<(), CallbackFailure> {
        base.perform_destroy(callback)
    }

    fn pre_perform_create(&self) -> Result<(), CallbackFailure> {
        if self.collections.lock().unwrap_or_else(|error| error.into_inner())
            .waiting_activities.is_none() { return Ok(()); }
        let _monitor = self.sync.enter();
        // The default bind has a genuine constructor-null collection. A selected test
        // Instrumentation's filterEquals/ActivityGoing must not be replaced by no-op.
        Err(CallbackFailure::new(InstrumentationCollectionUnpaired("ActivityWaiter")))
    }

    fn post_perform_create(&self) -> Result<(), CallbackFailure> {
        if self.collections.lock().unwrap_or_else(|error| error.into_inner())
            .activity_monitors.is_none() { return Ok(()); }
        let _monitor = self.sync.enter();
        let monitors = self.collections.lock().unwrap_or_else(|e| e.into_inner())
            .activity_monitors.clone().unwrap_or_default();
        for monitor in monitors {
            // ActivityMonitor.match's original first guard; it does not evaluate any
            // Activity/Intent fields for the OEM's default ActivityStartMonitor.
            if monitor.ignore_matching_specific_intents() { continue; }
            return Err(CallbackFailure::new(InstrumentationCollectionUnpaired("ActivityMonitor.match")));
        }
        Ok(())
    }
}

#[derive(Debug)]
struct InstrumentationCollectionUnpaired(&'static str);
impl std::fmt::Display for InstrumentationCollectionUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Native Instrumentation has not paired the original {} receiver", self.0)
    }
}
impl std::error::Error for InstrumentationCollectionUnpaired {}
