// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/HidlMemory.java
//   Copyright (C) 2019 The Android Open Source Project

//! android.os.HidlMemory: name, size and the original NativeHandle resource responsibility.
//! Java/JNI conversion and its native-context cache retire with the VM. Actual
//! hardware::hidl_memory objects and HAL transport remain in the original libhidlbase owner.
#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_core_oj::native_system_sdk as native_system;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use crate::native_os_primitives::native_handle::NativeHandle;
use native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_handler_runtime::CallbackFailure;
use crate::native_os_primitives::ThreadPolicyScope;
use std::sync::{Arc, Mutex};

type Result<T> = std::result::Result<T, CallbackFailure>;
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// name / member / immutable nullable UTF-16 data / last HidlMemory holder.
/// handle / member / same NativeHandle and its close duty / successful close or releaseHandle.
///
/// Last-owner Drop replaces GC finalizer scheduling in the actual releasing thread;
/// explicit close and releaseHandle retain their original ownership and failure order.
/// Escaping handle references preserve the same allocation, but do not cancel this
/// owner's close duty. The JNI-only native-context cache and Java subclass/finalizer
/// resurrection protocol have no Native consumers and are retired.
pub struct HidlMemory {
    name: Option<SharedUtf16>,
    size: i64,
    handle: Mutex<Option<Arc<NativeHandle>>>,
}
impl HidlMemory {
    /// Original constructor. @NonNull/@IntRange add no runtime validation.
    pub fn new(name: Option<SharedUtf16>, size: i64, handle: Option<Arc<NativeHandle>>) -> Self {
        Self {
            name,
            size,
            handle: Mutex::new(handle),
        }
    }
    /// Original dup copies the same name and duplicates only the current handle.
    pub fn dup(&self) -> Result<Arc<Self>> {
        let name = self.name();
        let size = self.size;
        let handle = self.handle();
        let duplicated = if handle.is_some() {
            // Original conditional and call reread the actual field.
            Some(
                self.handle()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .dup()?,
            )
        } else {
            None
        };
        Ok(Arc::new(Self::new(name, size, duplicated)))
    }
    /// Original close assigns null only after successful NativeHandle.close.
    pub fn close(&self) -> Result<()> {
        if self.handle().is_some() {
            self.handle()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .close()?;
            let old = lock(&self.handle).take();
            drop(old);
        }
        Ok(())
    }
    /// Original releaseHandle returns the same object and detaches the member hold.
    pub fn release_handle(&self) -> Option<Arc<NativeHandle>> {
        lock(&self.handle).take()
    }
    /// Original getName returns the same UTF-16 data, including an annotated null.
    pub fn name(&self) -> Option<SharedUtf16> {
        self.name.clone()
    }
    /// Original getSize returns the signed field without range validation.
    pub fn size(&self) -> i64 {
        self.size
    }
    /// Original getHandle returns the same member object.
    pub fn handle(&self) -> Option<Arc<NativeHandle>> {
        lock(&self.handle).clone()
    }
}
impl Drop for HidlMemory {
    fn drop(&mut self) {
        // FinalizerDaemon originally starts with Core's LAX policy. The same
        // owner now closes on last release without creating a finalizer thread.
        // NativeHandle.close makes no Binder RPC, so preserve the caller identity.
        let _policy = ThreadPolicyScope::lax();
        if let Err(error) = self.close() {
            // Original finalize wraps IOException, then FinalizerDaemon catches
            // and synchronously reports the original failure. Other categories
            // remain unchanged; no native-context finally action remains.
            let error = if native_throwable_sdk::has_catch_membership(
                &error,
                native_throwable_sdk::CatchMembership::IOException,
            ) {
                native_throwable_sdk::runtime_exception_declared_cause(
                    "java.lang.RuntimeException",
                    &error,
                )
            } else {
                error
            };
            let readout = native_throwable_sdk::borrowed_readout(&error)
                .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
            drop(unsafe {
                native_system::log_error_with_exception(
                    &"Uncaught exception thrown by finalizer"
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                    readout,
                )
            });
        }
    }
}
