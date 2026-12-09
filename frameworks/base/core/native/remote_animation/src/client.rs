// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Public RemoteAnimation value SDK. All maps/adapters remain in Framework.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
use binder::{SpIBinder, unstable_api::AsNative};
#[path="runner_client.rs"]mod runner;
pub use runner::{new_runner,RunnerOverride};

extern "C" {
    fn native_remote_animation_definition_new(output: *mut Reference) -> *mut c_void;
    fn native_remote_animation_adapter_new(runner: *mut c_void, duration: i64, delay: i64,
        snapshot: bool, output: *mut Reference,logical:*const Reference) -> *mut c_void;
    fn native_remote_animation_definition_add(definition: *const Reference, transition: i32,
        activity_type: i32, adapter: *const Reference) -> *mut c_void;
}
unsafe fn result(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
}

/// Same resident RemoteAnimationAdapter; clones do not clone the runner or calling facts.
#[derive(Clone)]
pub struct RemoteAnimationAdapter(Reference);
impl RemoteAnimationAdapter {
    /// Borrows the same adapter for ActivityOptions.makeRemoteAnimation.
    pub fn as_reference(&self) -> &Reference { &self.0 }

    /// Original three-argument overload delegates to the four-argument overload with false.
    pub fn new(runner: Option<&SpIBinder>, duration: i64, delay: i64)
        -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut runner = runner.cloned();
        unsafe {
            result(native_remote_animation_adapter_new(runner.as_mut().map_or(std::ptr::null_mut(),
                |runner| runner.as_native_mut().cast()), duration, delay, false,
                output.as_mut_ptr(),std::ptr::null()))?;
            Ok(Self(output.assume_init()))
        }
    }
    /// Original local IRemoteAnimationRunner object, not an eagerly published
    /// native Binder. The same adapter writeToParcel supplies the real peer.
    pub fn new_logical(runner:&native_binder_constructor_sdk::LogicalBinder,duration:i64,delay:i64)
        ->Result<Self,CallbackFailure>{
        let mut output=MaybeUninit::uninit();unsafe{
            result(native_remote_animation_adapter_new(std::ptr::null_mut(),duration,delay,false,
                output.as_mut_ptr(),runner.as_reference()))?;Ok(Self(output.assume_init()))
        }
    }
}

/// Same resident Definition map. The optional activity type remains an original integer filter.
#[derive(Clone)]
pub struct RemoteAnimationDefinition(Reference);
impl RemoteAnimationDefinition {
    /// Original empty constructor.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        unsafe { result(native_remote_animation_definition_new(output.as_mut_ptr()))?;
            Ok(Self(output.assume_init())) }
    }
    /// Original two-argument overload delegates with ACTIVITY_TYPE_UNDEFINED (0).
    pub fn add_remote_animation(&self, transition: i32, adapter: Option<&RemoteAnimationAdapter>)
        -> Result<(), CallbackFailure> {
        self.add_remote_animation_for_activity_type(transition, 0, adapter)
    }
    /// Original three-argument API: same Adapter is stored and a later put replaces the entry.
    pub fn add_remote_animation_for_activity_type(&self, transition: i32, activity_type: i32,
        adapter: Option<&RemoteAnimationAdapter>) -> Result<(), CallbackFailure> {
        unsafe { result(native_remote_animation_definition_add(&self.0, transition, activity_type,
            adapter.map_or(std::ptr::null(), |adapter| &adapter.0))) }
    }
    /// Borrows this same public API capability for Activity.registerRemoteAnimations.
    pub fn as_reference(&self) -> &Reference { &self.0 }
}

