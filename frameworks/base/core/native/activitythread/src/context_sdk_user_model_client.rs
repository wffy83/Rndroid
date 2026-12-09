// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless queries of the same Context-issued UserManager capability.
use super::{value_call,Error,UserManager};
use native_context_sdk_abi::Complete;
use std::ffi::c_void;
extern "C" {
    fn native_context_sdk_user_model_unlocked(owner:*const c_void,present:bool,user:i32,
        parcel:*mut c_void,complete:Complete,output:*mut c_void);
    fn native_context_sdk_user_model_quiet(owner:*const c_void,present:bool,user:i32,
        parcel:*mut c_void,complete:Complete,output:*mut c_void);
    fn native_context_sdk_user_model_serial(owner:*const c_void,present:bool,user:i32,
        parcel:*mut c_void,complete:Complete,output:*mut c_void);
    fn native_context_sdk_user_model_from_serial(owner:*const c_void,serial:i64,
        parcel:*mut c_void,complete:Complete,output:*mut c_void);
}
impl UserManager {
    /// Original explicit UserHandle overload, lowered to its only consumed field.
    pub fn is_user_unlocked_for_user(&self,user:Option<i32>)->Result<bool,Error> {
        value_call(|parcel,complete,output|unsafe{native_context_sdk_user_model_unlocked(
            self.0.as_ptr(),user.is_some(),user.unwrap_or(0),parcel,complete,output)})
    }
    /// Original isQuietModeEnabled on this same manager and nullable user argument.
    pub fn is_quiet_mode_enabled(&self,user:Option<i32>)->Result<bool,Error> {
        value_call(|parcel,complete,output|unsafe{native_context_sdk_user_model_quiet(
            self.0.as_ptr(),user.is_some(),user.unwrap_or(0),parcel,complete,output)})
    }
    /// Original serial number for the actual user, not a new profile snapshot.
    pub fn serial_number_for_user(&self,user:Option<i32>)->Result<i64,Error> {
        value_call(|parcel,complete,output|unsafe{native_context_sdk_user_model_serial(
            self.0.as_ptr(),user.is_some(),user.unwrap_or(0),parcel,complete,output)})
    }
    /// Original nullable user identifier returned by getUserForSerialNumber.
    pub fn user_for_serial_number(&self,serial:i64)->Result<Option<i32>,Error> {
        let identifier:i32=value_call(|parcel,complete,output|unsafe{native_context_sdk_user_model_from_serial(
            self.0.as_ptr(),serial,parcel,complete,output)})?;
        Ok((identifier>=0).then_some(identifier))
    }
}
