// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/AndroidRuntimeException.java.
use native_handler_runtime::CallbackFailure;
use super::{ExceptionMessage as Message,ExceptionClass};
/// Holding table: original / member / same CoreOj RuntimeException fields / drop.
pub struct AndroidRuntimeException{original:CallbackFailure}
impl AndroidRuntimeException{
    /// Original no-argument constructor.
    pub fn new()->Result<Self,CallbackFailure>{Self::with_message(None)}
    /// Original String constructor.
    pub fn with_message(message:Option<&[u16]>)->Result<Self,CallbackFailure>{
        Self::declared(super::declaration("android.util.AndroidRuntimeException",true,0,false),Message::Direct(message),None)
    }
    /// Original String,Throwable constructor.
    pub fn with_message_cause(message:Option<&[u16]>,cause:Option<&CallbackFailure>)->Result<Self,CallbackFailure>{
        Self::declared(super::declaration("android.util.AndroidRuntimeException",true,0,false),Message::Direct(message),Some(super::cause(cause)?))
    }
    /// Original Exception constructor, including nullable cause and virtual toString.
    pub fn with_cause(cause:Option<&CallbackFailure>)->Result<Self,CallbackFailure>{
        Self::declared(super::declaration("android.util.AndroidRuntimeException",true,0,false),Message::CauseToString,Some(super::cause(cause)?))
    }
    pub(in crate::native_os_exceptions) fn declared(class:ExceptionClass,message:Message<'_>,cause:Option<native_throwable_print_abi::Cause>)->Result<Self,CallbackFailure>{
        Ok(Self{original:super::construct_checked(class,message,cause,true,true)?})
    }
    /// Borrows the same original Throwable.
    pub fn as_failure(&self)->&CallbackFailure{&self.original}
    /// Transfers the same original Throwable.
    pub fn into_failure(self)->CallbackFailure{self.original}
}
