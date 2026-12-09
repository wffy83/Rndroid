// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! AndroidBlockGuardPolicy / VM_ANDROID_POLICY callbacks, owned by StrictMode.
use super::*;
use native_block_guard_abi as abi;
use std::sync::atomic::AtomicI32;
#[cfg(not(native_framework_libcore))]
use once_cell::sync::Lazy;
#[cfg(native_framework_libcore)]
use crate::native_block_guard;

#[cfg(native_framework_libcore)]
pub(crate) struct AndroidThreadPolicy {
    mask: AtomicI32,
}

#[cfg(native_framework_libcore)]
impl AndroidThreadPolicy {
    pub(crate) fn on_operation(&self, operation: abi::Operation) -> abi::Failure {
        thread_operation(self.mask.load(Ordering::Relaxed), operation)
    }
}

#[cfg(native_framework_libcore)]
thread_local! {
    // Original THREAD_ANDROID_POLICY retains the last non-LAX mask.
    static ANDROID_POLICY: RefCell<Option<Arc<AndroidThreadPolicy>>> = const { RefCell::new(None) };
}

#[cfg(native_framework_libcore)]
pub(super) fn active_android_mask() -> i32 {
    native_block_guard::current_thread_policy()
        .map_or(0, |policy| policy.mask.load(Ordering::Relaxed))
}

#[cfg(native_framework_libcore)]
pub(super) fn sync_thread(mask: i32) {
    if mask == 0 {
        native_block_guard::set_thread_policy(None);
        return;
    }
    if let Some(policy) = native_block_guard::current_thread_policy() {
        policy.mask.store(mask, Ordering::Relaxed);
        return;
    }

    let policy = ANDROID_POLICY.with(|slot| {
        slot.borrow_mut().get_or_insert_with(|| Arc::new(AndroidThreadPolicy {
            mask: AtomicI32::new(0),
        })).clone()
    });
    native_block_guard::set_thread_policy(Some(policy.clone()));
    policy.mask.store(mask, Ordering::Relaxed);
}

#[cfg(not(native_framework_libcore))]
static ANDROID_POLICY_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

#[cfg(not(native_framework_libcore))]
struct AndroidPolicy {
    handle: *const c_void,
    mask: *const AtomicI32,
}
#[cfg(not(native_framework_libcore))]
impl Drop for AndroidPolicy {
    fn drop(&mut self) { unsafe { abi::native_block_guard_release_thread_policy(self.handle) } }
}
#[cfg(not(native_framework_libcore))]
thread_local! {
    // Original THREAD_ANDROID_POLICY survives temporary replacement with LAX_POLICY.
    static ANDROID_POLICY: RefCell<Option<AndroidPolicy>> = RefCell::new(None);
}
#[cfg(not(native_framework_libcore))]
fn new_android_policy() -> AndroidPolicy {
        let mask = Box::into_raw(Box::new(AtomicI32::new(0)));
        let handle = unsafe { abi::native_block_guard_create_thread_policy(abi::ThreadCallbacks {
            class: std::ptr::from_ref(&ANDROID_POLICY_CLASS).cast(),
            context: mask.cast(), invoke: on_operation, release: release_mask,
        }) };
        AndroidPolicy { handle, mask }
}

#[cfg(not(native_framework_libcore))]
pub(super) fn active_android_mask() -> i32 {
    let current = unsafe { abi::native_block_guard_get_thread_policy() };
    let context = unsafe { active_android_policy_context(current) };
    let mask = if context.is_null() { 0 } else { unsafe { get_mask(context) } };
    unsafe { abi::native_block_guard_release_thread_policy(current) };
    mask
}

// The acquired current policy keeps its context alive until release.
#[cfg(not(native_framework_libcore))]
unsafe fn active_android_policy_context(policy: *const c_void) -> *mut c_void {
    unsafe { abi::native_block_guard_thread_policy_context(policy, std::ptr::from_ref(&ANDROID_POLICY_CLASS).cast()) }
}

#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn release_mask(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<AtomicI32>()));
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn get_mask(context: *mut c_void) -> i32 {
    (*context.cast::<AtomicI32>()).load(Ordering::Relaxed)
}
struct PolicyFailure<T> {
    error: T,
    readout: native_throwable_print_abi::BorrowedException,
}
unsafe extern "C" fn destroy_failure<T>(payload: *mut c_void) {
    drop(Box::from_raw(payload.cast::<PolicyFailure<T>>()));
}
unsafe extern "C" fn describe_failure<T: fmt::Display>(payload: *const c_void,
    context: *mut c_void, text: abi::Text) {
    let original = &*payload.cast::<PolicyFailure<T>>();
    if let Some(describe) = original.readout.operations.describe {
        describe(original.readout.context, context, text);
    } else {
        let message = original.error.to_string();
        text(context, message.as_ptr(), message.len());
    }
}
fn outcome<T: fmt::Display + Send + Sync>(result: Result<(), T>, classify: fn(&T) -> u8,
    readout: fn(&T) -> native_throwable_print_abi::BorrowedException) -> abi::Failure {
    match result {
        Ok(()) => abi::Failure::success(),
        Err(error) => {
            let runtime_exception = classify(&error);
            let readout = readout(&error);
            let failure = Box::new(PolicyFailure { error, readout });
            // Borrow the existing metadata at its stable payload address. Its context still
            // refers to the original Throwable, not this wrapper; destroy releases both.
            let readout = if failure.readout.context.is_null() { std::ptr::null() } else {
                (&failure.readout as *const native_throwable_print_abi::BorrowedException).cast()
            };
            abi::Failure { runtime_exception, readout,
                payload: Box::into_raw(failure).cast(),
                destroy: Some(destroy_failure::<T>), describe: Some(describe_failure::<T>) }
        }
    }
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn on_operation(context: *mut c_void, operation: abi::Operation) -> abi::Failure {
    thread_operation(get_mask(context), operation)
}

fn thread_operation(mask: i32, operation: abi::Operation) -> abi::Failure {
    let (bit, kind, network) = match operation {
        abi::Operation::Read => (DETECT_THREAD_DISK_READ, NativeStrictModeViolationKind::DiskRead, false),
        abi::Operation::Write => (DETECT_THREAD_DISK_WRITE, NativeStrictModeViolationKind::DiskWrite, false),
        abi::Operation::Network => (DETECT_THREAD_NETWORK, NativeStrictModeViolationKind::Network, true),
        abi::Operation::UnbufferedIo => (DETECT_THREAD_UNBUFFERED_IO, NativeStrictModeViolationKind::UnbufferedIo, false),
        abi::Operation::ExplicitGc => (DETECT_THREAD_EXPLICIT_GC, NativeStrictModeViolationKind::ExplicitGc, false),
    };
    outcome(note_violation_for_mask(mask, bit, kind, network), thread_failure_class,
        exception::thread_readout)
}

#[cfg(not(native_framework_libcore))]
pub(super) fn sync_thread(mask: i32) {
    if mask == 0 {
        unsafe { abi::native_block_guard_set_thread_lax() };
    } else {
        let current = unsafe { abi::native_block_guard_get_thread_policy() };
        let context = unsafe { active_android_policy_context(current) };
        if !context.is_null() {
            unsafe {
                (*context.cast::<AtomicI32>()).store(mask, Ordering::Relaxed);
                abi::native_block_guard_release_thread_policy(current);
            }
            return;
        }
        unsafe { abi::native_block_guard_release_thread_policy(current) };
        let (handle, policy_mask) = ANDROID_POLICY.with(|slot| {
            let mut slot = slot.borrow_mut();
            let policy = slot.get_or_insert_with(new_android_policy);
            (policy.handle, policy.mask)
        });
        // Preserve the same per-thread Android policy object and its last non-LAX mask.
        // BlockGuard may release a displaced callback context; don't hold the RefCell borrow.
        unsafe {
            assert!(abi::native_block_guard_set_thread_policy(handle));
            (*policy_mask).store(mask, Ordering::Relaxed);
        }
    }
}

#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn release_vm(_: *mut c_void) {}

#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn on_path(_: *mut c_void, path: *const u16, length: usize) -> abi::Failure {
    if path.is_null() { return abi::Failure::success(); }
    vm_path_access(std::slice::from_raw_parts(path, length))
}

pub(crate) fn vm_path_access(path: &[u16]) -> abi::Failure {
    // Preserve the original UTF-16 path projection for Native filesystem consumers.
    let path = String::from_utf16_lossy(path);
    outcome(NativeStrictMode::note_path_access(&path), vm_failure_class, vm_readout)
}

fn status_failure_class(status: &binder::Status) -> u8 {
    // Use the original producer's Throwable readout, never the Parcel exception code.
    status.local_exception().and_then(|value| unsafe {
        value.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref()
    }).map_or(0, |readout| if readout.runtime_exception { 1 } else { 2 })
}
fn thread_failure_class(error: &NativeStrictModeError) -> u8 {
    match error {
        // StrictMode.java throws NetworkOnMainThreadException or RuntimeException here;
        // Handler construction without a Looper also throws RuntimeException.
        NativeStrictModeError::NetworkOnMainThread | NativeStrictModeError::ViolationDeath(_, _)
            | NativeStrictModeError::CurrentThreadLooperMissing => 1,
        NativeStrictModeError::ActivityManagerReport(status) => status_failure_class(status),
        // Native-only/incomplete diagnostic carriers have no proven Java membership yet.
        _ => 0,
    }
}
fn vm_readout(error: &NativeStrictModeVmError) -> native_throwable_print_abi::BorrowedException {
    match error {
        NativeStrictModeVmError::Diagnostic(error) => exception::thread_readout(error),
        NativeStrictModeVmError::ActivityManagerRegistration(status)
            | NativeStrictModeVmError::StorageQuery(status)
            | NativeStrictModeVmError::NetworkPolicy(status) => exception::status_readout(status),
        _ => native_throwable_print_abi::BorrowedException::UNAVAILABLE,
    }
}
fn vm_failure_class(error: &NativeStrictModeVmError) -> u8 {
    match error {
        NativeStrictModeVmError::FileUriExposureDeath(_) => 1,
        NativeStrictModeVmError::Diagnostic(error) => thread_failure_class(error),
        NativeStrictModeVmError::ActivityManagerRegistration(status)
            | NativeStrictModeVmError::StorageQuery(status)
            | NativeStrictModeVmError::NetworkPolicy(status) => status_failure_class(status),
        _ => 0,
    }
}
// Original VM_ANDROID_POLICY is a process-lifetime singleton, even when not currently installed.
#[cfg(not(native_framework_libcore))]
static VM_ANDROID_POLICY: Lazy<usize> = Lazy::new(|| unsafe {
    abi::native_block_guard_create_vm_policy(abi::VmCallbacks {
        context: std::ptr::null_mut(), invoke: on_path, release: release_vm,
    }) as usize
});
#[cfg(not(native_framework_libcore))]
pub(super) fn sync_vm(mask: i32) {
    unsafe {
        if mask & DETECT_VM_CREDENTIAL_PROTECTED_WHILE_LOCKED == 0 {
            abi::native_block_guard_set_vm_lax();
        } else {
            assert!(abi::native_block_guard_set_vm_policy(*VM_ANDROID_POLICY as *const c_void));
        }
    }
}

#[cfg(native_framework_libcore)]
pub(super) fn sync_vm(mask: i32) {
    let policy = if mask & DETECT_VM_CREDENTIAL_PROTECTED_WHILE_LOCKED == 0 {
        native_block_guard::VmPolicy::Lax
    } else {
        native_block_guard::VmPolicy::Android
    };
    native_block_guard::set_vm_policy(policy);
}
