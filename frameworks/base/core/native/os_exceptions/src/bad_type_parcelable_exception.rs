// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/os/BadTypeParcelableException.java.
use super::{bad_parcelable_exception::BadParcelableException,ExceptionMessage as Message};
use native_handler_runtime::CallbackFailure;
/// Original package-private constructor, used directly within Framework.
pub fn message_result(message:Option<&[u16]>)->native_throwable_sdk::ConstructorResult{
    unsafe{super::exception_fields(super::declaration("android.os.BadTypeParcelableException",true,-2,false),
        Message::Direct(message),None,true,true)}
}
/// Holding table: base / member / original BadParcelable superclass / final drop.
pub struct BadTypeParcelableException{base:BadParcelableException}
impl BadTypeParcelableException{
    /// Original String constructor.
    pub fn with_message(message:Option<&[u16]>)->Result<Self,CallbackFailure>{Ok(Self{base:BadParcelableException::declared(
        super::declaration("android.os.BadTypeParcelableException",true,-2,false),Message::Direct(message),None)?})}
    /// Original Exception constructor.
    pub fn with_cause(cause:Option<&CallbackFailure>)->Result<Self,CallbackFailure>{Ok(Self{base:BadParcelableException::declared(
        super::declaration("android.os.BadTypeParcelableException",true,-2,false),Message::CauseToString,Some(super::cause(cause)?))?})}
    /// Original String,Throwable constructor.
    pub fn with_message_cause(message:Option<&[u16]>,cause:Option<&CallbackFailure>)->Result<Self,CallbackFailure>{Ok(Self{base:BadParcelableException::declared(
        super::declaration("android.os.BadTypeParcelableException",true,-2,false),Message::Direct(message),Some(super::cause(cause)?))?})}
    /// Borrows the same original Throwable.
    pub fn as_failure(&self)->&CallbackFailure{self.base.as_failure()}
    /// Transfers the same original Throwable.
    pub fn into_failure(self)->CallbackFailure{self.base.into_failure()}
}
