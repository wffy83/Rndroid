// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/net/NetworkPolicyManager.java
// Copyright (C) 2011 The Android Open Source Project

//! Original Context-cached NetworkPolicyManager and two listener entry points.

#![allow(missing_docs)]

mod abi;
use abi::ListenerReference;
pub use abi::{
    ConstructorContext, ManagerIntResult, ManagerResult, NetworkPolicyListenerLocal,
    NetworkPolicyServiceLocal, PolicyString16, LISTENER_DESCRIPTOR, SERVICE_DESCRIPTOR,
};
use binder::unstable_api::{AIBinder, AsNative};
use binder::SpIBinder;
use native_context_abi::StatusRef;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;

/// Original NetworkPolicyManager.isProcStateAllowedWhileIdleOrPowerSaveMode(int, int).
pub fn is_proc_state_allowed_while_idle_or_power_save_mode(state: i32, capability: i32) -> bool {
    state != -1 && (state <= 5 || capability & (1 << 3) != 0)
}

/// Original NetworkPolicyManager.isProcStateAllowedWhileOnRestrictBackground(int, int).
pub fn is_proc_state_allowed_while_on_restrict_background(state: i32, capability: i32) -> bool {
    state != -1 && (state <= 5 || (state <= 6 && capability & (1 << 5) != 0))
}

extern "C" {
    fn native_network_policy_manager_new(
        context: *const ConstructorContext,
        service: *mut AIBinder,
    ) -> *const c_void;
    fn native_network_policy_manager_retain(manager: *const c_void);
    fn native_network_policy_manager_release(manager: *const c_void);
    fn native_network_policy_manager_downgrade(manager: *const c_void) -> *mut c_void;
    fn native_network_policy_manager_weak_upgrade(weak: *const c_void) -> *const c_void;
    fn native_network_policy_manager_weak_clone(weak: *const c_void) -> *mut c_void;
    fn native_network_policy_manager_weak_release(weak: *mut c_void);
    fn native_network_policy_listener_new(listener: ListenerReference) -> *const c_void;
    fn native_network_policy_listener_retain(listener: *const c_void);
    fn native_network_policy_listener_release(listener: *const c_void);
    fn native_network_policy_manager_listener(
        manager: *const c_void,
        listener: *const c_void,
        add: bool,
        complete: ManagerResult,
        output: *mut c_void,
    );
    fn native_network_policy_manager_callback(
        manager: *const c_void,
        listener: ListenerReference,
        add: bool,
        complete: ManagerResult,
        output: *mut c_void,
    );
    fn native_network_policy_manager_int_query(
        manager: *const c_void,
        operation: i32,
        uid: i32,
        metered: bool,
        complete: ManagerIntResult,
        output: *mut c_void,
    );
}

/// A Java `NetworkPolicyManager.Listener` analogue. Its Binder identity belongs to the handle.
pub trait NetworkPolicyListener: Send + Sync + 'static {
    fn on_uid_rules_changed(&self, _uid: i32, _rules: i32) -> Result<(), CallbackFailure> {
        Ok(())
    }
    fn on_metered_ifaces_changed(&self, _ifaces: Option<Vec<Option<Vec<u16>>>>)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn on_restrict_background_changed(&self, _restrict: bool) -> Result<(), CallbackFailure> {
        Ok(())
    }
    fn on_uid_policies_changed(&self, _uid: i32, _policies: i32) -> Result<(), CallbackFailure> {
        Ok(())
    }
    fn on_blocked_reason_changed(
        &self,
        _uid: i32,
        _old: i32,
        _new: i32,
    ) -> Result<(), CallbackFailure> {
        Ok(())
    }
}

/// Original `NetworkPolicyCallback` surface consumed by ConnectivityService.
pub trait NetworkPolicyCallback: Send + Sync + 'static {
    fn on_uid_blocked_reason_changed(&self, uid: i32, reasons: i32) -> Result<(), CallbackFailure>;
}

unsafe extern "C" fn release_listener(context: *mut c_void) {
    drop(Box::from_raw(
        context.cast::<Arc<dyn NetworkPolicyListener>>(),
    ));
}
unsafe extern "C" fn listener_uid_rules(context: *mut c_void, uid: i32, rules: i32) -> *mut c_void {
    let listener = &*context.cast::<Arc<dyn NetworkPolicyListener>>();
    listener
        .on_uid_rules_changed(uid, rules)
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe extern "C" fn listener_metered_ifaces(context: *mut c_void,
    values: *const PolicyString16, length: usize) -> *mut c_void {
    let listener = &*context.cast::<Arc<dyn NetworkPolicyListener>>();
    let values = if values.is_null() { None } else {
        let input = if length == 0 { &[] } else { std::slice::from_raw_parts(values, length) };
        Some(input.iter().map(|item| if item.data.is_null() { None }
            else { Some(if item.len == 0 { Vec::new() }
                else { std::slice::from_raw_parts(item.data, item.len).to_vec() }) }).collect())
    };
    listener.on_metered_ifaces_changed(values).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe extern "C" fn listener_restrict(context: *mut c_void, restrict: bool) -> *mut c_void {
    let listener = &*context.cast::<Arc<dyn NetworkPolicyListener>>();
    listener
        .on_restrict_background_changed(restrict)
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe extern "C" fn listener_uid_policies(
    context: *mut c_void,
    uid: i32,
    policies: i32,
) -> *mut c_void {
    let listener = &*context.cast::<Arc<dyn NetworkPolicyListener>>();
    listener
        .on_uid_policies_changed(uid, policies)
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe extern "C" fn listener_blocked(
    context: *mut c_void,
    uid: i32,
    old: i32,
    new: i32,
) -> *mut c_void {
    let listener = &*context.cast::<Arc<dyn NetworkPolicyListener>>();
    listener
        .on_blocked_reason_changed(uid, old, new)
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn listener_reference_with_identity(
    listener: Arc<dyn NetworkPolicyListener>,
    identity: *const c_void,
) -> ListenerReference {
    ListenerReference {
        identity,
        context: Box::into_raw(Box::new(listener)).cast(),
        uid_rules_changed: listener_uid_rules,
        metered_ifaces_changed: listener_metered_ifaces,
        restrict_background_changed: listener_restrict,
        uid_policies_changed: listener_uid_policies,
        blocked_reason_changed: listener_blocked,
        release: release_listener,
    }
}

fn listener_reference(listener: Arc<dyn NetworkPolicyListener>) -> ListenerReference {
    let identity = Arc::as_ptr(&listener) as *const () as *const c_void;
    listener_reference_with_identity(listener, identity)
}

struct CallbackProxy(Arc<dyn NetworkPolicyCallback>);
impl NetworkPolicyListener for CallbackProxy {
    fn on_blocked_reason_changed(
        &self,
        uid: i32,
        old: i32,
        new: i32,
    ) -> Result<(), CallbackFailure> {
        if old != new {
            self.0.on_uid_blocked_reason_changed(uid, new)
        } else {
            Ok(())
        }
    }
}

/// One original listener Binder; clones retain the same Binder identity.
pub struct NetworkPolicyListenerHandle(NonNull<c_void>);
unsafe impl Send for NetworkPolicyListenerHandle {}
unsafe impl Sync for NetworkPolicyListenerHandle {}
impl NetworkPolicyListenerHandle {
    pub fn new(listener: Arc<dyn NetworkPolicyListener>) -> Self {
        let reference = listener_reference(listener);
        Self(
            NonNull::new(unsafe { native_network_policy_listener_new(reference) }.cast_mut())
                .expect("INetworkPolicyListener Binder allocation"),
        )
    }
}
impl Clone for NetworkPolicyListenerHandle {
    fn clone(&self) -> Self {
        unsafe { native_network_policy_listener_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for NetworkPolicyListenerHandle {
    fn drop(&mut self) {
        unsafe { native_network_policy_listener_release(self.0.as_ptr()) }
    }
}

/// One Context-cached framework manager. All mutable callback state lives in its original
/// process-shared owner DSO; this client is only an opaque retained handle.
pub struct NetworkPolicyManager(NonNull<c_void>);
unsafe impl Send for NetworkPolicyManager {}
unsafe impl Sync for NetworkPolicyManager {}
impl NetworkPolicyManager {
    /// Retains an actual Context-selected API object, without constructing another manager.
    pub fn from_reference(reference: &native_application_abi::Reference) -> Self {
        unsafe { native_network_policy_manager_retain(reference.as_ptr()); }
        Self(NonNull::new(reference.as_ptr().cast_mut()).expect("non-null original manager"))
    }
    /// Retains the same API object for an opaque getSystemService result.
    pub fn reference(&self) -> native_application_abi::Reference {
        unsafe { native_network_policy_manager_retain(self.0.as_ptr()); }
        unsafe { native_application_abi::Reference::from_raw_parts( self.0.as_ptr(),
            native_network_policy_manager_retain, native_network_policy_manager_release ) }
    }
    /// Captures this exact Context-cached manager identity without extending its strong lifetime.
    /// Callbacks can upgrade while the Context slot/Job root retains the original manager.
    pub fn downgrade(&self) -> WeakNetworkPolicyManager {
        WeakNetworkPolicyManager(
            NonNull::new(unsafe { native_network_policy_manager_downgrade(self.0.as_ptr()) })
                .expect("NetworkPolicyManager weak allocation"),
        )
    }
    pub fn new(context: ConstructorContext, mut service: SpIBinder) -> Self {
        Self(
            NonNull::new(
                unsafe { native_network_policy_manager_new(&context, service.as_native_mut()) }
                    .cast_mut(),
            )
            .expect("NetworkPolicyManager constructor"),
        )
    }

    fn listener_call(
        &self,
        listener: &NetworkPolicyListenerHandle,
        add: bool,
    ) -> binder::Result<()> {
        unsafe extern "C" fn receive(out: *mut c_void, status: StatusRef) {
            *out.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        let mut result = None;
        unsafe {
            native_network_policy_manager_listener(
                self.0.as_ptr(),
                listener.0.as_ptr(),
                add,
                receive,
                (&mut result as *mut Option<binder::Result<()>>).cast(),
            )
        };
        result.expect("NetworkPolicyManager synchronous listener completion")
    }

    pub fn register_listener(&self, listener: &NetworkPolicyListenerHandle) -> binder::Result<()> {
        self.listener_call(listener, true)
    }

    pub fn unregister_listener(
        &self,
        listener: &NetworkPolicyListenerHandle,
    ) -> binder::Result<()> {
        self.listener_call(listener, false)
    }

    fn callback_call(
        &self,
        callback: Arc<dyn NetworkPolicyCallback>,
        add: bool,
    ) -> binder::Result<()> {
        unsafe extern "C" fn receive(out: *mut c_void, status: StatusRef) {
            *out.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        let mut result = None;
        let identity = Arc::as_ptr(&callback) as *const () as *const c_void;
        let listener = Arc::new(CallbackProxy(callback)) as Arc<dyn NetworkPolicyListener>;
        unsafe {
            native_network_policy_manager_callback(
                self.0.as_ptr(),
                listener_reference_with_identity(listener, identity),
                add,
                receive,
                (&mut result as *mut Option<binder::Result<()>>).cast(),
            )
        };
        result.expect("NetworkPolicyManager synchronous callback completion")
    }

    pub fn register_network_policy_callback(
        &self,
        callback: Arc<dyn NetworkPolicyCallback>,
    ) -> binder::Result<()> {
        self.callback_call(callback, true)
    }

    pub fn unregister_network_policy_callback(
        &self,
        callback: &Arc<dyn NetworkPolicyCallback>,
    ) -> binder::Result<()> {
        self.callback_call(callback.clone(), false)
    }

    fn int_query(&self, operation: i32, uid: i32, metered: bool) -> binder::Result<i32> {
        unsafe extern "C" fn receive(out: *mut c_void, value: i32, status: StatusRef) {
            *out.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result().map(|()| value));
        }
        let mut result = None;
        unsafe {
            native_network_policy_manager_int_query(
                self.0.as_ptr(),
                operation,
                uid,
                metered,
                receive,
                (&mut result as *mut Option<binder::Result<i32>>).cast(),
            )
        };
        result.expect("NetworkPolicyManager synchronous query completion")
    }

    pub fn get_restrict_background_status(&self, uid: i32) -> binder::Result<i32> {
        self.int_query(14, uid, false)
    }
    pub fn is_uid_networking_blocked(&self, uid: i32, metered: bool) -> binder::Result<bool> {
        self.int_query(25, uid, metered).map(|value| value != 0)
    }
    pub fn is_uid_restricted_on_metered_networks(&self, uid: i32) -> binder::Result<bool> {
        self.int_query(26, uid, false).map(|value| value != 0)
    }
}

/// Weak reference to the original process-shared manager, never a Context cache lookup.
pub struct WeakNetworkPolicyManager(NonNull<c_void>);
unsafe impl Send for WeakNetworkPolicyManager {}
unsafe impl Sync for WeakNetworkPolicyManager {}
impl WeakNetworkPolicyManager {
    /// Returns the same live manager object, or `None` after its final strong owner releases it.
    pub fn upgrade(&self) -> Option<NetworkPolicyManager> {
        NonNull::new(unsafe { native_network_policy_manager_weak_upgrade(self.0.as_ptr()) }.cast_mut())
            .map(NetworkPolicyManager)
    }
}
impl Clone for WeakNetworkPolicyManager {
    fn clone(&self) -> Self {
        Self(NonNull::new(unsafe { native_network_policy_manager_weak_clone(self.0.as_ptr()) })
            .expect("NetworkPolicyManager weak clone"))
    }
}
impl Drop for WeakNetworkPolicyManager {
    fn drop(&mut self) {
        unsafe { native_network_policy_manager_weak_release(self.0.as_ptr()) }
    }
}
impl Clone for NetworkPolicyManager {
    fn clone(&self) -> Self {
        unsafe { native_network_policy_manager_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for NetworkPolicyManager {
    fn drop(&mut self) {
        unsafe { native_network_policy_manager_release(self.0.as_ptr()) }
    }
}
