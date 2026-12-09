// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque PacProxyManager and installed-listener identity in the original framework owner.
#![allow(missing_docs)]
mod abi;
pub use abi::{ConstructorContext, PacProxyManagerLocal, PacResult, DESCRIPTOR};
use binder::unstable_api::{AIBinder, AsNative};
use binder::SpIBinder;
use native_context_abi::StatusRef;
use native_handler_runtime::Handler;
use std::ffi::c_void;
use std::ptr::NonNull;

extern "C" {
    fn native_pac_proxy_manager_new(
        context: *const ConstructorContext,
        service: *mut AIBinder,
    ) -> *const c_void;
    fn native_pac_proxy_manager_retain(manager: *const c_void);
    fn native_pac_proxy_manager_release(manager: *const c_void);
    fn native_pac_proxy_listener_new(handler: *const c_void, event: i32) -> *const c_void;
    fn native_pac_proxy_listener_retain(listener: *const c_void);
    fn native_pac_proxy_listener_release(listener: *const c_void);
    fn native_pac_proxy_manager_listener(
        manager: *const c_void,
        listener: *const c_void,
        add: bool,
        complete: PacResult,
        output: *mut c_void,
    );
}

pub struct PacProxyManager(NonNull<c_void>);
unsafe impl Send for PacProxyManager {}
unsafe impl Sync for PacProxyManager {}
impl PacProxyManager {
    pub fn new(context: ConstructorContext, mut service: SpIBinder) -> Self {
        Self(
            NonNull::new(
                unsafe { native_pac_proxy_manager_new(&context, service.as_native_mut()) }
                    .cast_mut(),
            )
            .expect("PacProxyManager constructor"),
        )
    }
    fn listener(&self, listener: &PacProxyInstalledListener, add: bool) -> binder::Result<()> {
        unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef) {
            *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        let mut result = None;
        unsafe {
            native_pac_proxy_manager_listener(
                self.0.as_ptr(),
                listener.0.as_ptr(),
                add,
                receive,
                (&mut result as *mut Option<binder::Result<()>>).cast(),
            )
        };
        result.expect("PacProxyManager listener synchronous completion")
    }
    /// Original addPacProxyInstalledListener: duplicate detection and map insertion precede RPC.
    pub fn add_pac_proxy_installed_listener(
        &self,
        listener: &PacProxyInstalledListener,
    ) -> binder::Result<()> {
        self.listener(listener, true)
    }
    /// Original removal: forget local proxy before IPC, no rollback on remote failure.
    pub fn remove_pac_proxy_installed_listener(
        &self,
        listener: &PacProxyInstalledListener,
    ) -> binder::Result<()> {
        self.listener(listener, false)
    }
}
impl Clone for PacProxyManager {
    fn clone(&self) -> Self {
        unsafe { native_pac_proxy_manager_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for PacProxyManager {
    fn drop(&mut self) {
        unsafe { native_pac_proxy_manager_release(self.0.as_ptr()) };
    }
}

/// One original listener object; cloning preserves identity across add/remove and service death.
pub struct PacProxyInstalledListener(NonNull<c_void>);
unsafe impl Send for PacProxyInstalledListener {}
unsafe impl Sync for PacProxyInstalledListener {}
impl PacProxyInstalledListener {
    /// Borrows the original listener object, not a replacement registration key.
    pub fn as_native_handle(&self) -> *const c_void { self.0.as_ptr() }
    /// Retains the borrowed original listener for a synchronous manager operation.
    ///
    /// # Safety
    /// The handle must name a live listener allocated by the original producer.
    pub unsafe fn from_borrowed_handle(handle: *const c_void) -> Self {
        native_pac_proxy_listener_retain(handle);
        Self(NonNull::new(handle.cast_mut()).expect("non-null original listener"))
    }
    /// Retains ProxyTracker's original Handler executor and event with the callback Binder.
    pub fn new(handler: Handler, event: i32) -> Self {
        Self(
            NonNull::new(
                unsafe { native_pac_proxy_listener_new(handler.into_owned_native_handle(), event) }
                    .cast_mut(),
            )
            .expect("PacProxyInstalledListener allocation"),
        )
    }
}
impl Clone for PacProxyInstalledListener {
    fn clone(&self) -> Self {
        unsafe { native_pac_proxy_listener_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for PacProxyInstalledListener {
    fn drop(&mut self) {
        unsafe { native_pac_proxy_listener_release(self.0.as_ptr()) };
    }
}
