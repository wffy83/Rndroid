// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original process-shared BackProgressAnimator and its one SpringAnimation.
//! The enclosing Window dispatcher class owns the singleton, not individual Roots.
use native_application_abi::{SharedReference, SourceLease};
use crate::native_dynamic_animation::{EndListener, FloatProperty, SpringAnimation, SpringForce};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

/// Immutable field facet of the same complete original BackMotionEvent allocation.
/// A wire producer must retain its velocity/RemoteAnimationTarget members as well;
/// these getters are not a new four-field event or a replacement Parcelable codec.
pub trait BackMotionEvent: Send + Sync {
    /// Original touch-X coordinate.
    fn touch_x(&self) -> f32;
    /// Original touch-Y coordinate.
    fn touch_y(&self) -> f32;
    /// Original gesture progress.
    fn progress(&self) -> f32;
    /// Original swipe-edge value.
    fn swipe_edge(&self) -> i32;
}

/// Original newly allocated BackEvent delivered for one spring progress update.
pub struct BackEvent {
    /// Original touch-X coordinate.
    pub touch_x: f32,
    /// Original touch-Y coordinate.
    pub touch_y: f32,
    /// Original gesture progress.
    pub progress: f32,
    /// Original swipe-edge value.
    pub swipe_edge: i32,
}

/// Original BackProgressAnimator.ProgressCallback.
pub trait ProgressCallback: Send + Sync {
    /// # Safety
    /// Retain this callback's actual component/image and invoke on its original main owner.
    unsafe fn on_progress_update(&self, event: BackEvent) -> Result<(), CallbackFailure>;
}
#[derive(Clone)]
/// Already rooted callback argument. The wrapper producer obtains the complete
/// same application callback lease before calling onBackStarted, not mid-assignment.
pub struct ProgressCallbackReference {
    callback: Arc<dyn ProgressCallback>,
    source: SharedReference,
}
impl ProgressCallbackReference {
    /// # Safety
    /// source is the independent complete original callback/component/image lease,
    /// retained through callback invocation and the callback allocation's final release.
    pub unsafe fn from_original(callback: Arc<dyn ProgressCallback>, source: SharedReference) -> Self {
        Self { callback, source }
    }
}

/// Original Runnable argument to BackProgressAnimator.onBackCancelled.
pub trait FinishCallback: Send + Sync {
    /// # Safety
    /// The same callback/component/image remains live on the original main owner.
    unsafe fn run(&self) -> Result<(), CallbackFailure>;
}
#[derive(Clone)]
/// Same original cancellation Runnable and independently retained callback/code source.
pub struct FinishCallbackReference {
    callback: Arc<dyn FinishCallback>,
    source: SharedReference,
}
impl FinishCallbackReference {
    /// # Safety
    /// Same original independent callback/code lease contract as ProgressCallbackReference.
    pub unsafe fn from_original(callback: Arc<dyn FinishCallback>, source: SharedReference) -> Self {
        Self { callback, source }
    }
}

struct Fields {
    callback: Option<ProgressCallbackReference>,
    progress: f32,
    last_back_event: Option<Arc<dyn BackMotionEvent>>,
    back_animation_in_progress: bool,
}

/// Original process-shared back progress animator and its same SpringAnimation.
pub struct BackProgressAnimator {
    fields: Mutex<Fields>,
    spring: Mutex<Option<Arc<SpringAnimation>>>,
    same: Weak<Self>,
}
struct ProgressProperty(Weak<BackProgressAnimator>);
impl FloatProperty for ProgressProperty {
    fn retain_target(&self) -> Result<SourceLease, CallbackFailure> {
        Ok(retained(self.0.upgrade().expect("live original static BackProgressAnimator")))
    }
    unsafe fn get(&self) -> Result<f32, CallbackFailure> {
        let animator = self.0.upgrade().expect("active original BackProgressAnimator");
        let progress = animator.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).progress;
        Ok(progress)
    }
    unsafe fn set(&self, value: f32) -> Result<(), CallbackFailure> {
        let animator = self.0.upgrade().expect("active original BackProgressAnimator");
        animator.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).progress = value;
        animator.update_progress_value(value)
    }
}

impl BackProgressAnimator {
    /// Exact real constructor: one SpringAnimation with the original custom property,
    /// then medium stiffness and no-bouncy damping. No Handler/frame is allocated here.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        let animator = Arc::new_cyclic(|same| Self { same: same.clone(),
            fields: Mutex::new(Fields { callback: None, progress: 0.0,
                last_back_event: None, back_animation_in_progress: false }),
            spring: Mutex::new(None) });
        let spring = SpringAnimation::new_float_property(Arc::new(ProgressProperty(animator.same.clone())));
        let mut force = SpringForce::new();
        force.set_stiffness(1500.0)?;
        force.set_damping_ratio(1.0)?;
        spring.set_spring(Some(Arc::new(Mutex::new(force))));
        *animator.spring.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(spring);
        Ok(animator)
    }
    fn spring(&self) -> Arc<SpringAnimation> {
        self.spring.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .expect("original completed BackProgressAnimator constructor").clone()
    }
    /// Reads the original back-animation started state.
    pub fn is_back_animation_in_progress(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).back_animation_in_progress
    }

    /// # Safety
    /// Execute only on the original main Handler/animation owner, with complete callback roots.
    pub unsafe fn on_back_progressed(&self, event: Option<Arc<dyn BackMotionEvent>>)
        -> Result<(), CallbackFailure> {
        if !self.is_back_animation_in_progress() { return Ok(()); }
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).last_back_event, event.clone());
        drop(previous);
        // Original mSpring is the completed constructor's final member.
        let event = event.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.spring().animate_to_final_position(event.progress() * 100.0)
    }

    /// # Safety
    /// The same original main Handler owns this call and every resulting Spring pulse.
    pub unsafe fn on_back_started(&self, event: Option<Arc<dyn BackMotionEvent>>,
        callback: Option<ProgressCallbackReference>) -> Result<(), CallbackFailure> {
        self.reset()?;
        let previous_event = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).last_back_event, event);
        drop(previous_event);
        let previous_callback = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).callback, callback);
        drop(previous_callback);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).back_animation_in_progress = true;
        Ok(())
    }

    /// Even the empty/never-started case starts a real zero-position spring and requests
    /// its end. It is not replaced by a local field reset or a canceled Choreographer pulse.
    /// # Safety
    /// This runs on the original main Handler, with the whole same static animator retained.
    pub unsafe fn reset(&self) -> Result<(), CallbackFailure> {
        let spring = self.spring();
        spring.animate_to_final_position(0.0)?;
        if spring.can_skip_to_end()? { spring.skip_to_end()?; }
        else { spring.cancel()?; }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).back_animation_in_progress = false;
        let previous_event = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_back_event.take();
        drop(previous_event);
        let previous_callback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .callback.take();
        drop(previous_callback);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).progress = 0.0;
        Ok(())
    }

    /// # Safety
    /// Same original main Handler and already rooted Runnable argument as reset.
    pub unsafe fn on_back_cancelled(&self, finish: FinishCallbackReference)
        -> Result<(), CallbackFailure> {
        let listener = Arc::new_cyclic(|same| CancelListener {
            animator: self.same.clone(), same: same.clone(), finish,
        });
        let spring = self.spring();
        spring.add_end_listener(listener)?;
        spring.animate_to_final_position(0.0)
    }

    unsafe fn update_progress_value(&self, progress: f32) -> Result<(), CallbackFailure> {
        let values = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.back_animation_in_progress { return Ok(()); }
            match (&fields.last_back_event, &fields.callback) {
                (Some(event), Some(callback)) => Some((event.clone(), callback.clone())),
                _ => None,
            }
        };
        let Some((event, callback)) = values else { return Ok(()); };
        callback.callback.on_progress_update(BackEvent { touch_x: event.touch_x(),
            touch_y: event.touch_y(), progress: progress / 100.0, swipe_edge: event.swipe_edge() })
    }
}

struct CancelListener {
    animator: Weak<BackProgressAnimator>,
    same: Weak<Self>,
    finish: FinishCallbackReference,
}
impl EndListener for CancelListener {
    fn retain_callback(&self) -> Result<SourceLease, CallbackFailure> {
        Ok(retained(self.same.upgrade().expect("active original cancellation listener")))
    }
    unsafe fn on_animation_end(&self, spring: &Arc<SpringAnimation>, _: bool,
        _: f32, _: f32) -> Result<(), CallbackFailure> {
        let same: Arc<dyn EndListener> = self.same.upgrade()
            .expect("active original cancellation listener");
        spring.remove_end_listener(&same);
        self.finish.callback.run()?;
        self.animator.upgrade().expect("original static BackProgressAnimator").reset()
    }
}

fn retained<T: Send + Sync + 'static>(value: Arc<T>) -> SourceLease {
    SourceLease::Rust(value)
}
