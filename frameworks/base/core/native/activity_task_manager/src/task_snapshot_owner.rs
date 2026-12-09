// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original TaskSnapshot's APP loan and shared Bitmap argument.
use crate::native_activity_task_manager_framework::task_snapshot::TaskSnapshot;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_task_snapshot_sdk::{Attributes, SnapshotLoan};

/// Reads a typed TaskSnapshot emitted by the system or Shell on a Binder callback.
/// # Safety
/// The Parcel and both result slots stay live through the read.
// API: F:android.window.TaskSnapshot#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_task_snapshot_sdk_read(parcel: *const std::ffi::c_void,
    present: *mut bool, output: *mut SnapshotLoan) -> *mut std::ffi::c_void {
    use native_handler_runtime::CallbackFailure;
    let result = (|| {
        let parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let snapshot = TaskSnapshot::read_nullable(&parcel)?;
        present.write(snapshot.is_some());
        if let Some(snapshot) = snapshot { output.write(loan(&Arc::new(snapshot))); }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
use std::{ffi::c_void, sync::Arc};

// API: M:android.app.IActivityTaskManager#getTaskSnapshot(int,boolean,boolean)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<TaskSnapshot>());
}
// API: M:android.app.IActivityTaskManager#getTaskSnapshot(int,boolean,boolean)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<TaskSnapshot>()));
}

pub(in crate::native_activity_task_manager_framework) fn loan(snapshot: &Arc<TaskSnapshot>) -> SnapshotLoan {
    let edges = |rect: crate::native_rect::Rect| [rect.left, rect.top, rect.right, rect.bottom];
    SnapshotLoan {
        object: unsafe { native_application_abi::SharedReference::from_owned(
            Reference::from_class_parts(Arc::into_raw(snapshot.clone()).cast(), retain, release, REFERENCE_CLASS.identity())) },
        attributes: Attributes {
            id: snapshot.id, orientation: snapshot.orientation, rotation: snapshot.rotation,
            task_size: snapshot.task_size.unwrap_or_default(), has_task_size: snapshot.task_size.is_some(),
            insets: snapshot.content_insets.map_or([0; 4], edges), has_insets: snapshot.content_insets.is_some(),
            letterbox: snapshot.letterbox_insets.map_or([0; 4], edges), has_letterbox: snapshot.letterbox_insets.is_some(),
            reduced_resolution: snapshot.low_resolution, real_snapshot: snapshot.real_snapshot,
            translucent: snapshot.translucent, windowing_mode: snapshot.windowing_mode,
            appearance: snapshot.appearance,
        },
        wrap_bitmap,
    }
}

// API: M:android.graphics.Bitmap#wrapHardwareBuffer(android.hardware.HardwareBuffer,android.graphics.ColorSpace)
unsafe extern "C" fn wrap_bitmap(reference: *const Reference, present: *mut bool,
    output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let object = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !object.has_class(REFERENCE_CLASS.identity()) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "HardwareBuffer input has another TaskSnapshot issuer")));
        }
        let snapshot = &*object.as_ptr().cast::<TaskSnapshot>();
        let bitmap = match &snapshot.buffer {
            Some(buffer) => crate::native_bitmap::Bitmap::wrap_hardware_buffer(buffer, snapshot.color_space_id)?,
            None => None,
        };
        present.write(bitmap.is_some());
        if let Some(bitmap) = bitmap { output.write(bitmap.as_reference()); }
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
