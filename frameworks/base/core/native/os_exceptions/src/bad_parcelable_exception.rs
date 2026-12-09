// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/os/BadParcelableException.java.
use super::{android_runtime_exception::AndroidRuntimeException,ExceptionMessage as Message,ExceptionClass};
use native_handler_runtime::CallbackFailure;
/// Original same-Framework constructor result for Parcel's existing SDK ingress.
pub fn message_result(message:Option<&[u16]>)->native_throwable_sdk::ConstructorResult{
    unsafe{super::exception_fields(super::declaration("android.os.BadParcelableException",true,-2,false),
        Message::Direct(message),None,true,true)}
}
/// Same original String,Throwable constructor, consuming the actual nullable cause.
/// # Safety
/// Cause transfers exactly one valid original reference and resident operations.
pub unsafe fn message_cause_result(message:Option<&[u16]>,cause:native_throwable_print_abi::Cause)
    ->native_throwable_sdk::ConstructorResult{
    super::exception_fields(super::declaration("android.os.BadParcelableException",true,-2,false),
        Message::Direct(message),Some(cause),true,true)
}
/// Holding table: base / member / actual RuntimeException superclass / final drop.
pub struct BadParcelableException{base:AndroidRuntimeException}
impl BadParcelableException{
    /// Original String constructor.
    pub fn with_message(message:Option<&[u16]>)->Result<Self,CallbackFailure>{Self::declared(
        super::declaration("android.os.BadParcelableException",true,-2,false),Message::Direct(message),None)}
    /// Original Exception constructor; it does not use cause.getMessage().
    pub fn with_cause(cause:Option<&CallbackFailure>)->Result<Self,CallbackFailure>{Self::declared(
        super::declaration("android.os.BadParcelableException",true,-2,false),Message::CauseToString,Some(super::cause(cause)?))}
    /// Original String,Throwable constructor.
    pub fn with_message_cause(message:Option<&[u16]>,cause:Option<&CallbackFailure>)->Result<Self,CallbackFailure>{Self::declared(
        super::declaration("android.os.BadParcelableException",true,-2,false),Message::Direct(message),Some(super::cause(cause)?))}
    pub(in crate::native_os_exceptions) fn declared(class:ExceptionClass,message:Message<'_>,cause:Option<native_throwable_print_abi::Cause>)->Result<Self,CallbackFailure>{
        Ok(Self{base:AndroidRuntimeException::declared(class,message,cause)?})
    }
    /// Borrows the same original Throwable.
    pub fn as_failure(&self)->&CallbackFailure{self.base.as_failure()}
    /// Transfers the same original Throwable.
    pub fn into_failure(self)->CallbackFailure{self.base.into_failure()}
}
