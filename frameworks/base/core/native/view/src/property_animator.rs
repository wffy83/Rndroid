// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original ViewPropertyAnimator alpha/start path, its property bundles and event listener.
//! Member edges point inward; escaped and registered roots retain the same complete View.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{construction, QueuedViewAction, View, ViewReference};
use native_application_abi::{Reference, SourceLease};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use native_interpolator_client::Interpolator;
use crate::native_value_animator::{AnimatorListener, AnimatorUpdateListener, ValueAnimator};
use std::{ffi::c_void, sync::{Arc, Mutex, Weak}};

const ALPHA: i32 = 0x0800;

#[derive(Clone, Copy)]
struct NameValuesHolder { from: f32, delta: f32 }
struct PropertyBundle { mask: i32, values: Vec<NameValuesHolder> }
struct Fields {
    duration: Option<i64>,
    delay: Option<i64>,
    interpolator: Option<Option<Interpolator>>,
    pending: Vec<NameValuesHolder>,
    animators: Vec<(Arc<ValueAnimator>, Arc<Mutex<PropertyBundle>>)>,
    pending_end: Option<Arc<dyn QueuedViewAction>>,
    end_actions: Vec<(Arc<ValueAnimator>, Arc<dyn QueuedViewAction>)>,
}

pub(super) struct ViewPropertyAnimator {
    view: Weak<View>,
    fields: Mutex<Fields>,
    listener: Arc<AnimatorEventListener>,
    starter: Arc<AnimationStarter>,
}

impl ViewPropertyAnimator {
    pub(super) fn new(view: &Arc<View>) -> Arc<Self> {
        Arc::new_cyclic(|same: &Weak<Self>| Self { view: Arc::downgrade(view),
            fields: Mutex::new(Fields { duration: None, delay: None, interpolator: None,
                pending: Vec::new(), animators: Vec::new(), pending_end: None, end_actions: Vec::new() }),
            listener: Arc::new(AnimatorEventListener(same.clone())),
            starter: Arc::new_cyclic(|starter: &Weak<AnimationStarter>| AnimationStarter {
                same: starter.clone(),
                animator: same.clone(), token: CallbackToken::new(),
                callback: crate::native_choreographer::RunnableCallback::new({
                    let same = same.clone();
                    move || {
                        let animator = same.upgrade().ok_or_else(||
                            construction::unpaired("queued starter lost its rooted animator"))?;
                        let source = animator.view()?.reference()?.source_lease();
                        unsafe { animator.start_animation(&source) }
                    }
                }),
            }) })
    }

    fn view(&self) -> Result<Arc<View>, CallbackFailure> {
        self.view.upgrade().ok_or_else(|| construction::unpaired("active animator lost same rooted View"))
    }

    fn set_duration(&self, duration: i64) -> Result<(), CallbackFailure> {
        if duration < 0 {
            let message = format!("Animators cannot have negative duration: {duration}");
            return Err(native_throwable_sdk::illegal_argument_message(
                Some(&message.to_utf16_vec())));
        }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).duration = Some(duration);
        Ok(())
    }

    fn set_interpolator(&self, interpolator: Option<Interpolator>) {
        let old = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .interpolator.replace(interpolator);
        drop(old);
    }

    fn set_start_delay(&self, delay: i64) -> Result<(), CallbackFailure> {
        if delay < 0 {
            let message = format!("Animators cannot have negative start delay: {delay}");
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec())));
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).delay = Some(delay);
        Ok(())
    }

    unsafe fn alpha(self: &Arc<Self>, to: f32, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let view = self.view()?;
        let from = view.alpha();
        let delta = to - from;
        let animators = self.fields.lock().unwrap_or_else(|error| error.into_inner()).animators.clone();
        let mut cancel = None;
        for (animator, bundle) in animators {
            let mut bundle = bundle.lock().unwrap_or_else(|error| error.into_inner());
            if bundle.mask & ALPHA != 0 && !bundle.values.is_empty() {
                // Original PropertyBundle.cancel removes the first matching entry,
                // then clears its bit even when a caller queued duplicate alphas.
                bundle.values.remove(0);
                bundle.mask &= !ALPHA;
                if bundle.mask == 0 { cancel = Some(animator); break; }
            }
        }
        if let Some(animator) = cancel { animator.cancel()?; }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).pending
            .push(NameValuesHolder { from, delta });
        view.remove_animation_starter(self, read)?;
        view.post_animation_starter(self, read)
    }

    unsafe fn start(self: &Arc<Self>, source: &SourceLease, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let view = self.view()?;
        view.remove_animation_starter(self, read)?;
        self.start_animation(source)
    }

    unsafe fn start_animation(self: &Arc<Self>, source: &SourceLease) -> Result<(), CallbackFailure> {
        let view = self.view()?;
        view.set_has_transient_state(true)?;
        let animator = ValueAnimator::of_float(1.0);
        let (duration, delay, interpolator) = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            let values = fields.pending.clone();
            fields.pending.clear();
            let mask = if values.is_empty() { 0 } else { ALPHA };
            fields.animators.push((animator.clone(), Arc::new(Mutex::new(PropertyBundle { mask, values }))));
            if let Some(action) = fields.pending_end.take() {
                fields.end_actions.push((animator.clone(), action));
            }
            (fields.duration, fields.delay, fields.interpolator.clone())
        };
        animator.add_update_listener(self.listener.clone());
        animator.add_listener(self.listener.clone());
        if let Some(duration) = duration { animator.set_duration(duration)?; }
        if let Some(delay) = delay { animator.set_start_delay(delay); }
        if let Some(interpolator) = interpolator { animator.set_interpolator(interpolator); }
        animator.start(source)
    }

    pub(super) fn starter_action(&self) -> Arc<dyn QueuedViewAction> { self.starter.clone() }
    pub(super) fn starter_callback(&self) -> &crate::native_choreographer::RunnableCallback {
        &self.starter.callback
    }

    unsafe fn cancel(self: &Arc<Self>, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let animators = self.fields.lock().unwrap_or_else(|error| error.into_inner()).animators
            .iter().map(|(animator, _)| animator.clone()).collect::<Vec<_>>();
        for animator in animators { animator.cancel()?; }
        let action = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.pending.clear();
            fields.pending_end.take()
        };
        drop(action);
        self.view()?.remove_animation_starter(self, read)
    }

    fn bundle(&self, animator: &Arc<ValueAnimator>) -> Option<Arc<Mutex<PropertyBundle>>> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).animators.iter()
            .find(|(same, _)| Arc::ptr_eq(same, animator)).map(|(_, bundle)| bundle.clone())
    }

    fn take_end_action(&self, animator: &Arc<ValueAnimator>) -> Option<Arc<dyn QueuedViewAction>> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let index = fields.end_actions.iter().position(|(candidate, _)| Arc::ptr_eq(candidate, animator))?;
        Some(fields.end_actions.remove(index).1)
    }
}

// Original mAnimationStarter inner Runnable. Resident edges stay inward; both
// Handler and Choreographer postings retain the SAME whole View independently.
struct AnimationStarter {
    same: Weak<AnimationStarter>,
    animator: Weak<ViewPropertyAnimator>,
    token: CallbackToken,
    callback: crate::native_choreographer::RunnableCallback,
}
impl QueuedViewAction for AnimationStarter {
    fn snapshot_root(&self)->Result<Option<super::QueuedActionRoot>,CallbackFailure>{
        let runnable=self.same.upgrade().ok_or_else(||construction::unpaired("resident starter lost its same Runnable allocation"))?;
        let animator=self.animator.upgrade().ok_or_else(||construction::unpaired("resident starter lost its original animator"))?;
        let view=animator.view()?;
        let source=view.reference()?;
        Ok(Some(super::QueuedActionRoot::new(runnable, Some(source.source_lease()))))
    }

    fn choreographer_callback(&self) -> Option<&crate::native_choreographer::RunnableCallback> { Some(&self.callback) }
    fn callback_token(&self) -> CallbackToken { self.token }

    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let animator = self.animator.upgrade().ok_or_else(||
            construction::unpaired("queued starter lost its rooted animator"))?;
        let source = animator.view()?.reference()?.source_lease();
        animator.start_animation(&source)
    }
}

struct AnimatorEventListener(Weak<ViewPropertyAnimator>);
impl AnimatorEventListener {
    fn animator(&self) -> Result<Arc<ViewPropertyAnimator>, CallbackFailure> {
        self.0.upgrade().ok_or_else(|| construction::unpaired("active ViewPropertyAnimator lost original member"))
    }
}
impl AnimatorListener for AnimatorEventListener {
    fn on_start(&self, _animation: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        Ok(())
    }
    fn on_cancel(&self, animation: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        drop(self.animator()?.take_end_action(animation));
        Ok(())
    }
    fn on_end(&self, animation: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        let same = self.animator()?;
        same.view()?.set_has_transient_state(false)?;
        let action = {
            let fields = same.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.end_actions.iter().find(|(candidate, _)| Arc::ptr_eq(candidate, animation))
                .map(|(_, action)| action.clone())
        };
        if let Some(action) = action {
            let _source = action.snapshot_root()?;
            unsafe { action.run()?; }
            drop(same.take_end_action(animation));
        }
        let removed = {
            let mut fields = same.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.animators.iter().position(|(animator, _)| Arc::ptr_eq(animator, animation))
                .map(|index| fields.animators.remove(index))
        };
        drop(removed);
        Ok(())
    }
}
impl AnimatorUpdateListener for AnimatorEventListener {
    fn on_update(&self, animation: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        let same = self.animator()?;
        let Some(bundle) = same.bundle(animation) else { return Ok(()); };
        let view = same.view()?;
        let hardware_accelerated = view.is_hardware_accelerated();
        if !hardware_accelerated { view.invalidate_parent_caches()?; }
        let fraction = animation.animated_fraction();
        let count = bundle.lock().unwrap_or_else(|error| error.into_inner()).values.len();
        let mut alpha_handled = false;
        for index in 0..count {
            // Read the same mutable bundle at each original list access, without
            // retaining a field borrow across subclass onSetAlpha/Accessibility.
            let (values, length) = {
                let bundle = bundle.lock().unwrap_or_else(|error| error.into_inner());
                (bundle.values.get(index).copied(), bundle.values.len())
            };
            let values = values.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(
                Some(&format!("Index {index} out of bounds for length {length}")
                    .to_utf16_vec())))?;
            let value = values.from + fraction * values.delta;
            alpha_handled = unsafe { view.set_alpha_no_invalidation(value)? };
        }
        if alpha_handled { view.invalidate_detached(true, true)?; }
        else { view.invalidate_view_property(false, false)?; }
        Ok(())
    }
}

struct AnimatorLease { animator: Arc<ViewPropertyAnimator>, _view: ViewReference }

/// Escaped View.animate result roots the same View and derived allocation/Context;
/// its inward cached animator and event listener never close a permanent strong cycle.
#[derive(Clone)]
pub struct ViewPropertyAnimatorReference(Arc<AnimatorLease>);
impl ViewPropertyAnimatorReference {
    pub(super) fn new(animator: Arc<ViewPropertyAnimator>, view: ViewReference) -> Self {
        Self(Arc::new(AnimatorLease { animator, _view: view }))
    }
    /// Original alpha request; no animation frame is manufactured by the caller.
    /// # Safety
    /// The original serialized View/component owner invokes this live SDK allocation.
    pub unsafe fn alpha(&self, value: f32) -> Result<(), CallbackFailure> { self.0._view.with_read(|read| self.0.animator.alpha(value, read)) }
    /// Original validation precedes the duration field write.
    pub fn set_duration(&self, value: i64) -> Result<(), CallbackFailure> { self.0.animator.set_duration(value) }
    /// Validated ViewPropertyAnimator start delay for the next animation.
    pub fn set_start_delay(&self, value: i64) -> Result<(), CallbackFailure> {
        self.0.animator.set_start_delay(value)
    }
    /// Retains the same pending end Runnable until the next animation adopts it.
    /// # Safety
    /// Same original receiver, declaring Runnable and their sources.
    pub unsafe fn with_end_action(&self, action: Option<&super::runnable_abi::Runnable<'_>>)
        -> Result<(), CallbackFailure> {
        if action.is_some() {
            super::object_owner::check_ui_owner(self.0._view.view())?;
        }
        let action = action.map(|action| super::runnable_sdk::Action::new(action)
            .map(|action| action as Arc<dyn QueuedViewAction>)).transpose()?;
        self.with_native_end_action(action);
        Ok(())
    }
    /// Retains the owning Framework's original Runnable until the pending animation adopts it.
    pub fn with_native_end_action(&self, action: Option<Arc<dyn QueuedViewAction>>) {
        let retired = {
            let mut fields = self.0.animator.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.pending_end, action)
        };
        drop(retired);
    }
    /// Original null interpolation is retained until ValueAnimator creates Linear.
    pub fn set_interpolator(&self, value: Option<Interpolator>) { self.0.animator.set_interpolator(value); }
    /// Original synchronous start; registration holds a resident same-View source.
    /// # Safety
    /// Invoke on the original View Looper/staging owner with this escaped lease live.
    pub unsafe fn start(&self) -> Result<(), CallbackFailure> {
        self.0._view.with_read(|read| self.0.animator.start(&self.0._view.source_lease(), read))
    }
    /// Original cancellation and synchronous end notification.
    /// # Safety
    /// Same original serialized Looper and actual View/image lease.
    pub unsafe fn cancel(&self) -> Result<(), CallbackFailure> { self.0._view.with_read(|read| self.0.animator.cancel(read)) }
    /// SDK transport owns one resident lease, with no Rust object layout exposed.
    pub fn as_reference(&self) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.0.clone()).cast(), retain, release, native_application_abi::ReferenceClass::VIEW_PROPERTY_ANIMATOR) }
    }
    /// # Safety
    /// A valid live owner-issued SDK reference (or a valid foreign reference).
    /// Foreign operations/data are rejected before any allocation is interpreted.
    pub unsafe fn from_borrowed_reference(reference: &Reference) -> Option<Self> {
        if !reference.has_class(native_application_abi::ReferenceClass::VIEW_PROPERTY_ANIMATOR) { return None; }
        Arc::increment_strong_count(reference.as_ptr().cast::<AnimatorLease>());
        Some(Self(Arc::from_raw(reference.as_ptr().cast::<AnimatorLease>())))
    }
}
// API: M:android.view.View#animate()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<AnimatorLease>()); }
// API: M:android.view.View#animate()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<AnimatorLease>())); }
