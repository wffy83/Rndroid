// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SimpleBroadcastReceiver's Consumer<Intent> and register(actions).
//! The resident SDK registration retains its actual enclosing object and code;
//! the member receiver's edge back to that same object is inward.
use native_application_abi::{Reference, SourceBinding};
use native_context_sdk::{BroadcastDelivery, BroadcastPendingResult, ContextReceiverCalls, Intent, IntentFilter,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, ReceiverCallbackError, ReceiverRegistrationSpec};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Weak}};

pub struct SimpleBroadcastReceiver { object: NativeBroadcastReceiverObject }
impl SimpleBroadcastReceiver {
    pub fn new<T: Send + Sync + 'static>(owner: Weak<T>,
        consume: fn(&T, &Intent) -> Result<(), CallbackFailure>, source: &SourceBinding) -> Self {
        Self { object: NativeBroadcastReceiverObject::new_with_source(
            "com.android.launcher3.util.SimpleBroadcastReceiver",
            Box::new(Consumer { owner, consume,outward:None }), Some(source.reference())) }
    }
    /// Same Consumer with its original enclosing object's complete outward
    /// source (for example Workspace's real View), not an Arc to a member alone.
    pub fn new_with_outward_reference<T:Send+Sync+'static>(owner:Weak<T>,
        consume:fn(&T,&Intent)->Result<(),CallbackFailure>,source:&SourceBinding,
        outward:fn(&T)->Result<Reference,CallbackFailure>)->Self{
        Self{object:NativeBroadcastReceiverObject::new_with_source(
            "com.android.launcher3.util.SimpleBroadcastReceiver",
            Box::new(Consumer{owner,consume,outward:Some(outward)}),Some(source.reference()))}
    }
    pub fn bind_source(&self, source: &SourceBinding) -> Result<(), CallbackFailure> {
        self.object.bind_source_binding(source)
    }
    pub fn register(&self, context: &impl ContextReceiverCalls, actions: &[&str]) -> Result<(), CallbackFailure> {
        let mut filter = IntentFilter::default();
        for action in actions { filter.add_action(*action); }
        self.register_filter(context, filter)
    }
    /// Original getPackageFilter: retain the package scheme and only add the
    /// literal scheme-specific matcher when TextUtils.isEmpty(pkg) is false.
    pub fn register_pkg_actions(&self, context: &impl ContextReceiverCalls, package: Option<&str>, actions: &[&str])
        -> Result<(), CallbackFailure> {
        let mut filter = IntentFilter::default();
        for action in actions { filter.add_action(*action); }
        filter.add_data_scheme("package");
        if let Some(package) = package.filter(|value| !value.is_empty()) {
            filter.add_literal_scheme_specific_part(package);
        }
        self.register_filter(context, filter)
    }
    fn register_filter(&self, context: &impl ContextReceiverCalls, filter: IntentFilter) -> Result<(), CallbackFailure> {
        let _sticky = context.register_original_receiver(&self.object, ReceiverRegistrationSpec {
            filter, flags: 0, required_permission: None }, None)?;
        Ok(())
    }
    /// Original explicit Context.unregisterReceiver, without the separate
    /// unregisterReceiverSafely helper's IllegalArgumentException catch.
    pub fn unregister_receiver(&self, context: &impl ContextReceiverCalls) -> Result<(), CallbackFailure> {
        context.unregister_original_receiver(&self.object)
    }
    /// Original helper catches only the actual IllegalArgumentException producer.
    /// A Remote/other unchecked failure is not an unregistered-receiver success.
    pub fn unregister_receiver_safely(&self, context: &impl ContextReceiverCalls) -> Result<(), CallbackFailure> {
        match context.unregister_original_receiver(&self.object) {
            Ok(()) => Ok(()),
            Err(error) => {
                let original = error;
                if native_throwable_sdk::has_catch_membership(&original,
                    native_throwable_sdk::CatchMembership::IllegalArgument) { Ok(()) }
                else { Err(original) }
            },
        }
    }
}
struct Consumer<T> { owner: Weak<T>, consume: fn(&T, &Intent) -> Result<(), CallbackFailure>,
    outward:Option<fn(&T)->Result<Reference,CallbackFailure>> }
impl<T: Send + Sync + 'static> NativeBroadcastReceiver for Consumer<T> {
    fn outward_reference(&self) -> Result<Option<Reference>, CallbackFailure> {
        let owner = self.owner.upgrade().expect("registering owner holds its receiver");
        if let Some(outward)=self.outward{return outward(&owner).map(Some);}
        // API: C:android.content.BroadcastReceiver#<init>()
        unsafe extern "C" fn retain<T>(data: *const c_void) { unsafe { Arc::increment_strong_count(data.cast::<T>()) }; }
        // API: C:android.content.BroadcastReceiver#<init>()
        unsafe extern "C" fn release<T>(data: *const c_void) { drop(unsafe { Arc::from_raw(data.cast::<T>()) }); }
        Ok(Some(unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(), retain::<T>, release::<T>) }))
    }
    fn on_receive(&self, _: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        _: &mut BroadcastPendingResult, _: &Reference) -> Result<(), ReceiverCallbackError> {
        let owner = self.owner.upgrade().expect("Framework delivery retains this complete receiver owner");
        (self.consume)(&owner, &delivery.intent).map_err(ReceiverCallbackError::Original)
    }
}
