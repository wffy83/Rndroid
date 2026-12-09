// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/NativeHandle.java
//   Copyright (C) 2018 The Android Open Source Project

//! android.os.NativeHandle: real descriptor ownership and opaque integer data.
//! Java/JNI object conversion, reflective getters and object-array allocation retire with the VM.
//! Native native_handle_t allocation/duplication remains in the original libcutils owner.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_libart::native_block_guard_os as os;
use native_core_oj::native_file_descriptor::FileDescriptor;
use native_handler_runtime::CallbackFailure;
use crate::native_map_collections::{ObjectArray, TypedArray};
use std::sync::{Arc, Mutex};

type Result<T> = std::result::Result<T, CallbackFailure>;
/// The same fixed FileDescriptor[] allocation, including nullable slots.
pub type DescriptorArray = ObjectArray<FileDescriptor>;

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn null_message(message: &str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}
fn null_array_length() -> CallbackFailure {
    null_message("Attempt to get length of null array")
}
fn null_array_read() -> CallbackFailure {
    null_message("Attempt to read from null array")
}
fn null_fd_clone() -> CallbackFailure {
    null_message("Attempt to invoke virtual method 'java.lang.Object java.io.FileDescriptor[].clone()' on a null object reference")
}
fn null_int_clone() -> CallbackFailure {
    null_message("Attempt to invoke virtual method 'java.lang.Object int[].clone()' on a null object reference")
}
fn oom() -> CallbackFailure {
    native_throwable_sdk::out_of_memory_failure()
}
fn illegal(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}
fn bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
fn negative(length: i32) -> CallbackFailure {
    native_throwable_sdk::negative_array_size_message(Some(
        &length.to_string().encode_utf16().collect::<Vec<_>>(),
    ))
}

/// cells / external hold / same fixed original int[] / last array holder.
/// No API exposes the Box itself, so an alias cannot resize a Java array.
#[derive(Clone)]
pub struct IntArray {
    cells: Arc<Mutex<Box<[i32]>>>,
}
impl IntArray {
    /// Original new int[length], initialized to zero.
    pub fn new(length: i32) -> Result<Self> {
        if length < 0 {
            return Err(negative(length));
        }
        let mut cells = Vec::new();
        cells
            .try_reserve_exact(length as usize)
            .map_err(|_| oom())?;
        cells.resize(length as usize, 0);
        Ok(Self {
            cells: Arc::new(Mutex::new(cells.into_boxed_slice())),
        })
    }
    /// Original initialized array construction.
    pub fn from_values(values: &[i32]) -> Result<Self> {
        let result = Self::new(i32::try_from(values.len()).map_err(|_| oom())?)?;
        lock(&result.cells).copy_from_slice(values);
        Ok(result)
    }
    /// Original immutable array length.
    pub fn len(&self) -> i32 {
        lock(&self.cells).len() as i32
    }
    /// Reads one live primitive slot.
    pub fn get(&self, index: i32) -> Result<i32> {
        let cells = lock(&self.cells);
        cells
            .get(index as usize)
            .copied()
            .ok_or_else(|| bounds(cells.len(), index))
    }
    /// Replaces one slot in this same array.
    pub fn set(&self, index: i32, value: i32) -> Result<()> {
        let mut cells = lock(&self.cells);
        let length = cells.len();
        *cells
            .get_mut(index as usize)
            .ok_or_else(|| bounds(length, index))? = value;
        Ok(())
    }
    /// Actual array identity, not equality of its contents.
    pub fn same_array(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.cells, &other.cells)
    }
    fn copy(&self) -> Result<Self> {
        let result = Self::new(self.len())?;
        // The result is fresh and cannot alias this array; copying primitive
        // slots invokes no callback and requires no second temporary buffer.
        lock(&result.cells).copy_from_slice(&lock(&self.cells));
        Ok(result)
    }
}

struct Fields {
    own: bool,
    fds: Option<DescriptorArray>,
    ints: Option<IntArray>,
}
/// fds / member / original cloned fixed array, same FD objects / successful close or last handle.
/// ints / member / original cloned fixed primitive array / successful close or last handle.
/// Escaping arrays independently retain their original allocations after close.
///
/// NativeHandle has NO Java finalizer: successful own=true values still require
/// explicit close. Dropping a FileDescriptor reference never closes the OS fd.
/// HidlMemory's separate finalizer is responsible for its member handle.
/// Short field loans add memory safety, not a monitor around Os/policy calls;
/// concurrent changes remain live and no lock spans an external operation.
pub struct NativeHandle {
    fields: Mutex<Fields>,
}
impl NativeHandle {
    /// Original default constructor (empty, non-owning).
    pub fn new() -> Result<Arc<Self>> {
        let fds = DescriptorArray::new(0)?;
        let ints = IntArray::new(0)?;
        Self::from_arrays(Some(&fds), Some(&ints), false)
    }
    /// Original single-FD constructor. The nonnull annotation performs no validation.
    pub fn from_descriptor(descriptor: Option<FileDescriptor>, own: bool) -> Result<Arc<Self>> {
        let fds = DescriptorArray::new(1)?;
        fds.store(0, descriptor)?;
        let ints = IntArray::new(0)?;
        Self::from_arrays(Some(&fds), Some(&ints), own)
    }
    /// Original constructor clones fds before dereferencing/cloning ints.
    pub fn from_arrays(
        fds: Option<&DescriptorArray>,
        ints: Option<&IntArray>,
        own: bool,
    ) -> Result<Arc<Self>> {
        let fds = fds.ok_or_else(null_fd_clone)?;
        let copied = DescriptorArray::new(fds.len())?;
        for i in 0..fds.len() {
            copied.store(i, fds.get(i)?)?;
        }
        let ints = ints.ok_or_else(null_int_clone)?.copy()?;
        Ok(Arc::new(Self {
            fields: Mutex::new(Fields {
                own,
                fds: Some(copied),
                ints: Some(ints),
            }),
        }))
    }
    fn check_open(&self) -> Result<()> {
        if lock(&self.fields).fds.is_none() {
            return Err(illegal("NativeHandle is invalidated after close."));
        }
        Ok(())
    }
    fn fds(&self, dereference: fn() -> CallbackFailure) -> Result<DescriptorArray> {
        let value = lock(&self.fields).fds.clone();
        value.ok_or_else(dereference)
    }
    fn ints(&self, dereference: fn() -> CallbackFailure) -> Result<IntArray> {
        let value = lock(&self.fields).ints.clone();
        value.ok_or_else(dereference)
    }
    /// Original shape predicate after its explicit checkOpen.
    pub fn has_single_file_descriptor(&self) -> Result<bool> {
        self.check_open()?;
        Ok(self.fds(null_array_length)?.len() == 1 && self.ints(null_array_length)?.len() == 0)
    }
    /// Original F_DUPFD_CLOEXEC loop. Each new FD object precedes fcntl.
    ///
    /// Local resource convergence: the original Java implementation leaks
    /// earlier duplicate OS fds if a later iteration/constructor fails. Only
    /// these unescaped temporaries are closed by the guard below. Successful
    /// results retain the original explicit-close responsibility.
    pub fn dup(&self) -> Result<Arc<Self>> {
        // No checkOpen here: dup after close originally dereferences null.
        let copied = DescriptorArray::new(self.fds(null_array_length)?.len())?;
        let mut temporary = DupPrefix {
            fds: copied.clone(),
            committed: false,
        };
        let mut i = 0;
        while i < self.fds(null_array_length)?.len() {
            let descriptor = FileDescriptor::new(-1);
            let original = self.fds(null_array_read)?.get(i)?;
            let value = unsafe {
                os::fcntl_int_descriptor(
                    original
                        .as_ref()
                        .map_or(std::ptr::null(), FileDescriptor::as_raw),
                    libc::F_DUPFD_CLOEXEC,
                    0,
                )
            }
            .map_err(io_failure)?;
            use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
            let current = unsafe { OwnedFd::from_raw_fd(value) };
            descriptor.set_int(current.as_raw_fd());
            copied.store(i, Some(descriptor))?;
            // The array-prefix guard now owns failed-construction cleanup.
            let _ = current.into_raw_fd();
            i += 1;
        }
        let ints = lock(&self.fields).ints.clone();
        let result = Self::from_arrays(Some(&copied), ints.as_ref(), true)?;
        temporary.committed = true;
        Ok(result)
    }
    /// Original close: only ErrnoException is rethrown as IOException; an
    /// external policy failure keeps its original object/category. Failed
    /// closure leaves own/arrays intact and preserves earlier invalidated FDs.
    pub fn close(&self) -> Result<()> {
        self.check_open()?;
        if lock(&self.fields).own {
            let fds = self.fds(null_array_length)?;
            for i in 0..fds.len() {
                let descriptor = fds.get(i)?;
                os::close_descriptor(descriptor.as_ref())
                    .map_err(io_failure)?;
            }
            lock(&self.fields).own = false;
        }
        let (fds, ints) = {
            let mut fields = lock(&self.fields);
            (fields.fds.take(), fields.ints.take())
        };
        drop((fds, ints));
        Ok(())
    }
    /// Returns the SAME lone FD object (including an originally stored null).
    pub fn file_descriptor(&self) -> Result<Option<FileDescriptor>> {
        self.check_open()?;
        if !self.has_single_file_descriptor()? {
            return Err(illegal("NativeHandle is not single file descriptor. Contents must be retreived through getFileDescriptors and getInts."));
        }
        self.fds(null_array_read)?.get(0)
    }
    /// Returns the same mutable FileDescriptor[] allocation, never a snapshot.
    pub fn file_descriptors(&self) -> Result<DescriptorArray> {
        // Select the same original checkOpen/read pair under one short field
        // loan; no data loan or synchronization spans a caller operation.
        let value = lock(&self.fields).fds.clone();
        value.ok_or_else(|| illegal("NativeHandle is invalidated after close."))
    }
    /// Returns the same mutable int[] allocation.
    pub fn int_values(&self) -> Result<IntArray> {
        let fields = lock(&self.fields);
        if fields.fds.is_none() {
            drop(fields);
            return Err(illegal("NativeHandle is invalidated after close."));
        }
        Ok(fields
            .ints
            .clone()
            .expect("Native fds/ints are invalidated together"))
    }
}

pub(super) fn io_failure(error: os::DescriptorIoFailure) -> CallbackFailure {
    let original = error
        .rethrow_as_io()
        .unwrap_or_else(|| error.into_original());
    original_failure(original)
}
fn original_failure(original: native_block_guard_abi::Failure) -> CallbackFailure {
    use native_throwable_print_abi::BorrowedException;
    let readout = unsafe {
        original
            .readout
            .cast::<BorrowedException>()
            .as_ref()
            .copied()
    }
    .unwrap_or(BorrowedException::UNAVAILABLE);
    unsafe {
        CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload: original.payload,
                destroy: original.destroy,
                describe: original.describe,
            },
            thread_death: readout.operations.thread_death,
            print_stack: None,
            readout,
        })
    }
}
/// fds / temporary member / only not-yet-published dup prefix / commit or failed construction.
struct DupPrefix {
    fds: DescriptorArray,
    committed: bool,
}
impl Drop for DupPrefix {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        for i in 0..self.fds.len() {
            if let Ok(Some(descriptor)) = self.fds.get(i) {
                // Unescaped duplicates have never been assigned an owner tag
                // or exposed to another component. Rust's temporary owned-fd
                // cleanup must not invoke an additional caller Network policy
                // which could fail and leak this prefix. This is NOT Os.close.
                use std::os::fd::{FromRawFd, OwnedFd};
                let raw = descriptor.get_int();
                descriptor.set_int(-1);
                if raw >= 0 {
                    drop(unsafe { OwnedFd::from_raw_fd(raw) });
                }
            }
        }
    }
}
