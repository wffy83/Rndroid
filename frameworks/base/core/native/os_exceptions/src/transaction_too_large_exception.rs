// Copyright (C) 2012 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/os/TransactionTooLargeException.java.
use super::remote_exception::{RemoteException,Kind};
use native_handler_runtime::CallbackFailure;
/// Holding table: base / member / original RemoteException superclass / final drop.
pub struct TransactionTooLargeException{base:RemoteException}
impl TransactionTooLargeException{
    /// Original no-argument constructor.
    pub fn new()->Result<Self,CallbackFailure>{Self::with_message(None)}
    /// Original String constructor.
    pub fn with_message(message:Option<&[u16]>)->Result<Self,CallbackFailure>{
        Ok(Self{base:RemoteException::declared(Kind::TooLarge,message,None,true,true)?})
    }
    /// Borrows this exact original RemoteException superclass.
    pub fn as_remote(&self)->&RemoteException{&self.base}
    /// Borrows this exact original Throwable.
    pub fn as_failure(&self)->&CallbackFailure{self.base.as_failure()}
    /// Transfers this exact original Throwable.
    pub fn into_failure(self)->CallbackFailure{self.base.into_failure()}
}
