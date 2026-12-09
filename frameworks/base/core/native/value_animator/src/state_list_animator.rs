// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original state selector, weak View target and per-resource Animator clones.
use crate::native_value_animator::animator_inflater::{Animator, AnimatorProperty};
use crate::native_value_animator::value_animator::{AnimatorListener, ValueAnimator};
use native_application_abi::SourceLease;
use native_handler_runtime::CallbackFailure;
use crate::native_state_set::DrawableState;
use std::{any::Any, sync::{Arc, Mutex, Weak}};

/// Finite original target-class properties, implemented by the actual View owner.
/// Both trait projections must address the same allocation and keep no strong self edge.
pub trait StateListAnimatorTarget: Any + Send + Sync {
    /// Same allocation, erased only for the existing typed Property interface.
    fn animator_target(self: Arc<Self>) -> Arc<dyn Any + Send + Sync>;
    /// Resolves the actual named property at original ObjectAnimator initialization.
    fn animator_property(&self, name: Option<&str>) -> Result<&'static dyn AnimatorProperty, CallbackFailure>;
}

struct Tuple { specs: Arc<Mutex<Vec<i32>>>, animator: Animator }
struct Fields {
    tuples: Vec<Tuple>,
    last_match: Option<usize>,
    running: Option<Animator>,
    target: Option<Weak<dyn StateListAnimatorTarget>>,
    changes: u32,
}

/// Same original StateListAnimator. Its private tuples contain inward animators;
/// independently returned animators and active frame registrations carry this full handle.
pub struct StateListAnimator {
    fields: Mutex<Fields>,
    listener: Arc<Listener>,
    constant_state: Option<Arc<StateListAnimatorConstantState>>,
}

/// Original private ConstantState prototype and constructor-time configuration mask.
/// The private prototype has no owning backedge; every returned clone holds this state.
pub struct StateListAnimatorConstantState { prototype: Arc<StateListAnimator>, changes: u32 }
impl StateListAnimatorConstantState {
    pub(in crate::native_value_animator) fn new(prototype: Arc<StateListAnimator>) -> Arc<Self> {
        Arc::new(Self { changes: prototype.changing_configurations(), prototype })
    }
    /// Original newInstance: deep clone, with a fresh listener and this SAME state.
    pub fn new_instance(self: &Arc<Self>) -> Result<Arc<StateListAnimator>, CallbackFailure> {
        self.prototype.copy_with_state(Some(self.clone()))
    }
    /// Original immutable invalidation snapshot, not the later clone's mutable mask.
    pub fn changing_configurations(&self) -> u32 { self.changes }
}

/// Outward tuple reference. It keeps the original parent/listener alive without
/// placing that strong edge in the parent's own resident tuple list.
pub struct StateListAnimatorTuple { index: usize, parent: Arc<StateListAnimator> }
impl StateListAnimatorTuple {
    /// Same original mutable specs array, also shared by StateListAnimator.clone.
    pub fn specs(&self) -> Arc<Mutex<Vec<i32>>> {
        self.parent.fields.lock().unwrap().tuples[self.index].specs.clone()
    }
    /// Same child allocation, with this original parent's complete outward support.
    pub fn animator(&self) -> Animator {
        self.parent.fields.lock().unwrap().tuples[self.index].animator
            .with_state_list_source(self.parent.clone())
    }
}

impl StateListAnimator {
    /// Original pure constructor. It does not bind a Looper or start an animation.
    pub fn new() -> Arc<Self> { Self::empty(None) }
    fn empty(constant_state: Option<Arc<StateListAnimatorConstantState>>) -> Arc<Self> {
        Arc::new_cyclic(|owner| Self {
            fields: Mutex::new(Fields {
                tuples: Vec::new(), last_match: None, running: None, target: None, changes: 0,
            }),
            listener: Arc::new(Listener { owner: owner.clone() }),
            constant_state,
        })
    }
    /// Original addState: listener insertion, tuple append, then configuration union.
    pub fn add_state(self: &Arc<Self>, specs: Arc<Mutex<Vec<i32>>>, animator: Animator)
        -> Result<(), CallbackFailure> {
        let animator = animator.into_state_list_member(self)?;
        animator.add_state_list_listener(self.listener.clone());
        {
            let mut fields = self.fields.lock().unwrap();
            fields.tuples.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            fields.tuples.push(Tuple { specs, animator: animator.clone() });
        }
        let changes = animator.changing_configurations();
        self.fields.lock().unwrap().changes |= changes;
        Ok(())
    }
    /// Original getTarget promotes only this same weak View allocation.
    pub fn target(&self) -> Option<Arc<dyn StateListAnimatorTarget>> {
        self.fields.lock().unwrap().target.as_ref().and_then(Weak::upgrade)
    }
    /// Original identity guard, conditional clear, and weak new target assignment.
    pub fn set_target(self: &Arc<Self>, target: Option<Arc<dyn StateListAnimatorTarget>>)
        -> Result<(), CallbackFailure> {
        let result:Result<(),CallbackFailure> = (|| {
            let current = self.target();
            let same = match (&current, &target) {
                (None, None) => true,
                (Some(a), Some(b)) => std::ptr::eq::<()>(Arc::as_ptr(a).cast::<()>(), Arc::as_ptr(b).cast::<()>()),
                _ => false,
            };
            if same { return Ok(()); }
            if current.is_some() { self.clear_target()?; }
            if let Some(target) = target { self.fields.lock().unwrap().target = Some(Arc::downgrade(&target)); }
            Ok(())
        })();
        result
    }
    fn clear_target(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let count = self.fields.lock().unwrap().tuples.len();
        for index in 0..count {
            let animator = self.fields.lock().unwrap().tuples[index].animator.clone();
            animator.set_state_list_target(None)?;
        }
        let mut fields = self.fields.lock().unwrap();
        fields.target = None;
        fields.last_match = None;
        fields.running = None;
        Ok(())
    }
    /// Original first-match selection over the same shared drawable-state array.
    /// Field/state locks end before cancellation, property access or listeners.
    pub fn set_state(self: &Arc<Self>, state: Option<&DrawableState>) -> Result<(), CallbackFailure> {
        let result:Result<(),CallbackFailure> = (|| {
            let count = self.fields.lock().unwrap().tuples.len();
            let mut matched = None;
            for index in 0..count {
                let specs = self.fields.lock().unwrap().tuples[index].specs.clone();
                let yes = {
                    let specs = specs.lock().unwrap();
                    let state = state.map(|state| state.lock().unwrap());
                    crate::native_state_set::matches(&specs, state.as_deref().map(|values| values.as_ref()))
                };
                if yes { matched = Some(index); break; }
            }
            let prior = self.fields.lock().unwrap().last_match;
            if prior == matched { return Ok(()); }
            if prior.is_some() { self.cancel()?; }
            let animator = {
                let mut fields = self.fields.lock().unwrap();
                fields.last_match = matched;
                matched.map(|index| fields.tuples[index].animator.clone())
            };
            if let Some(animator) = animator {
                animator.set_state_list_target(self.target())?;
                self.fields.lock().unwrap().running = Some(animator.clone());
                animator.start_with_source(&SourceLease::Rust(self.clone()))?;
            }
            Ok(())
        })();
        result
    }
    fn cancel(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let running = self.fields.lock().unwrap().running.clone();
        if let Some(running) = running {
            running.cancel()?;
            self.fields.lock().unwrap().running = None;
        }
        Ok(())
    }
    /// Original jumpToCurrentState ends the current animator and applies final values.
    pub fn jump_to_current_state(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let running = self.fields.lock().unwrap().running.clone();
        match running { Some(running) => running.end(), None => Ok(()) }
    }
    /// Same running child, carrying the complete parent through independent use/RETURN.
    pub fn running_animator(self: &Arc<Self>) -> Option<Animator> {
        self.fields.lock().unwrap().running.as_ref().map(|animator| animator.with_state_list_source(self.clone()))
    }
    /// The append-only slots preserve tuple identity across vector growth.
    pub fn tuples(self: &Arc<Self>) -> Vec<StateListAnimatorTuple> {
        let count = self.fields.lock().unwrap().tuples.len();
        (0..count).map(|index| StateListAnimatorTuple { index, parent: self.clone() }).collect()
    }
    /// Original clone on this instance, including its own later state additions/configuration.
    pub fn clone_animator(self: &Arc<Self>) -> Result<Arc<Self>, CallbackFailure> {
        self.copy_with_state(self.constant_state.clone())
    }
    fn copy_with_state(self: &Arc<Self>, state: Option<Arc<StateListAnimatorConstantState>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let copy = Self::empty(state);
        let (count, changes) = {
            let fields = self.fields.lock().unwrap();
            (fields.tuples.len(), fields.changes)
        };
        for index in 0..count {
            let (specs, animator) = {
                let fields = self.fields.lock().unwrap();
                let tuple = &fields.tuples[index];
                (tuple.specs.clone(), tuple.animator.clone())
            };
            let animator = animator.clone_unstarted();
            animator.remove_state_list_listener(&self.listener);
            copy.add_state(specs, animator)?;
        }
        copy.fields.lock().unwrap().changes = changes;
        Ok(copy)
    }
    /// Original configuration union, independent of the cached state's snapshot.
    pub fn append_changing_configurations(&self, changes: u32) { self.fields.lock().unwrap().changes |= changes; }
    /// Original replacement of this instance's current configuration mask.
    pub fn set_changing_configurations(&self, changes:u32) { self.fields.lock().unwrap().changes=changes; }
    /// Original current mutable configuration mask.
    pub fn changing_configurations(&self) -> u32 { self.fields.lock().unwrap().changes }
}

pub(in crate::native_value_animator) struct Listener { owner: Weak<StateListAnimator> }
impl Listener {
    fn parent(&self) -> Result<Arc<StateListAnimator>, CallbackFailure> {
        self.owner.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "StateListAnimator listener lost its original outward source")))
    }
    pub(in crate::native_value_animator) fn on_set_end(&self, set: &Arc<Mutex<crate::native_value_animator::animator_set::AnimatorSet>>)
        -> Result<(), CallbackFailure> {
        let parent = self.parent()?;
        let children = set.lock().unwrap().children();
        for child in children { child.set_state_list_target(None)?; }
        let mut fields = parent.fields.lock().unwrap();
        if fields.running.as_ref().map_or(false, |running| running.has_set(set)) { fields.running = None; }
        Ok(())
    }
}
impl AnimatorListener for Listener {
    fn on_start(&self, _: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_cancel(&self, _: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_end(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        let parent = self.parent()?;
        animator.clear_object_target()?;
        let mut fields = parent.fields.lock().unwrap();
        if fields.running.as_ref().map_or(false, |running| running.has_base(animator)) { fields.running = None; }
        Ok(())
    }
}
