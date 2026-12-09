// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original explicit-user queries on the same Context-cached UserManager.
use super::{parcel_value, Error};
use std::ffi::c_void;
use native_context_sdk_abi::Complete;
unsafe fn manager<'a>(owner: *const c_void) -> &'a super::super::NativeContextUserManager {
    &*owner.cast::<super::super::NativeContextUserManager>()
}
fn user(present: bool, identifier: i32) -> Result<i32, Error> {
    if present { Ok(identifier) } else { Err(Error::Original(native_throwable_sdk::null_pointer_failure())) }
}
/// Original nullable UserHandle argument is consumed only for its immutable identifier.
/// # Safety
/// The owner is the issuing manager; Parcel/completion slots remain live for this call.
// API: M:android.os.UserManager#isUserUnlocked(android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_model_unlocked(owner:*const c_void,
    present:bool,identifier:i32,parcel:*mut c_void,complete:Complete,output:*mut c_void) {
    let result=user(present,identifier).and_then(|user|manager(owner).is_user_unlocked(user).map_err(Error::Framework))
        .and_then(|value|parcel_value(parcel,&value));
    super::complete(result,complete,output);
}
/// Original quiet-mode service query, with its original RemoteException conversion.
/// # Safety
/// Same live manager/Parcel/completion contract as the explicit unlocked query.
// API: M:android.os.UserManager#isQuietModeEnabled(android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_model_quiet(owner:*const c_void,
    present:bool,identifier:i32,parcel:*mut c_void,complete:Complete,output:*mut c_void) {
    let result=user(present,identifier).and_then(|user|manager(owner).is_quiet_mode_enabled(user).map_err(Error::Framework))
        .and_then(|value|parcel_value(parcel,&value));
    super::complete(result,complete,output);
}
/// Original serial-number RPC; no second profile or UserHandle allocation.
/// # Safety
/// Same live manager/Parcel/completion contract as the explicit unlocked query.
// API: M:android.os.UserManager#getSerialNumberForUser(android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_model_serial(owner:*const c_void,
    present:bool,identifier:i32,parcel:*mut c_void,complete:Complete,output:*mut c_void) {
    let result=user(present,identifier).and_then(|user|manager(owner).serial_number_for_user(user).map_err(Error::Framework))
        .and_then(|value|parcel_value(parcel,&value));
    super::complete(result,complete,output);
}
/// Original long-to-int narrowing/getUserHandle/null and explicit new UserHandle.
/// The selected APP reader consumes only the returned object's immutable identifier.
/// # Safety
/// Same live manager/Parcel/completion contract as the explicit unlocked query.
// API: M:android.os.UserManager#getUserForSerialNumber(long)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_user_model_from_serial(owner:*const c_void,
    serial:i64,parcel:*mut c_void,complete:Complete,output:*mut c_void) {
    let result=manager(owner).user_for_serial_number(serial).map_err(Error::Framework)
        .and_then(|value|match value {
            Some(identifier)=>{
                // Java constructs a fresh handle here, not UserHandle.of/cache.
                // Preserve that constructor/failure prefix before projecting
                // the only field consumed by this admitted UserCache reader.
                let original=crate::native_user_handle_object::new(identifier).map_err(Error::Original)?;
                parcel_value(parcel,&original.identifier())
            },
            None=>parcel_value(parcel,&-1i32),
        });
    super::complete(result,complete,output);
}
