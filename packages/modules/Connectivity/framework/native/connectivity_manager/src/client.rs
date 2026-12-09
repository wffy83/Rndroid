// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque references to the shared framework-connectivity Manager and NetworkInfo owner.
#![allow(missing_docs)]
mod abi;
#[path="network_capabilities_client.rs"]
mod network_capabilities;
pub use abi::{
    ConnectivityContextOps, ConnectivityCountResult, ConnectivityManagerLocal,
    ConnectivityResult, ConstructorContext,
    NetworkCallbackRef, NetworkInfoResult, NetworkRequestResult, RequestNetwork, DESCRIPTOR,
};
use binder::{
    unstable_api::{AIBinder, AsNative},
    SpIBinder,
};
use native_context_abi::StatusRef;
use native_handler_runtime::CallbackFailure;
use native_network_client::Network;
use native_network_request_client::NetworkCapabilities;
use std::sync::Arc;
use std::{ffi::c_void, ptr::NonNull};

/// The original callback object retained by both Job and ConnectivityManager. The current
/// Job consumer overrides these three methods; other methods remain in NetworkCallback's
/// framework base implementation and are dispatched only when their producer is present.
pub trait NetworkCallback: Send + Sync + 'static {
    /// Independent resident declaring code for an inner callback's weak inward capture.
    /// Existing resident callbacks need no additional lease.
    fn source_code(&self)->Option<native_application_abi::Reference>{None}
    /// Roots the same original enclosing owner. The registration/old dispatch loan,
    /// not the callback's own field, retains this outward reference.
    fn acquire_source(&self)->Result<Option<native_application_abi::Reference>,CallbackFailure>{Ok(None)}
    fn on_available(&self, network: Network) -> Result<(), CallbackFailure>;
    fn on_capabilities_changed(
        &self,
        network: Network,
        capabilities: NetworkCapabilities,
    ) -> Result<(), CallbackFailure>;
    fn on_lost(&self, network: Network) -> Result<(), CallbackFailure>;
}

/// Transfers one strong reference to the original callback object into the CM owner.
pub fn callback_reference(callback: Arc<dyn NetworkCallback>) -> NetworkCallbackRef {
    struct Declaration{object:Arc<dyn NetworkCallback>,code:Option<native_application_abi::Reference>}
    unsafe extern "C" fn available(context: *mut c_void, network: *const c_void) -> *mut c_void {
        let callback = &(*context.cast::<Declaration>()).object;
        let network = Network::retain_from_borrowed(network).expect("available Network");
        callback
            .on_available(network)
            .err()
            .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }
    unsafe extern "C" fn capabilities_changed(
        context: *mut c_void,
        network: *const c_void,
        capabilities: *const c_void,
    ) -> *mut c_void {
        let callback = &(*context.cast::<Declaration>()).object;
        let network = Network::retain_from_borrowed(network).expect("capabilities Network");
        let capabilities = NetworkCapabilities::retain_from_borrowed(capabilities)
            .expect("complete NetworkCapabilities");
        callback
            .on_capabilities_changed(network, capabilities)
            .err()
            .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }
    unsafe extern "C" fn lost(context: *mut c_void, network: *const c_void) -> *mut c_void {
        let callback = &(*context.cast::<Declaration>()).object;
        let network = Network::retain_from_borrowed(network).expect("lost Network");
        callback
            .on_lost(network)
            .err()
            .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }
    unsafe extern "C" fn release(context: *mut c_void) {
        drop(Box::from_raw(context.cast::<Declaration>()));
    }
    // API: C:android.net.ConnectivityManager.NetworkCallback#<init>()
    unsafe extern "C" fn acquire(context:*mut c_void,present:*mut bool,output:*mut native_application_abi::Reference)->*mut c_void{
        match (*context.cast::<Declaration>()).object.acquire_source(){
            Ok(Some(root))=>{output.write(root);*present=true;std::ptr::null_mut()},
            Ok(None)=>{*present=false;std::ptr::null_mut()},Err(error)=>error.into_owned_handle(),
        }
    }
    let identity = Arc::as_ptr(&callback) as *const () as *const c_void;
    let code=callback.source_code();
    let mut declaration=Box::new(Declaration{object:callback,code});
    let source_code=declaration.code.as_ref().map_or(std::ptr::null(),|code|code as *const _);
    let context=(&mut *declaration as *mut Declaration).cast();
    let _=Box::into_raw(declaration);
    NetworkCallbackRef {
        identity,
        context,
        available,
        capabilities_changed,
        lost,
        release,
        source_code,
        // A genuinely resident Frame callback may still have an enclosing SS
        // object. No image lease does NOT imply no original enclosing capture.
        acquire_source:Some(acquire),
    }
}

extern "C" {
    fn native_connectivity_manager_new(
        context: *const ConstructorContext,
        service: *mut AIBinder,
    ) -> *const c_void;
    fn native_connectivity_manager_retain(manager: *const c_void);
    fn native_connectivity_manager_release(manager: *const c_void);
    fn native_connectivity_manager_system_ready(
        manager: *const c_void, complete: ConnectivityResult, output: *mut c_void,
    );
    fn native_connectivity_manager_active_network_info(
        manager: *const c_void,
        complete: NetworkInfoResult,
        output: *mut c_void,
    );
    fn native_connectivity_manager_network_state_snapshots_count(
        manager: *const c_void,
        complete: ConnectivityCountResult,
        output: *mut c_void,
    );
    fn native_connectivity_manager_policy_call(
        manager: *const c_void,
        operation: u32,
        first: i32,
        second: i32,
        third: i32,
        uids: *const i32,
        length: usize,
        complete: ConnectivityResult,
        output: *mut c_void,
    );
    fn native_connectivity_network_info_release(info: *const c_void);
    fn native_connectivity_no_service_network_info_new() -> *const c_void;
    fn native_connectivity_network_info_type(info: *const c_void) -> i32;
    fn native_connectivity_network_info_connected(info: *const c_void) -> bool;
    fn native_connectivity_network_callback_new(listener: NetworkCallbackRef) -> *const c_void;
    fn native_connectivity_network_callback_retain(callback: *const c_void);
    fn native_connectivity_network_callback_release(callback: *const c_void);
    fn native_connectivity_manager_register_network_callback(
        manager: *const c_void,
        request: *const c_void,
        callback: *const c_void,
    ) -> *mut c_void;
    fn native_connectivity_manager_register_network_callback_on_handler(
        manager: *const c_void,
        request: *const c_void,
        callback: *const c_void,
        handler: *const c_void,
    ) -> *mut c_void;
    fn native_connectivity_manager_unregister_network_callback(
        manager: *const c_void,
        callback: *const c_void,
    ) -> *mut c_void;
}

/// The framework NetworkCallback base object; its networkRequest field remains in the shared
/// ConnectivityManager owner. The Job subclass implementation is retained by its C operations.
pub struct NetworkCallbackHandle(NonNull<c_void>);
unsafe impl Send for NetworkCallbackHandle {}
unsafe impl Sync for NetworkCallbackHandle {}
impl NetworkCallbackHandle {
    pub fn new(callback: Arc<dyn NetworkCallback>) -> Self {
        Self(
            NonNull::new(
                unsafe { native_connectivity_network_callback_new(callback_reference(callback)) }
                    .cast_mut(),
            )
            .expect("NetworkCallback allocation"),
        )
    }

    /// Borrows the same framework callback identity retained by CM's process-wide sCallbacks.
    pub fn as_owner_reference(&self) -> *const c_void {
        self.0.as_ptr()
    }
}
impl Clone for NetworkCallbackHandle {
    fn clone(&self) -> Self {
        unsafe { native_connectivity_network_callback_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for NetworkCallbackHandle {
    fn drop(&mut self) {
        unsafe { native_connectivity_network_callback_release(self.0.as_ptr()) };
    }
}

pub struct ConnectivityManager(NonNull<c_void>);
unsafe impl Send for ConnectivityManager {}
unsafe impl Sync for ConnectivityManager {}
impl ConnectivityManager {
    /// Retains the same original manager produced by SystemServiceRegistry's module factory.
    pub fn from_reference(reference: &native_application_abi::Reference) -> Self {
        let owned = reference.clone();
        let manager = Self(NonNull::new(owned.as_ptr().cast_mut()).expect("ConnectivityManager reference"));
        std::mem::forget(owned);
        manager
    }
    /// Borrows this API object's actual reference without exposing its private fields.
    pub fn reference(&self) -> native_application_abi::Reference {
        unsafe { native_connectivity_manager_retain(self.0.as_ptr()); }
        unsafe { native_application_abi::Reference::from_raw_parts(
            self.0.as_ptr(), native_connectivity_manager_retain,
            native_connectivity_manager_release,
        ) }
    }
    /// Original module-library systemReady on this manager's IConnectivityManager object.
    pub fn system_ready(&self) -> binder::Result<()> {
        // API: M:android.net.ConnectivityManager#systemReady()
        unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef) {
            *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        let mut result = None;
        unsafe { native_connectivity_manager_system_ready(
            self.0.as_ptr(), receive, (&mut result as *mut Option<binder::Result<()>>).cast(),
        ); }
        result.expect("synchronous ConnectivityManager systemReady result")
    }
    pub fn new(context: ConstructorContext, mut service: SpIBinder) -> Self {
        Self(
            NonNull::new(
                unsafe { native_connectivity_manager_new(&context, service.as_native_mut()) }
                    .cast_mut(),
            )
            .expect("ConnectivityManager constructor"),
        )
    }
    pub fn get_active_network_info(&self) -> binder::Result<Option<NetworkInfo>> {
        unsafe extern "C" fn receive(output: *mut c_void, info: *const c_void, status: StatusRef) {
            let info = NonNull::new(info.cast_mut()).map(NetworkInfo);
            *output.cast::<Option<binder::Result<Option<NetworkInfo>>>>() =
                Some(status.copy_result().map(|()| info));
        }
        let mut result = None;
        unsafe {
            native_connectivity_manager_active_network_info(
                self.0.as_ptr(),
                receive,
                (&mut result as *mut Option<binder::Result<Option<NetworkInfo>>>).cast(),
            );
        }
        result.expect("synchronous ConnectivityManager result")
    }

    /// Synchronous NPMS boot consumer of the same CS live-agent table. The current producer
    /// has no agents; a later nonempty table is an explicit unsupported branch, not empty data.
    pub fn get_all_network_state_snapshots_count(&self) -> binder::Result<usize> {
        unsafe extern "C" fn receive(output: *mut c_void, count: usize, status: StatusRef) {
            *output.cast::<Option<binder::Result<usize>>>() =
                Some(status.copy_result().map(|()| count));
        }
        let mut result = None;
        unsafe { native_connectivity_manager_network_state_snapshots_count(
            self.0.as_ptr(), receive,
            (&mut result as *mut Option<binder::Result<usize>>).cast(),
        ) };
        result.expect("synchronous ConnectivityManager snapshot count")
    }

    /// Original default-Handler LISTEN registration, retaining this callback identity only
    /// after the service returned a nonnull NetworkRequest. The returned failure is original.
    pub fn register_network_callback(
        &self,
        request: &native_network_request_client::NetworkRequest,
        callback: &NetworkCallbackHandle,
    ) -> Result<(), CallbackFailure> {
        let failure = unsafe {
            native_connectivity_manager_register_network_callback(
                self.0.as_ptr(),
                request.as_owner_reference(),
                callback.as_owner_reference(),
            )
        };
        if failure.is_null() {
            Ok(())
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }

    /// Three-argument overload: constructs CallbackHandler on the caller's supplied Looper,
    /// without touching ConnectivityManager's process-default ConnectivityThread Handler.
    pub fn register_network_callback_on_handler(
        &self,
        request: &native_network_request_client::NetworkRequest,
        callback: &NetworkCallbackHandle,
        handler: &native_handler_runtime::Handler,
    ) -> Result<(), CallbackFailure> {
        let failure = unsafe {
            native_connectivity_manager_register_network_callback_on_handler(
                self.0.as_ptr(), request.as_owner_reference(), callback.as_owner_reference(),
                handler.clone().into_owned_native_handle(),
            )
        };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original immediate callback-map removal follows each successful service release RPC.
    pub fn unregister_network_callback(
        &self,
        callback: &NetworkCallbackHandle,
    ) -> Result<(), CallbackFailure> {
        let failure = unsafe {
            native_connectivity_manager_unregister_network_callback(
                self.0.as_ptr(),
                callback.as_owner_reference(),
            )
        };
        if failure.is_null() {
            Ok(())
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }

    fn policy_call(
        &self,
        operation: u32,
        first: i32,
        second: i32,
        third: i32,
        uids: &[i32],
    ) -> binder::Result<()> {
        unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef) {
            *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        let mut result = None;
        unsafe {
            native_connectivity_manager_policy_call(
                self.0.as_ptr(),
                operation,
                first,
                second,
                third,
                uids.as_ptr(),
                uids.len(),
                receive,
                (&mut result as *mut Option<binder::Result<()>>).cast(),
            );
        }
        result.expect("synchronous ConnectivityManager policy result")
    }

    /// Original add/remove UID on the metered-network allowlist.
    pub fn update_metered_network_allow_list(&self, uid: i32, add: bool) -> binder::Result<()> {
        self.policy_call(1, uid, i32::from(add), 0, &[])
    }
    /// Original add/remove UID on the metered-network denylist.
    pub fn update_metered_network_deny_list(&self, uid: i32, add: bool) -> binder::Result<()> {
        self.policy_call(2, uid, i32::from(add), 0, &[])
    }
    /// Original firewall UID rule forwarding through IConnectivityManager.
    pub fn set_uid_firewall_rule(&self, chain: i32, uid: i32, rule: i32) -> binder::Result<()> {
        self.policy_call(3, chain, uid, rule, &[])
    }
    /// Original child-chain toggle forwarding through IConnectivityManager.
    pub fn set_firewall_chain_enabled(&self, chain: i32, enabled: bool) -> binder::Result<()> {
        self.policy_call(4, chain, i32::from(enabled), 0, &[])
    }
    /// Original replacement of the specified child chain's UID membership.
    pub fn replace_firewall_chain(&self, chain: i32, uids: &[i32]) -> binder::Result<()> {
        self.policy_call(5, chain, 0, 0, uids)
    }
}
impl Clone for ConnectivityManager {
    fn clone(&self) -> Self {
        unsafe {
            native_connectivity_manager_retain(self.0.as_ptr());
        }
        Self(self.0)
    }
}
impl Drop for ConnectivityManager {
    fn drop(&mut self) {
        unsafe {
            native_connectivity_manager_release(self.0.as_ptr());
        }
    }
}

pub struct NetworkInfo(NonNull<c_void>);
unsafe impl Send for NetworkInfo {}
unsafe impl Sync for NetworkInfo {}
impl NetworkInfo {
    /// Original `new NetworkInfo(TYPE_NONE, 0, "", "")` for CS's no-service NAI only.
    pub fn no_service_sentinel() -> Self {
        Self(
            NonNull::new(unsafe { native_connectivity_no_service_network_info_new() }.cast_mut())
                .expect("NetworkInfo constructor allocation"),
        )
    }
    pub fn network_type(&self) -> i32 {
        unsafe { native_connectivity_network_info_type(self.0.as_ptr()) }
    }
    pub fn is_connected(&self) -> bool {
        unsafe { native_connectivity_network_info_connected(self.0.as_ptr()) }
    }
}
impl Drop for NetworkInfo {
    fn drop(&mut self) {
        unsafe {
            native_connectivity_network_info_release(self.0.as_ptr());
        }
    }
}
