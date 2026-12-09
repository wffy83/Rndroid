// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/AndroidException.java.
use native_handler_runtime::CallbackFailure;
use super::{ExceptionMessage as Message,ExceptionClass};
/// Holding table: original / member / same CoreOj Throwable / final exception drop.
pub struct AndroidException{original:CallbackFailure}
impl AndroidException{
    /// Original no-argument constructor.
    pub fn new()->Result<Self,CallbackFailure>{Self::with_message(None)}
    /// Original String constructor; null and empty stay distinct.
    pub fn with_message(message:Option<&[u16]>)->Result<Self,CallbackFailure>{
        Self::declared(super::declaration("android.util.AndroidException",false,0,false),Message::Direct(message),None,true,true)
    }
    /// Original String,Throwable constructor, adopting a separately retained cause.
    pub fn with_message_cause(message:Option<&[u16]>,cause:Option<&CallbackFailure>)->Result<Self,CallbackFailure>{
        Self::declared(super::declaration("android.util.AndroidException",false,0,false),Message::Direct(message),Some(super::cause(cause)?),true,true)
    }
    /// Original Exception constructor, capturing before its virtual toString.
    pub fn with_cause(cause:Option<&CallbackFailure>)->Result<Self,CallbackFailure>{
        Self::declared(super::declaration("android.util.AndroidException",false,0,false),Message::CauseToString,Some(super::cause(cause)?),true,true)
    }
    /// Original protected constructor with independent suppression/stack flags.
    pub fn with_options(message:Option<&[u16]>,cause:Option<&CallbackFailure>,suppression:bool,writable:bool)->Result<Self,CallbackFailure>{
        Self::declared(super::declaration("android.util.AndroidException",false,0,false),Message::Direct(message),Some(super::cause(cause)?),suppression,writable)
    }
    pub(in crate::native_os_exceptions) fn declared(class:ExceptionClass,message:Message<'_>,cause:Option<native_throwable_print_abi::Cause>,
        suppression:bool,writable:bool)->Result<Self,CallbackFailure>{
        Ok(Self{original:super::construct_checked(class,message,cause,suppression,writable)?})
    }
    /// Borrows this exact object; no second Throwable or stack is constructed.
    pub fn as_failure(&self)->&CallbackFailure{&self.original}
    /// Transfers this exact original exception.
    pub fn into_failure(self)->CallbackFailure{self.original}
}
