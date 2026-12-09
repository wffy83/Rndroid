// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Message.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless client of the original process-shared android.os.Message object.
#![allow(missing_docs)]
pub use abi::{ObjectToString, Scalars};
#[cfg(native_framework_libcore)]
use crate::native_message_abi;
use binder::{
    unstable_api::{new_spibinder, AsNative},
    SpIBinder,
};
use native_bundle_object_client::{Bundle, Parcelable, ParcelableReference};
use native_handler_runtime::{CallbackFailure, Handler};
use native_message_abi as abi;
use std::{ffi::c_void, ptr::NonNull};

#[cfg(target_os = "android")]
mod handler_callback;
#[cfg(target_os = "android")]
pub use handler_callback::{handler_with_callback, handler_with_current_callback, handler_with_dispatch,
    HandlerCallback, HandlerSubclass};

pub struct Message(NonNull<c_void>);
unsafe impl Send for Message {}
unsafe impl Sync for Message {}
impl Clone for Message {
    fn clone(&self) -> Self {
        unsafe {
            abi::native_message_retain(self.as_raw(), true);
        }
        Self(self.0)
    }
}
impl Drop for Message {
    fn drop(&mut self) {
        unsafe {
            abi::native_message_release(self.as_raw(), true);
        }
    }
}

impl Message {
    /// Obtains the original Message with an already-typed shared Runnable.
    pub fn obtain_with_shared_runnable(target: Option<&Handler>,
        runnable: &native_handler_runtime::runnable_abi::SharedRunnable<'_>,
        source: &native_application_abi::SharedReference) -> Result<Self, CallbackFailure> {
        unsafe { Self::obtain_with_runnable(target, Some(&runnable.descriptor()), source.as_reference()) }
    }

    /// Original public Message.obtain(Handler,Runnable), with the same pool,
    /// original callback identity and target assigned before the return.
    /// # Safety
    /// Paired actual callback/source on its original main-local or Send owner;
    /// source independently retains that enclosing object/code through release.
    unsafe fn obtain_with_runnable(target:Option<&Handler>,
        runnable:Option<&native_handler_runtime::runnable_abi::Runnable>,
        source:&native_application_abi::Reference)->Result<Self,CallbackFailure>{
        extern "C"{fn native_message_sdk_obtain_with_runnable(target:*const c_void,
            runnable:*const native_handler_runtime::runnable_abi::Runnable,
            source:*const native_application_abi::Reference,output:*mut *const c_void)->*mut c_void;}
        let mut output=std::ptr::null();
        let failure=native_message_sdk_obtain_with_runnable(target.map_or(std::ptr::null(),|target|
            target.clone().into_owned_native_handle()),runnable.map_or(std::ptr::null(),|value|value),source,&mut output);
        if failure.is_null(){Ok(Self::from_owned(output))}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
    /// Original Handler.sendMessage for this SAME public Message. Its canonical
    /// owner supplies callback-derived options, mark-in-use, dispatch precedence
    /// and pool recycling; the SDK never re-creates an incomplete Message.
    pub fn send_to_handler(&self, target: &Handler) -> Result<bool, CallbackFailure> {
        unsafe { target.send_message(self.as_raw()) }
    }
    /// Schedules this same pooled Message on the selected Handler after the requested delay.
    pub fn send_delayed_to_handler(&self, target: &Handler, delay: i64) -> Result<bool, CallbackFailure> {
        unsafe { target.send_message_delayed(self.as_raw(), delay) }
    }
    /// An actual escaping subclass message retains its enclosing component
    /// independently of the Handler's inward class member/code binding.
    pub fn send_to_handler_with_source(&self, target: &Handler, source: &native_application_abi::Reference)
        -> Result<bool, CallbackFailure> {
        unsafe { target.send_message_with_source(self.as_raw(), Some(source)) }
    }

    /// Original Handler field writes before MessageQueue's in-use/quit checks.
    /// # Safety
    /// Called only by the original shared Handler lifecycle adapter with a transferred public
    /// target handle; the Message may no longer be modified by its sender after acceptance.
    pub unsafe fn prepare_enqueue(
        &self,
        owned_target: *const c_void,
        work_source_uid: i32,
        asynchronous: bool,
    ) {
        abi::native_message_prepare_enqueue(
            self.as_raw(),
            owned_target,
            work_source_uid,
            asynchronous,
        );
    }
    /// # Safety
    /// Called under the original queue lock after successful in-use/quit checks, once per send.
    pub unsafe fn mark_enqueued(&self, when: u64) {
        abi::native_message_mark_enqueued(self.as_raw(), when);
    }
    /// # Safety
    /// Called exactly once at this queue entry's original recycle point. The return value must
    /// leave the queue state guard before destruction; exception dispatch must not call this.
    pub unsafe fn recycle_from_queue(
        &self,
    ) -> native_handler_runtime::message_abi::RetiredReferences {
        native_handler_runtime::message_abi::RetiredReferences {
            context: abi::native_message_recycle_from_queue(self.as_raw()),
            release: Some(abi::native_message_release_retired),
        }
    }
    pub fn obtain() -> Self {
        unsafe { Self::from_owned(abi::native_message_obtain()) }
    }
    /// # Safety
    /// Adopts one already registered outward reference from this Message owner, released
    /// exactly once. It must come from obtain or retain(outward=true), not a queue/pool Arc.
    pub unsafe fn from_owned(raw: *const c_void) -> Self {
        Self(NonNull::new(raw.cast_mut()).expect("owned Message"))
    }
    /// # Safety
    /// Acquires a reference to a borrowed live object from this same owner.
    pub unsafe fn from_borrowed(raw: *const c_void) -> Self {
        abi::native_message_retain(raw, true);
        Self::from_owned(raw)
    }
    pub fn as_raw(&self) -> *const c_void {
        self.0.as_ptr()
    }
    pub fn scalars(&self) -> Scalars {
        unsafe { abi::native_message_scalars(self.as_raw()) }
    }
    pub fn set_what(&self, value: i32) {
        unsafe {
            abi::native_message_set_what(self.as_raw(), value);
        }
    }
    pub fn set_arg1(&self, value: i32) {
        unsafe {
            abi::native_message_set_arg1(self.as_raw(), value);
        }
    }
    pub fn set_arg2(&self, value: i32) {
        unsafe {
            abi::native_message_set_arg2(self.as_raw(), value);
        }
    }
    /// Same nullable IBinder in the original non-Parcelable public obj field.
    pub fn set_binder_object(&self, binder: Option<&SpIBinder>) {
        extern "C" { fn native_message_sdk_set_binder_object(message: *const c_void,
            binder: *mut binder::unstable_api::AIBinder); }
        unsafe { native_message_sdk_set_binder_object(self.as_raw(),
            binder.map_or(std::ptr::null_mut(), |value| value.as_native().cast_mut())); }
    }
    pub fn binder_object(&self) -> Result<Option<SpIBinder>, CallbackFailure> {
        extern "C" { fn native_message_sdk_binder_object(message: *const c_void,
            output: *mut *mut binder::unstable_api::AIBinder) -> *mut c_void; }
        let mut output = std::ptr::null_mut();
        let failure = unsafe { native_message_sdk_binder_object(self.as_raw(), &mut output) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(if output.is_null() { None } else { unsafe { new_spibinder(output) } })
    }
    /// # Safety
    /// Same resident original object descriptor before send; instance/code and
    /// enclosing source remain live through all foreign release RETURN.
    pub unsafe fn set_original_object(&self,value:Option<&native_handler_runtime::runnable_abi::Object>)
        ->Result<(),CallbackFailure>{
        extern "C"{fn native_message_sdk_set_original_object(message:*const c_void,
            value:*const native_handler_runtime::runnable_abi::Object)->*mut c_void;}
        let failure=native_message_sdk_set_original_object(self.as_raw(),value.map_or(std::ptr::null(),|value|value));
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
    /// # Safety
    /// The paired original obj writer/domain. Returned code independently
    /// retains its old source through obj replacement/recycle and release RETURN.
    pub unsafe fn original_object(&self)->Result<Option<native_handler_runtime::runnable_abi::Object>,CallbackFailure>{
        extern "C"{fn native_message_sdk_original_object(message:*const c_void,present:*mut bool,
            output:*mut native_handler_runtime::runnable_abi::Object)->*mut c_void;}
        let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
        let failure=native_message_sdk_original_object(self.as_raw(),&mut present,output.as_mut_ptr());
        if failure.is_null(){Ok(present.then(||output.assume_init()))}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
    pub fn set_sending_uid(&self, value: i32) {
        unsafe {
            abi::native_message_set_sending_uid(self.as_raw(), value);
        }
    }
    pub fn set_asynchronous(&self, value: bool) {
        unsafe {
            abi::native_message_set_asynchronous(self.as_raw(), value);
        }
    }
    pub fn is_in_use(&self) -> bool {
        self.scalars().flags & 1 != 0
    }
    pub fn peek_data(&self) -> Option<Bundle> {
        self.data(false)
    }
    pub fn get_data(&self) -> Bundle {
        self.data(true).expect("Message.getData creates a Bundle")
    }
    fn data(&self, create: bool) -> Option<Bundle> {
        let raw = unsafe { abi::native_message_data(self.as_raw(), create) };
        if raw.is_null() {
            None
        } else {
            Some(unsafe { Bundle::from_owned(raw) })
        }
    }
    pub fn set_data(&self, data: Option<&Bundle>) {
        unsafe {
            abi::native_message_set_data(
                self.as_raw(),
                data.map_or(std::ptr::null(), Bundle::as_owner_reference),
            );
        }
    }
    /// Legacy Parcelable-only projection, not the original arbitrary Object field reader.
    /// The resident same-platform consumer uses the Message owner's direct Rust mObj access.
    pub fn object(&self) -> Result<Option<Parcelable>, CallbackFailure> {
        let mut value = ParcelableReference {
            object: std::ptr::null(),
            operations: std::ptr::null(),
        };
        let failure = unsafe { abi::native_message_object(self.as_raw(), &mut value) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        if value.object.is_null() {
            Ok(None)
        } else {
            Ok(Some(unsafe { Parcelable::from_owned(value) }))
        }
    }
    /// # Safety
    /// A nonnull value requires its original class owner's toString operation, with the
    /// same retained object/ABI lifetime, synchronous UTF-16 emission and failure contract.
    /// identity is the original owner's stable nonzero object token, identical for every
    /// reference to that object, distinct for other objects; never a clone-handle address.
    pub unsafe fn set_object(&self, value: Option<&Parcelable>, to_string: Option<ObjectToString>,
        identity: native_handler_runtime::ObjectToken) {
        let reference = value.map(Parcelable::as_borrowed);
        abi::native_message_set_object(
            self.as_raw(),
            reference.as_ref().map_or(std::ptr::null(), |value| value),
            to_string,
            identity.as_raw(),
        );
    }
    pub fn target(&self) -> Option<Handler> {
        let raw = unsafe { abi::native_message_target(self.as_raw()) };
        if raw.is_null() {
            None
        } else {
            Some(unsafe { Handler::from_owned_native_handle(raw) })
        }
    }
    pub fn set_target(&self, target: Option<&Handler>) {
        let raw = target.map_or(std::ptr::null(), |target| {
            target.clone().into_owned_native_handle()
        });
        unsafe {
            abi::native_message_set_target(self.as_raw(), raw);
        }
    }
    pub fn reply_to_binder(&self) -> Option<SpIBinder> {
        unsafe { new_spibinder(abi::native_message_reply_to(self.as_raw()).cast()) }
    }
    pub fn set_reply_to_binder(&self, binder: Option<&SpIBinder>) {
        unsafe {
            abi::native_message_set_reply_to(
                self.as_raw(),
                binder.map_or(std::ptr::null_mut(), |value| {
                    value.as_native().cast_mut().cast()
                }),
            );
        }
    }
    pub fn recycle(&self) -> Result<(), CallbackFailure> {
        let error = unsafe { abi::native_message_recycle(self.as_raw()) };
        if error.is_null() {
            Ok(())
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(error) })
        }
    }
    pub fn update_check_recycle(target_sdk: i32) {
        unsafe {
            abi::native_message_update_check_recycle(target_sdk);
        }
    }
}
