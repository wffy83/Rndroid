// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/os/ParcelFormatException.java.
use super::ExceptionMessage as Message;
use native_handler_runtime::CallbackFailure;
/// Holding table: base / member / original RuntimeException fields / final drop.
pub struct ParcelFormatException{original:CallbackFailure}
impl ParcelFormatException{
    /// Original no-argument constructor.
    pub fn new()->Result<Self,CallbackFailure>{Self::with_message(None)}
    /// Original String constructor.
    pub fn with_message(message:Option<&[u16]>)->Result<Self,CallbackFailure>{Ok(Self{original:super::construct_checked(
        super::declaration("android.os.ParcelFormatException",true,0,false),Message::Direct(message),None,true,true)?})}
    /// Borrows the same original Throwable.
    pub fn as_failure(&self)->&CallbackFailure{&self.original}
    /// Transfers the same original Throwable.
    pub fn into_failure(self)->CallbackFailure{self.original}
}
