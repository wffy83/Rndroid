// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TaskSnapshot and the original IActivityTaskManager client from the shared Framework.
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_task_snapshot_sdk;

use native_application_abi::Reference;
use native_binder_failure_sdk::BinderTransactionFailure;
use native_bitmap_client::Bitmap;
use native_handler_runtime::CallbackFailure;
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
use std::{ffi::c_void, mem::MaybeUninit};

/// Immutable fields from a single original TaskSnapshot, in unscaled task coordinates.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Attributes {
    /// Original getId.
    pub id: i64,
    /// Original getOrientation.
    pub orientation: i32,
    /// Original getRotation.
    pub rotation: i32,
    /// Original task width and height, if present.
    pub task_size: [i32; 2],
    /// Original nullable task size projection.
    pub has_task_size: bool,
    /// Original content insets in left/top/right/bottom order.
    pub insets: [i32; 4],
    /// Original nullable content insets projection.
    pub has_insets: bool,
    /// Original letterbox insets in left/top/right/bottom order.
    pub letterbox: [i32; 4],
    /// Original nullable letterbox insets projection.
    pub has_letterbox: bool,
    /// Original isLowResolution.
    pub reduced_resolution: bool,
    /// Original isRealSnapshot.
    pub real_snapshot: bool,
    /// Original isTranslucent.
    pub translucent: bool,
    /// Original getWindowingMode.
    pub windowing_mode: i32,
    /// Original getAppearance.
    pub appearance: i32,
}

/// Owned/borrowed ABI projection retaining the same TaskSnapshot allocation.
#[repr(C)]
#[derive(Clone)]
pub struct SnapshotLoan {
    /// Retains the TaskSnapshot and its nullable original HardwareBuffer.
    pub object: native_application_abi::SharedReference,
    /// Immutable fields from that allocation.
    pub attributes: Attributes,
    /// Bitmap.wrapHardwareBuffer using this snapshot's actual HardwareBuffer and ColorSpace.
    pub wrap_bitmap: unsafe extern "C" fn(*const Reference, *mut bool, *mut Reference) -> *mut c_void,
}

/// Owned reference to the snapshot from the original synchronous or listener reply.
#[derive(Clone)]
pub struct TaskSnapshot(SnapshotLoan);
impl TaskSnapshot {
    /// Reads a nullable original TaskSnapshot and the actual received HardwareBuffer.
    pub fn read_typed(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, CallbackFailure> {
        extern "C" {
            fn native_task_snapshot_sdk_read(parcel: *const c_void, present: *mut bool,
                output: *mut SnapshotLoan) -> *mut c_void;
        }
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_task_snapshot_sdk_read(parcel.as_native().cast(),
            &mut present, output.as_mut_ptr()) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(present.then(|| Self(unsafe { output.assume_init() })))
    }
    /// Borrows the original loan and retains precisely that same snapshot.
    pub fn retained(loan: &SnapshotLoan) -> Self { Self(loan.clone()) }

    /// Read immutable attributes, retaining the exact parent allocation through the read.
    pub fn attributes(&self) -> Attributes { self.0.attributes }

    /// Stable original object identity for a retained Handler message argument.
    pub fn identity(&self) -> u64 { self.0.object.as_ptr() as usize as u64 }

    /// Creates the original immutable Bitmap over the existing GraphicBuffer.
    /// The snapshot keeps its HardwareBuffer until its final owner/loan is dropped.
    pub fn wrap_hardware_bitmap(&self) -> Result<Option<Bitmap>, CallbackFailure> {
        let mut present = false;
        let mut bitmap = MaybeUninit::uninit();
        let failure = unsafe { (self.0.wrap_bitmap)(self.0.object.as_reference(), &mut present, bitmap.as_mut_ptr()) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(present.then(|| unsafe { Bitmap::from_owned_reference(bitmap.assume_init()) }))
    }
}

/// Same ATMS Singleton and Binder identity used by ActivityManagerWrapper.
pub fn get_task_snapshot(task_id: i32, low_resolution: bool, take_if_needed: bool)
    -> Result<Option<TaskSnapshot>, BinderTransactionFailure> {
    extern "C" {
        fn native_activity_task_manager_sdk_get_task_snapshot(task_id: i32, low_resolution: bool,
            take_if_needed: bool, present: *mut bool, output: *mut SnapshotLoan,
            remote_exception: *mut bool) -> *mut c_void;
    }
    let mut present = false;
    let mut output = MaybeUninit::uninit();
    let mut remote_exception = false;
    let failure = unsafe { native_activity_task_manager_sdk_get_task_snapshot(task_id, low_resolution,
        take_if_needed, &mut present, output.as_mut_ptr(), &mut remote_exception) };
    if !failure.is_null() {
        return Err(BinderTransactionFailure { remote_exception,
            failure: unsafe { CallbackFailure::from_owned_handle(failure) } });
    }
    Ok(present.then(|| TaskSnapshot(unsafe { output.assume_init() })))
}
