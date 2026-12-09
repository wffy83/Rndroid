// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Independent `new AnimationHandler()` instances in the one Framework owner.
//! The older TLS animation-count query does not create or own these instances.

#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use native_application_abi::{Reference, SourceLease};
use native_handler_runtime::CallbackFailure;
use crate::native_choreographer_client::{Choreographer, FrameCallback, FrameCallbackBinding, RunnableCallback, CALLBACK_COMMIT};
use std::sync::OnceLock;
use std::io;
use std::any::Any;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

struct ClassState {
    // The Java class initializer reads this once, on the first active use of the class.
    animator_pausing_enabled: AtomicBool,
    override_animator_pausing_system_property: AtomicBool,
}

static CLASS: OnceLock<Result<ClassState, String>> = OnceLock::new();

fn initialize_class() -> Result<&'static ClassState, CallbackFailure> {
    CLASS
        .get_or_init(|| {
            native_system_properties::get_boolean("framework.pause_bg_animations.enabled", true)
                .map(|enabled| ClassState {
                    animator_pausing_enabled: AtomicBool::new(enabled),
                    override_animator_pausing_system_property: AtomicBool::new(false),
                })
                .map_err(|error| error.to_string())
        })
        .as_ref()
        .map_err(|error| {
            CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other,
                format!("AnimationHandler class initialization: {error}"),
            ))
        })
}

#[allow(dead_code)]
struct SfVsyncFrameCallbackProvider {
    // The provider retains the original getSfInstance result; legacy API-shaped
    // construction may supply null. Do not substitute the UI Choreographer.
    choreographer: Option<native_application_abi::SharedReference>,
}

#[derive(Clone)]
struct Registration {
    callback: Arc<dyn AnimationFrameCallback>,
    // This is the original callback's whole-object/code lease, held by the resident
    // registration and active/commit stack, not a last root inside foreign release code.
    source: Option<SourceLease>,
}
impl Registration {
    fn failure(&self, original: CallbackFailure) -> CallbackFailure {
        // CapturedError and this SourceLease guard are resident Framework code,
        // independent of the supplying component/image retained inside it.
        original
    }
}

#[allow(dead_code)]
enum Provider { Default(crate::native_choreographer::ChoreographerBinding), Sf(SfVsyncFrameCallbackProvider) }

/// Original AnimationHandler.AnimationFrameCallback platform interface. No callback is
/// implicitly successful; the actual ValueAnimator supplies both method bodies.
pub trait AnimationFrameCallback: Send + Sync {
    /// Same callback's actual ObjectAnimator facet; all other callbacks are null.
    fn object_animator(&self) -> Option<Arc<dyn ObjectAnimatorCallback>> { None }
    /// Original instanceof Animator over this same complete callback object.
    /// Non-Animator callbacks return null; an Animator supplies its real facet.
    fn animator(&self) -> Option<&dyn crate::native_animator::Animator>;
    /// Actual original timing pulse in Android uptime milliseconds.
    fn do_animation_frame(&self, frame_time: i64) -> Result<bool, CallbackFailure>;
    /// Actual original post-traversal commit callback.
    fn commit_animation_frame(&self, frame_time: i64) -> Result<(), CallbackFailure>;
}

/// Original ObjectAnimator target/property values held during auto-cancel matching.
pub struct AutoCancelKey {
    /// Zero is the original null weak target; nonzero is its actual allocation.
    pub target: usize,
    /// Original ordered PVH property names, preserving null.
    pub names: Vec<Option<Vec<u16>>>,
    /// Actual promoted target/code survives comparison and its release return.
    pub target_source: Option<SourceLease>,
}
/// Actual ObjectAnimator subset called by AnimationHandler.autoCancelBasedOn.
pub trait ObjectAnimatorCallback: Send + Sync {
    /// Candidate old animator's original mAutoCancel field.
    fn auto_cancel_enabled(&self) -> bool;
    /// Original getValues then getTarget against this SAME object.
    fn auto_cancel_key(&self) -> Result<AutoCancelKey, CallbackFailure>;
    /// Original virtual Animator.cancel, without the Handler's list lock held.
    fn cancel_for_auto_cancel(&self) -> Result<(), CallbackFailure>;
}

// Java callback identity is this allocation, not a possibly non-unique trait vtable.
fn same_callback(left: &Arc<dyn AnimationFrameCallback>, right: &Arc<dyn AnimationFrameCallback>) -> bool {
    std::ptr::eq(Arc::as_ptr(left).cast::<()>(), Arc::as_ptr(right).cast::<()>())
}

#[allow(dead_code)]
struct InstanceState {
    delayed_callback_start_time: Vec<(Arc<dyn AnimationFrameCallback>, i64)>,
    animation_callbacks: Vec<Option<Registration>>,
    commit_callbacks: Vec<Registration>,
    provider: Option<Provider>,
    paused_animators: Vec<Registration>,
    // Each entry is the original WeakReference<Object>, including nullable referents.
    animator_requestors: Vec<Option<Weak<dyn Any + Send + Sync>>>,
    list_dirty: bool,
}

/// The original AnimationHandler instance, also used by new/SF construction. Field guards
/// protect only fields; Choreographer, callbacks and final source release run outside them.
pub struct AnimationHandler {
    state: Mutex<InstanceState>,
    same: Weak<Self>,
    frame: Mutex<Option<FrameCallbackBinding>>,
    pauser: Mutex<Option<FrameCallbackBinding>>,
}

impl AnimationHandler {
    /// Original reverse live-list auto-cancel; only the candidate OLD ObjectAnimator
    /// flag enables cancellation. No list/field lock crosses target acquisition.
    pub fn auto_cancel_based_on(&self,incoming:&dyn ObjectAnimatorCallback)
        ->Result<(),CallbackFailure>{
        let size=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animation_callbacks.len();
        for index in (0..size).rev(){
            let candidate=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .animation_callbacks.get(index).cloned()
                .ok_or_else(||unpaired("reentrant auto-cancel ArrayList index"))?;
            let Some(candidate)=candidate else{continue;};
            let Some(old)=candidate.callback.object_animator()else{continue;};
            if !old.auto_cancel_enabled(){continue;}
            let theirs=old.auto_cancel_key().map_err(|failure|candidate.failure(failure))?;
            let mine=incoming.auto_cancel_key()?;
            let matches=theirs.target==mine.target&&mine.names.len()==theirs.names.len()
                &&mine.names.iter().zip(&theirs.names).all(|(mine,theirs)|
                    mine.as_ref().map_or(false,|mine|Some(mine)==theirs.as_ref()));
            if matches{
                // Original re-read at cancel, not a frozen registration snapshot.
                let current=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .animation_callbacks.get(index).cloned().flatten()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                current.callback.animator().ok_or_else(||
                    native_throwable_sdk::class_cast_message(None))
                    .and_then(crate::native_animator::Animator::cancel)
                    .map_err(|failure|current.failure(failure))?;
            }
        }
        Ok(())
    }
    /// Original constructor does not create a Choreographer until getProvider is reached.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        initialize_class()?;
        Ok(Arc::new_cyclic(|weak: &Weak<Self>| {
            Self { state: Mutex::new(InstanceState {
                delayed_callback_start_time: Vec::new(), animation_callbacks: Vec::new(),
                commit_callbacks: Vec::new(), provider: None, paused_animators: Vec::new(),
                animator_requestors: Vec::new(),
                list_dirty: false,
            }), same: weak.clone(), frame: Mutex::new(None), pauser: Mutex::new(None) }
        }))
    }

    /// Original class setter, with no change to individual Handler requestors.
    pub fn set_animator_pausing_enabled(enabled: bool) -> Result<(), CallbackFailure> {
        initialize_class()?.animator_pausing_enabled.store(enabled, Relaxed);
        Ok(())
    }

    /// Original test override controls only whether the next request reads the property.
    pub fn set_override_animator_pausing_system_property(enabled: bool)
        -> Result<(), CallbackFailure> {
        initialize_class()?.override_animator_pausing_system_property.store(enabled, Relaxed);
        Ok(())
    }

    /// Original requestAnimatorsEnabled over the actual thread-local Handler.
    /// Requestors are weak references to their complete allocations, not identity boxes.
    pub fn request_animators_enabled(enable: bool, requestor: Option<&Arc<dyn Any + Send + Sync>>)
        -> Result<(), CallbackFailure> {
        Self::get_instance()?.request_animators_enabled_impl(enable, requestor)
    }

    /// Original removeRequestor delegates to the same disable operation/instance.
    pub fn remove_requestor(requestor: Option<&Arc<dyn Any + Send + Sync>>)
        -> Result<(), CallbackFailure> {
        Self::get_instance()?.request_animators_enabled_impl(false, requestor)
    }

    fn request_animators_enabled_impl(&self, enable: bool,
        requestor: Option<&Arc<dyn Any + Send + Sync>>) -> Result<(), CallbackFailure> {
        let was_empty = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animator_requestors.is_empty();
        let class = initialize_class()?;
        let enabled = if class.override_animator_pausing_system_property.load(Relaxed) {
            class.animator_pausing_enabled.load(Relaxed)
        } else {
            native_system_properties::get_boolean("framework.pause_bg_animations.enabled", true)
                .map_err(CallbackFailure::new)?
        };
        class.animator_pausing_enabled.store(enabled, Relaxed);
        // Promotions are retained until after the original requestor monitor/field
        // guard. A last whole Root/component must never drop under this Rust lock.
        let mut promoted = Vec::new();
        {
            let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut found = false;
            for index in (0..state.animator_requestors.len()).rev() {
                let referent = state.animator_requestors[index].as_ref().and_then(Weak::upgrade);
                let same = match (&referent, requestor) {
                    (None, None) => true,
                    (Some(left), Some(right)) => std::ptr::eq(
                        Arc::as_ptr(left).cast::<()>(), Arc::as_ptr(right).cast::<()>()),
                    _ => false,
                };
                if enable {
                    if same { found = true; }
                    else if referent.is_none() { state.animator_requestors.remove(index); }
                } else if same || referent.is_none() { state.animator_requestors.remove(index); }
                promoted.push(referent);
            }
            if enable && !found {
                state.animator_requestors.push(requestor.map(Arc::downgrade));
            }
        }
        drop(promoted);
        if !class.animator_pausing_enabled.load(Relaxed) { return self.resume_animators(); }
        let is_empty = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animator_requestors.is_empty();
        if was_empty != is_empty {
            if !is_empty { self.resume_animators()?; }
            else {
                // This intentionally uses the caller's UI Choreographer, not getProvider/SF.
                Choreographer::get_instance()?.post_frame_callback_delayed(
                    &self.pauser_callback(), crate::native_animator::background_pause_delay())?;
            }
        }
        Ok(())
    }

    fn pauser_callback(&self) -> FrameCallback {
        let live = self.pauser.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(FrameCallbackBinding::upgrade);
        if let Some(live) = live { return live; }
        let handler = self.same.upgrade().expect("live original AnimationHandler receiver");
        let callback = FrameCallback::new(move |_| handler.pause_animators());
        *self.pauser.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(callback.downgrade());
        callback
    }

    fn resume_animators(&self) -> Result<(), CallbackFailure> {
        Choreographer::get_instance()?.remove_frame_callback(&self.pauser_callback())?;
        let size = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .paused_animators.len();
        for index in (0..size).rev() {
            let entry = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .paused_animators.get(index).cloned().ok_or_else(||
                    unpaired("reentrant paused-animator ArrayList index"))?;
            let animator = entry.callback.animator().expect("paused list contains original Animator");
            animator.resume(entry.source.as_ref()).map_err(|failure| entry.failure(failure))?;
        }
        // Original clear is normal-only, after every resume. Drop retired roots lock-free.
        let previous = std::mem::take(&mut self.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).paused_animators);
        drop(previous);
        Ok(())
    }

    fn pause_animators(&self) -> Result<(), CallbackFailure> {
        if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animator_requestors.is_empty() { return Ok(()); }
        let mut index = 0;
        loop {
            let entry = {
                let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if index >= state.animation_callbacks.len() { break; }
                state.animation_callbacks[index].clone()
            };
            if let Some(entry) = entry {
                if let Some(animator) = entry.callback.animator() {
                    let total = animator.total_duration().map_err(|failure| entry.failure(failure))?;
                    if total == -1 && !animator.is_paused() {
                        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                            .paused_animators.push(entry.clone());
                        animator.pause().map_err(|failure| entry.failure(failure))?;
                    }
                }
            }
            index += 1;
        }
        Ok(())
    }

    fn frame_callback(&self) -> FrameCallback {
        let live = self.frame.lock().unwrap_or_else(|error| error.into_inner())
            .as_ref().and_then(FrameCallbackBinding::upgrade);
        if let Some(live) = live { return live; }
        let handler = self.same.upgrade().expect("live original AnimationHandler receiver");
        let frame = FrameCallback::new(move |_| {
            // Choreographer's queued/active callback roots this same handler even
            // after its original TLS root retires. The member binding stays weak.
            let provider = handler.provider()?;
            handler.do_animation_frame(provider.get_frame_time()?)?;
            let pending = !handler.state.lock().unwrap_or_else(|error| error.into_inner())
                .animation_callbacks.is_empty();
            if pending { handler.provider()?.post_frame_callback(&handler.frame_callback())?; }
            Ok(())
        });
        *self.frame.lock().unwrap_or_else(|error| error.into_inner()) = Some(frame.downgrade());
        frame
    }

    fn provider(&self) -> Result<Choreographer, CallbackFailure> {
        {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            match &state.provider {
                Some(Provider::Default(provider)) => return provider.rooted()
                    .map(|reference| unsafe { Choreographer::from_owned_reference(reference) })
                    .ok_or_else(|| unpaired("original default Choreographer retired")),
                Some(Provider::Sf(provider)) => return provider.choreographer.clone()
                    .map(|reference| unsafe { Choreographer::from_owned_reference(reference.into_reference()) })
                    .ok_or_else(native_throwable_sdk::null_pointer_failure),
                None => {}
            }
        }
        let provider = Choreographer::get_instance()?;
        let reference = provider.retained_owner_reference();
        let inward = unsafe { crate::native_choreographer::ChoreographerBinding::from_sdk_reference(&reference) }
            .expect("actual Choreographer.getInstance owner and original ops");
        self.state.lock().unwrap_or_else(|e| e.into_inner()).provider =
            Some(Provider::Default(inward));
        Ok(provider)
    }

    /// Original setProvider(new SfVsyncFrameCallbackProvider()). Construct on
    /// the real calling Looper: its getSfInstance is the same owner's SF_TLS,
    /// not the main/default Choreographer or a second timing loop.
    pub fn set_sf_provider(&self) -> Result<(), CallbackFailure> {
        let choreographer = crate::native_choreographer::Choreographer::get_sf_instance()?;
        self.replace_sf_provider(Some(choreographer.as_reference()));
        Ok(())
    }

    /// Original setProvider with SurfaceAnimationThread's already captured SF
    /// Choreographer. Do not perform a fresh getSfInstance on this constructor
    /// thread. A null provider member retains the original use-time NPE.
    pub fn set_sf_vsync_provider(&self, choreographer: Option<&Choreographer>) {
        self.replace_sf_provider(choreographer.map(Choreographer::retained_owner_reference));
    }

    fn replace_sf_provider(&self, choreographer: Option<Reference>) {
        let provider = SfVsyncFrameCallbackProvider {
            choreographer: choreographer.map(|reference| unsafe {
                native_application_abi::SharedReference::from_owned(reference)
            }),
        };
        let previous = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .provider.replace(Provider::Sf(provider));
        drop(previous);
    }

    /// Original registration order: post the first frame before inserting the callback;
    /// duplicate registration preserves its original object/source, then updates delay.
    pub fn add_animation_frame_callback(&self, callback: Arc<dyn AnimationFrameCallback>,
        delay: i64, source: Option<&SourceLease>) -> Result<(), CallbackFailure> {
        let first = self.state.lock().unwrap_or_else(|e| e.into_inner()).animation_callbacks.is_empty();
        if first { self.provider()?.post_frame_callback(&self.frame_callback())?; }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if !state.animation_callbacks.iter().flatten().any(|entry| same_callback(&entry.callback, &callback)) {
            state.animation_callbacks.push(Some(Registration { callback: callback.clone(), source: source.cloned() }));
        }
        if delay > 0 {
            let start = (native_handler_runtime::uptime_millis() as i64).wrapping_add(delay);
            if let Some(entry) = state.delayed_callback_start_time.iter_mut()
                .find(|entry| same_callback(&entry.0, &callback)) { entry.1 = start; }
            else { state.delayed_callback_start_time.push((callback, start)); }
        }
        Ok(())
    }

    /// Original addOneShotCommitCallback keeps the same callback identity. This owner
    /// roots its actual registered source independently until that commit is consumed.
    pub fn add_one_shot_commit_callback(&self, callback: &Arc<dyn AnimationFrameCallback>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.commit_callbacks.iter().any(|entry| same_callback(&entry.callback, callback)) { return; }
        let entry = state.animation_callbacks.iter().flatten()
            .find(|entry| same_callback(&entry.callback, callback)).cloned()
            .unwrap_or_else(|| Registration { callback: callback.clone(), source: None });
        state.commit_callbacks.push(entry);
    }

    /// Original removeCallback writes a null list slot rather than immediately shrinking
    /// the frame iteration. Return-stack/source roots and retired entries drop lock-free.
    pub fn remove_callback(&self, callback: &Arc<dyn AnimationFrameCallback>) {
        let (commit, delay, animation) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let commit = state.commit_callbacks.iter().position(|entry| same_callback(&entry.callback, callback))
                .map(|index| state.commit_callbacks.remove(index));
            let delay = state.delayed_callback_start_time.iter().position(|entry| same_callback(&entry.0, callback))
                .map(|index| state.delayed_callback_start_time.remove(index));
            let animation = state.animation_callbacks.iter().position(|entry| entry.as_ref()
                .map_or(false, |entry| same_callback(&entry.callback, callback))).and_then(|index| {
                    state.list_dirty = true;
                    state.animation_callbacks[index].take()
                });
            (commit, delay, animation)
        };
        drop((commit, delay, animation));
    }

    /// Original live registration lease for synchronous cancel/end before the callback is
    /// removed. It survives the full callback and foreign release, not only the field lock.
    pub fn callback_source(&self, callback: &Arc<dyn AnimationFrameCallback>) -> Option<SourceLease> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).animation_callbacks.iter().flatten()
            .find(|entry| same_callback(&entry.callback, callback)).and_then(|entry| entry.source.clone())
    }

    pub(in crate::native_animation_handler) fn animation_count(&self) -> i32 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).animation_callbacks.iter().rev()
            .fold(0i32, |count, entry| count.wrapping_add(i32::from(entry.is_some())))
    }

    fn do_animation_frame(self: &Arc<Self>, frame_time: i64) -> Result<(), CallbackFailure> {
        let now = native_handler_runtime::uptime_millis() as i64;
        let size = self.state.lock().unwrap_or_else(|e| e.into_inner()).animation_callbacks.len();
        for index in 0..size {
            // Re-read the original live slot at each iteration; a callback can remove or
            // register another callback. Never snapshot the whole original live list.
            let entry = self.state.lock().unwrap_or_else(|e| e.into_inner())
                .animation_callbacks[index].clone();
            let Some(entry) = entry else { continue; };
            let (due, retired_delay) = {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                match state.delayed_callback_start_time.iter()
                    .position(|delay| same_callback(&delay.0, &entry.callback)) {
                    None => (true, None),
                    Some(index) if state.delayed_callback_start_time[index].1 < now =>
                        (true, Some(state.delayed_callback_start_time.remove(index))),
                    Some(_) => (false, None),
                }
            };
            drop(retired_delay);
            if !due { continue; }
            entry.callback.do_animation_frame(frame_time).map_err(|original| entry.failure(original))?;
            let commit = self.state.lock().unwrap_or_else(|e| e.into_inner()).commit_callbacks.iter()
                .any(|commit| same_callback(&commit.callback, &entry.callback));
            if commit {
                let handler = self.clone();
                let root = entry.clone();
                let action = RunnableCallback::new(move || {
                    let frame_time = handler.provider()?.get_frame_time()?;
                    handler.commit_animation_frame(&root, frame_time)
                        .map_err(|original| root.failure(original))
                });
                self.provider()?.post_callback(CALLBACK_COMMIT, &action, 0)?;
            }
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.list_dirty {
            state.animation_callbacks.retain(Option::is_some);
            state.list_dirty = false;
        }
        Ok(())
    }

    fn commit_animation_frame(&self, entry: &Registration, frame_time: i64) -> Result<(), CallbackFailure> {
        let perform = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            !state.delayed_callback_start_time.iter().any(|delay| same_callback(&delay.0, &entry.callback))
                && state.commit_callbacks.iter().any(|commit| same_callback(&commit.callback, &entry.callback))
        };
        if perform {
            entry.callback.commit_animation_frame(frame_time)?;
            let retired = {
                let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
                state.commit_callbacks.iter().position(|commit| same_callback(&commit.callback, &entry.callback))
                    .map(|index| state.commit_callbacks.remove(index))
            };
            drop(retired);
        }
        Ok(())
    }
}

#[derive(Debug)]
struct Unpaired(&'static str);
impl std::fmt::Display for Unpaired {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Native AnimationHandler has not paired {}", self.0)
    }
}
impl std::error::Error for Unpaired {}
fn unpaired(value: &'static str) -> CallbackFailure { CallbackFailure::new(Unpaired(value)) }
