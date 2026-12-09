// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same Framework AnimatorSet, not an APP animation implementation. This
//! finite actual public reference is external and never stored back in its
//! listener's Controller. Member transport is not inferred from this API lease.
#[cfg(not(native_framework_libcore))]
#[path="animator_set_abi.rs"]mod abi;
#[cfg(native_framework_libcore)]
use crate::native_value_animator::animator_set_abi as abi;
use super::{AnimationListener, value_client::{callback_result, local_reference}};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::{CallbackFailure, LooperError};
use std::{ffi::c_void, mem::MaybeUninit, rc::Rc, thread::{self, ThreadId}};

/// Retains the original AnimatorSet. Its local listeners stay on their own Loopers.
pub struct AnimatorSet {
    object: SharedReference,
    owner: ThreadId,
}

#[derive(Clone)]
pub struct AnimatorSetListener(abi::Listener);

impl AnimatorSetListener {
    /// Registers this same listener allocation on its current prepared Looper.
    pub fn local<T: AnimationListener<AnimatorSet>>(listener: Rc<T>) -> Self {
        let identity = Rc::as_ptr(&listener) as usize as u64;
        Self(abi::Listener { object: local_reference(listener), identity, invoke: invoke::<T> })
    }
}

// API: M:android.animation.Animator.AnimatorListener#onAnimationStart(android.animation.Animator), M:android.animation.Animator.AnimatorListener#onAnimationCancel(android.animation.Animator), M:android.animation.Animator.AnimatorListener#onAnimationEnd(android.animation.Animator)
unsafe extern "C" fn invoke<T: AnimationListener<AnimatorSet>>(
    data: *const c_void, animator: &Reference, event: u32,
) -> *mut c_void {
    let listener = unsafe { &*data.cast::<T>() };
    let animator = AnimatorSet {
        object: unsafe { SharedReference::from_owned(animator.clone()) },
        owner: thread::current().id(),
    };
    callback_result(|| match event {
        0 => listener.start(&animator),
        1 => listener.cancel(&animator),
        2 => listener.end(&animator),
        _ => Err(CallbackFailure::new(std::io::Error::other("Unknown AnimatorSet callback"))),
    })
}

impl AnimatorSet{
    /// Original no-argument AnimatorSet constructor.
    pub fn new() -> Result<Self, CallbackFailure> {
        extern "C"{fn native_animator_set_sdk_new(out:*mut Reference)->*mut c_void;}
        let mut object = MaybeUninit::uninit();
        check(unsafe { native_animator_set_sdk_new(object.as_mut_ptr()) })?;
        Ok(Self {
            object: unsafe { SharedReference::from_owned(object.assume_init()) },
            owner: thread::current().id(),
        })
    }
    fn object(&self) -> Result<&Reference, CallbackFailure> {
        if self.owner == thread::current().id() {
            Ok(self.object.as_reference())
        } else {
            Err(CallbackFailure::new(LooperError::WrongThread))
        }
    }
    pub fn add_listener(&self,listener:&AnimatorSetListener)->Result<(),CallbackFailure>{
        extern "C"{fn native_animator_set_sdk_add(value:*const Reference,input:*const abi::Listener)->*mut c_void;}
        check(unsafe{native_animator_set_sdk_add(self.object()?,&listener.0)})
    }
    pub fn start(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_animator_set_sdk_start(value:*const Reference)->*mut c_void;}
        check(unsafe{native_animator_set_sdk_start(self.object()?)})
    }
    /// Original AnimatorSet.play for a ValueAnimator or an ObjectAnimator.
    pub fn play_value(&self, child: &crate::native_value_animator_client::ValueAnimator) -> Result<(), CallbackFailure> {
        extern "C" { fn native_animator_set_sdk_play_value(set: *const Reference,
            child: *const Reference) -> *mut c_void; }
        check(unsafe { native_animator_set_sdk_play_value(self.object()?, child.reference()) })
    }
    /// Original start retaining the complete APP data used by the child properties.
    pub fn start_rooted(&self, root: &Reference, source: &SourceBinding) -> Result<(), CallbackFailure> {
        extern "C" {fn native_animator_set_sdk_start_rooted(set: *const Reference,
            root: *const Reference, source: *const SourceBinding) -> *mut c_void; }
        check(unsafe { native_animator_set_sdk_start_rooted(self.object()?, root, source) })
    }
    /// Sets the duration override on the same Framework Set.
    pub fn set_duration(&self, duration: i64) -> Result<(), CallbackFailure> {
        extern "C" {fn native_animator_set_sdk_duration(set: *const Reference, duration: i64) -> *mut c_void; }
        check(unsafe { native_animator_set_sdk_duration(self.object()?, duration) })
    }
    pub fn cancel(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_animator_set_sdk_cancel(value:*const Reference)->*mut c_void;}
        check(unsafe{native_animator_set_sdk_cancel(self.object()?)})
    }
    pub fn is_running(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_animator_set_sdk_running(value:*const Reference,out:*mut bool)->*mut c_void;}
        let mut out=false;check(unsafe{native_animator_set_sdk_running(self.object()?,&mut out)})?;Ok(out)
    }
}
fn check(error:*mut c_void)->Result<(),CallbackFailure>{if error.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}}
