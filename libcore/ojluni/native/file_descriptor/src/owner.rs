/*
 * Copyright (c) 1995, 2011, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */

//! Original FileDescriptor fields/releaseLock. Ownership policy stays in IoUtils, close in Os.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_file_descriptor;

#[cfg(native_framework_libcore)]
use crate::native_file_descriptor_abi;
use native_file_descriptor_abi::Released;
use std::{ffi::c_void, sync::{Arc, Mutex}};
struct Descriptor { fields: Mutex<Released> }
/// object / external hold / same original Descriptor fields and identity / last clone.
/// Releasing this reference does NOT close an OS descriptor; explicit Os/stream
/// ownership remains with its original caller. No shadow fd/owner is cached here.
#[derive(Clone)]
pub struct FileDescriptor(Arc<Descriptor>);
impl std::fmt::Debug for FileDescriptor {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("Descriptor").field(&self.as_raw()).finish()
    }
}
impl FileDescriptor {
    /// Original FileDescriptor construction/setInt$ in this same Core owner.
    pub fn new(descriptor: i32) -> Self {
        Self(Arc::new(Descriptor { fields: Mutex::new(Released { descriptor, owner: 0 }) }))
    }
    /// The original standard descriptor object. The index is 0, 1 or 2.
    pub fn standard(index: u32) -> Self {
        let mut standard = STANDARD.lock().unwrap();
        let standard = standard.get_or_insert_with(|| [0, 1, 2].map(|descriptor|
            Arc::new(Descriptor { fields: Mutex::new(Released { descriptor, owner: 0 }) })));
        Self(standard[index as usize].clone())
    }
    /// Borrows this actual object, not its integer fd number.
    pub fn as_raw(&self) -> *const c_void { Arc::as_ptr(&self.0).cast() }
    /// Transfers one retained reference at an SDK or native language boundary.
    pub(crate) fn into_owned_raw(self) -> *const c_void { Arc::into_raw(self.0).cast() }
    /// Original getInt$ reads the same live field.
    pub fn get_int(&self) -> i32 { self.0.fields.lock().unwrap().descriptor }
    /// Original setInt$ updates only the descriptor, never its owner tag.
    pub fn set_int(&self, value: i32) { self.0.fields.lock().unwrap().descriptor = value; }
    /// Snapshots the same descriptor before invoking the original JVM_Sync bridge.
    #[cfg(target_os = "android")]
    pub(crate) fn sync(&self) -> bool { unsafe { JVM_Sync(self.get_int()) != -1 } }

    /// Reads the original owner tag while retaining the same descriptor metadata.
    pub fn owner_id(&self) -> u64 { self.0.fields.lock().unwrap().owner }

    #[cfg(native_framework_libcore)]
    pub(crate) fn set_owner_id(&self, owner: u64) { self.0.fields.lock().unwrap().owner = owner; }

    /// FileDescriptor.release$: one caller receives the old pair, other callers see (-1, 0).
    #[cfg(native_framework_libcore)]
    pub(crate) fn release(&self) -> Released {
        release_fields(&self.0)
    }

    /// Consumes the original retained descriptor metadata issued by IoBridge's open operation.
    #[cfg(native_framework_libcore)]
    pub(crate) unsafe fn from_owned_raw(object: *const c_void) -> Self {
        Self(unsafe { Arc::from_raw(object.cast::<Descriptor>()) })
    }
    /// Original reference identity while both same objects are retained.
    pub fn same_object(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
    /// Linux.close clears the descriptor while leaving its owner tag in the original fields.
    #[cfg(native_framework_libcore)]
    pub(crate) fn invalidate_for_close(&self) -> Released {
        let mut fields = self.0.fields.lock().unwrap();
        let descriptor = fields.descriptor;
        fields.descriptor = -1;
        Released { descriptor, owner: fields.owner }
    }
    /// # Safety
    /// object is a borrowed original FileDescriptor ABI reference through return.
    pub unsafe fn from_borrowed_raw(object: *const c_void) -> Self {
        Arc::increment_strong_count(object.cast::<Descriptor>());
        Self(Arc::from_raw(object.cast::<Descriptor>()))
    }
}

fn release_fields(descriptor: &Descriptor) -> Released {
    let mut fields = descriptor.fields.lock().unwrap();
    std::mem::replace(&mut *fields, Released { descriptor: -1, owner: 0 })
}

/// # Safety
/// A live FileDescriptor issued by this owner is retained throughout the call.
#[cfg(native_framework_libcore)]
pub(crate) unsafe fn release_raw(object: *const c_void) -> Released {
    release_fields(unsafe { &*object.cast::<Descriptor>() })
}

static STANDARD: Mutex<Option<[Arc<Descriptor>; 3]>> = Mutex::new(None);
extern "C" { fn JVM_Sync(fd: i32) -> i32; }
/// # Safety
/// Borrows a live FileDescriptor object. Snapshot its descriptor exactly as original JNI,
/// then release the field lock before sync. Close/sync are not serialized by a new lock.
unsafe fn sync_descriptor(object: *const c_void) -> bool {
    JVM_Sync(native_file_descriptor_get(object)) != -1
}
#[cfg(not(target_os = "android"))]
#[no_mangle]
pub unsafe extern "C" fn native_file_descriptor_sync(object: *const c_void) -> bool {
    sync_descriptor(object)
}
/// Original FileDescriptor.in/out/err constants; returns an owned reference to their shared
/// identity, not a fresh wrapper for the same fd number. index must be 0, 1 or 2.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_file_descriptor_standard_acquire(index: u32) -> *const c_void {
    Arc::into_raw(FileDescriptor::standard(index).0).cast()
}

#[no_mangle]
pub extern "C" fn native_file_descriptor_create(descriptor: i32) -> *const c_void {
    FileDescriptor::new(descriptor).into_owned_raw()
}
/// # Safety
/// object is a borrowed live FileDescriptor ABI reference.
#[no_mangle]
pub unsafe extern "C" fn native_file_descriptor_retain(object: *const c_void) {
    Arc::increment_strong_count(object as *const Descriptor);
}
/// # Safety
/// Consumes one owned reference. This does not close its OS descriptor, as in the original class.
#[no_mangle]
pub unsafe extern "C" fn native_file_descriptor_release_reference(object: *const c_void) {
    drop(Arc::from_raw(object as *const Descriptor));
}
/// # Safety
/// object is a borrowed live FileDescriptor ABI reference.
#[no_mangle]
pub unsafe extern "C" fn native_file_descriptor_get(object: *const c_void) -> i32 {
    (*(object as *const Descriptor)).fields.lock().unwrap().descriptor
}
/// # Safety
/// object is a borrowed live FileDescriptor ABI reference.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_file_descriptor_owner(object: *const c_void) -> u64 {
    (*(object as *const Descriptor)).fields.lock().unwrap().owner
}
/// # Safety
/// object is borrowed. IoUtils must perform its original already-owned check and OS exchange;
/// this setter is only the original field assignment, not an ownership-policy authority.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_file_descriptor_set_owner(object: *const c_void, owner: u64) {
    (*(object as *const Descriptor)).fields.lock().unwrap().owner = owner;
}
/// # Safety
/// object is borrowed and output is writable, distinct from its storage. One caller receives
/// the original pair; concurrent/later calls receive (-1, 0). Caller owns subsequent signal/close.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_file_descriptor_take(object: *const c_void, output: *mut Released) {
    *output = release_fields(&*object.cast::<Descriptor>());
}

/// Retains the original descriptor's public sync capability for a same-core-oj getFD producer.
/// # Safety
/// object is a borrowed original descriptor reference; no raw OS descriptor is adopted.
#[cfg(target_os = "android")]
pub(crate) unsafe fn sdk_reference(object: *const c_void) -> native_file_descriptor_sdk::Reference {
    native_file_descriptor_retain(object);
    native_file_descriptor_sdk::Reference::from_owned_parts(object,
        native_file_descriptor_retain, native_file_descriptor_release_reference, sdk_sync)
}
// API: M:java.io.FileDescriptor#sync()
#[cfg(target_os = "android")]
unsafe extern "C" fn sdk_sync(object: *const c_void) -> bool {
    sync_descriptor(object)
}
