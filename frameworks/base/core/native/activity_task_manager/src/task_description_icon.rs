// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original task description icon lookup through the existing ATMS Binder.
use crate::native_activity_task_manager_framework::ActivityTaskManager;
use binder::binder_impl::{BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION};
use native_application_abi::Reference;
use native_binder_death::proxy;
use native_binder_failure_sdk as wire;
use crate::native_bitmap::Bitmap;
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use std::{ffi::c_void, sync::Arc};

/// Original IActivityTaskManager.getTaskDescriptionIcon transaction (method index 44).
pub const TRANSACTION_GET_TASK_DESCRIPTION_ICON: TransactionCode = FIRST_CALL_TRANSACTION + 44;

/// The original nullable Bitmap return value from IActivityTaskManager.
pub fn write_reply(bitmap: Option<&Bitmap>, parcel: &mut BorrowedParcel<'_>)
    -> Result<(), CallbackFailure> {
    wire::write_int(parcel, i32::from(bitmap.is_some()))?;
    if let Some(bitmap) = bitmap { bitmap.write_to_parcel(parcel)?; }
    Ok(())
}

impl ActivityTaskManager {
    /// Original TaskDescription.loadTaskDescriptionIcon, including the null path short circuit.
    pub fn load_task_description_icon(path: Option<&[u16]>, user: i32)
        -> Result<Option<Arc<Bitmap>>, CallbackFailure> {
        let Some(path) = path else { return Ok(None); };
        let service = Self::get_service().map_err(CallbackFailure::new)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let descriptor = "android.app.IActivityTaskManager".to_utf16_vec();
        let reply = wire::transact_with_descriptor(&service._binder, &descriptor,
            TRANSACTION_GET_TASK_DESCRIPTION_ICON, 0, true, |mut data| {
                proxy::write_string16(&mut data, Some(path)).map_err(wire::status_to_callback_failure)?;
                wire::write_int(&mut data, user)
            }).map_err(|failure| failure.failure)?;
        let reply = reply.parcel.as_ref().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "getTaskDescriptionIcon has no synchronous reply")))?;
        let body = reply.borrowed_ref();
        wire::read_exception(body).map_err(|failure| failure.failure)?;
        if proxy::read_int(body) == 0 { Ok(None) } else { Bitmap::read_from_parcel(body).map(Some) }
    }
}

/// Original nullable Bitmap result, retaining the same Framework allocation through the consumer.
/// # Safety
/// The path must borrow the stated UTF-16 range for this call. Both output slots must be writable.
// API: M:android.app.ActivityManager.TaskDescription#loadTaskDescriptionIcon(java.lang.String,int)
#[no_mangle]
pub unsafe extern "C" fn native_task_description_sdk_load_icon(path: *const u16, length: usize,
    user: i32, output: *mut Reference, present: *mut bool) -> *mut c_void {
    let path = (!path.is_null()).then(|| std::slice::from_raw_parts(path, length));
    match ActivityTaskManager::load_task_description_icon(path, user) {
        Ok(bitmap) => {
            present.write(bitmap.is_some());
            if let Some(bitmap) = bitmap { output.write(bitmap.as_reference()); }
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
