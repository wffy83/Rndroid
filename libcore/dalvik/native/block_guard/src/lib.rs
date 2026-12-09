// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BlockGuard policy references. StrictMode owns detection/penalties; this owner only
//! stores and dispatches the original per-thread and per-process policy callbacks.
#![allow(missing_docs)]
#[cfg(not(native_framework_libcore))]
use native_block_guard_abi::{Failure, Operation};

#[cfg(native_framework_libcore)]
#[path = "device.rs"]
mod policies;
#[cfg(native_framework_libcore)]
pub(crate) use policies::{ThreadPolicyScope, VmPolicy, current_thread_policy, path_operation,
    set_thread_policy, set_vm_policy, thread_operation};

#[cfg(not(native_framework_libcore))]
mod policies {
    use native_block_guard_abi::{Failure, Operation, ThreadCallbacks, VmCallbacks};
    use once_cell::sync::Lazy;
    use std::{cell::RefCell, ffi::c_void, sync::{Arc, Mutex}};

    struct ThreadPolicy(ThreadCallbacks);
    // The callback ABI requires contexts to support shared policy references.
    unsafe impl Send for ThreadPolicy {}
    unsafe impl Sync for ThreadPolicy {}
    impl Drop for ThreadPolicy {
        fn drop(&mut self) { unsafe { (self.0.release)(self.0.context) } }
    }
    struct VmPolicy(VmCallbacks);
    // The VM policy C ABI requires its context to be safe for concurrent callbacks/destruction.
    unsafe impl Send for VmPolicy {}
    unsafe impl Sync for VmPolicy {}
    impl Drop for VmPolicy {
        fn drop(&mut self) { unsafe { (self.0.release)(self.0.context) } }
    }
    unsafe extern "C" fn release_lax(_: *mut c_void) {}
    unsafe extern "C" fn lax_vm(_: *mut c_void, _: *const u16, _: usize) -> Failure { Failure::success() }

    // A single immutable LAX identity. Policy references can be shared explicitly, but a new thread
    // starts with LAX; the thread-local slot itself is not inherited.
    static LAX_THREAD: u8 = 0;
    thread_local! {
        static THREAD: RefCell<Option<Arc<ThreadPolicy>>> = RefCell::new(None);
    }
    static LAX_VM: Lazy<Arc<VmPolicy>> = Lazy::new(|| Arc::new(VmPolicy(VmCallbacks {
        context: std::ptr::null_mut(), invoke: lax_vm, release: release_lax,
    })));
    static VM: Lazy<Mutex<Arc<VmPolicy>>> = Lazy::new(|| Mutex::new(LAX_VM.clone()));

    // LAX's exported handle is one immutable identity token, never a context allocation to free.
    fn lax_thread_handle() -> *const c_void { (&LAX_THREAD as *const u8).cast() }

    /// # Safety
    /// Callbacks obey the ABI and their context ownership transfers to this owner.
    /// A non-null class identifies the exact context layout issued by its declaration.
    #[no_mangle]
    pub unsafe extern "C" fn native_block_guard_create_thread_policy(callbacks: ThreadCallbacks)
        -> *const c_void { Arc::into_raw(Arc::new(ThreadPolicy(callbacks))).cast() }

    /// # Safety
    /// An unreleased acquired thread-policy handle (or LAX).
    #[no_mangle]
    pub unsafe extern "C" fn native_block_guard_release_thread_policy(policy: *const c_void) {
        if policy != lax_thread_handle() { drop(Arc::from_raw(policy.cast::<ThreadPolicy>())); }
    }
    #[no_mangle]
    pub extern "C" fn native_block_guard_get_thread_policy() -> *const c_void {
        THREAD.with(|slot| slot.borrow().as_ref().map_or_else(lax_thread_handle,
            |policy| Arc::into_raw(policy.clone()).cast()))
    }
    /// # Safety
    /// Policy is a live acquired reference; returned context is borrowed until it is released.
    #[no_mangle]
    pub unsafe extern "C" fn native_block_guard_thread_policy_context(policy: *const c_void,
        class: *const c_void) -> *mut c_void {
        if policy == lax_thread_handle() || class.is_null() { return std::ptr::null_mut(); }
        let callbacks = &(*policy.cast::<ThreadPolicy>()).0;
        if callbacks.class == class { callbacks.context }
        else { std::ptr::null_mut() }
    }
    /// # Safety
    /// A live acquired handle or LAX. The caller retains its reference.
    #[no_mangle]
    pub unsafe extern "C" fn native_block_guard_set_thread_policy(policy: *const c_void) -> bool {
        if policy.is_null() { return false; }
        let next = if policy == lax_thread_handle() { None } else {
            Arc::increment_strong_count(policy.cast::<ThreadPolicy>());
            Some(Arc::from_raw(policy.cast::<ThreadPolicy>()))
        };
        let old = THREAD.with(|slot| slot.replace(next));
        drop(old); // A context destructor may reenter; the RefCell borrow has ended.
        true
    }
    #[no_mangle]
    pub extern "C" fn native_block_guard_set_thread_lax() {
        let old = THREAD.with(|slot| slot.replace(None));
        drop(old);
    }
    pub(super) fn thread_operation(operation: Operation) -> Failure {
        let policy = THREAD.with(|slot| slot.borrow().clone());
        policy.map_or_else(Failure::success,
            |policy| unsafe { (policy.0.invoke)(policy.0.context, operation) })
    }
    /// # Safety
    /// Context ownership transfers; VM callbacks/context must be safe to use from any thread.
    #[no_mangle]
    pub unsafe extern "C" fn native_block_guard_create_vm_policy(callbacks: VmCallbacks)
        -> *const c_void { Arc::into_raw(Arc::new(VmPolicy(callbacks))).cast() }
    /// # Safety
    /// A live acquired VM policy; caller retains its reference. Null rejects without mutation.
    #[no_mangle]
    pub unsafe extern "C" fn native_block_guard_set_vm_policy(policy: *const c_void) -> bool {
        if policy.is_null() { return false; }
        Arc::increment_strong_count(policy.cast::<VmPolicy>());
        let old = std::mem::replace(&mut *VM.lock().unwrap(), Arc::from_raw(policy.cast::<VmPolicy>()));
        drop(old);
        true
    }
    #[no_mangle]
    pub extern "C" fn native_block_guard_set_vm_lax() {
        let old = std::mem::replace(&mut *VM.lock().unwrap(), LAX_VM.clone());
        drop(old);
    }
    /// # Safety
    /// Non-null path is readable for length UTF-16 units for the synchronous callback.
    pub(super) unsafe fn path_operation(path: *const u16, length: usize) -> Failure {
        let policy = VM.lock().unwrap().clone();
        (policy.0.invoke)(policy.0.context, path, length)
    }
}

#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_block_guard_on_thread_operation(operation: Operation) -> Failure {
    policies::thread_operation(operation)
}

/// # Safety
/// Non-null path is readable for length UTF-16 units for the synchronous callback.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_block_guard_on_path_access(path: *const u16, length: usize) -> Failure {
    unsafe { policies::path_operation(path, length) }
}
