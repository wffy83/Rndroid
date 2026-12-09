// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/VirtualRefBasePtr.java
//   Copyright (C) 2014 The Android Open Source Project
// frameworks/base/core/jni/com_android_internal_util_VirtualRefBasePtr.cpp
//   Copyright (C) 2014 The Android Open Source Project

//! Complete com.android.internal.util.VirtualRefBasePtr.java and its two JNI call sites.
//! Holding table: native_ptr / member / one actual VirtualLightRefBase strong reference /
//! explicit release or final Rust handle drop. get returns only a borrowed address: callers
//! retain this wrapper throughout use. Finalize's release/finally Object.finalize becomes
//! RAII; Object.finalize has no platform action. No GC accounting, registry or new thread.
//! Rust exclusive release is the development constraint replacing unsynchronized Java
//! mutation. Native inc/dec/destruction remain in the original libutils C++ owner.
use std::ffi::c_void;
extern "C" {
    fn native_virtual_ref_base_ptr_inc_strong(pointer: usize);
    fn native_virtual_ref_base_ptr_dec_strong(pointer: usize);
}
/// One original intrusive strong reference. Moving this value does not inc/dec or reissue it.
pub struct VirtualRefBasePtr {
    native_ptr: usize,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}
impl VirtualRefBasePtr {
    /// Original constructor: one incStrong, without stealing the source's reference.
    /// # Safety
    /// pointer is non-null and points to a live VirtualLightRefBase subobject (not a
    /// general RefBase). Its owner must permit final release on this wrapper's thread.
    pub unsafe fn new(pointer: *mut c_void) -> Self {
        let value = Self {
            native_ptr: pointer as usize,
            _thread: std::marker::PhantomData,
        };
        native_virtual_ref_base_ptr_inc_strong(value.native_ptr);
        value
    }
    /// Original get; null after release. Keep this wrapper live for every use of the address.
    pub fn get(&self) -> *mut c_void {
        self.native_ptr as *mut c_void
    }
    /// Original idempotent release. The pointer is cleared after decStrong, as in Java.
    pub fn release(&mut self) {
        if self.native_ptr != 0 {
            unsafe {
                native_virtual_ref_base_ptr_dec_strong(self.native_ptr);
            }
            self.native_ptr = 0;
        }
    }
}
impl Drop for VirtualRefBasePtr {
    fn drop(&mut self) {
        self.release();
    }
}
