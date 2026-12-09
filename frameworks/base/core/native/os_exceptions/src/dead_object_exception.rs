// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/os/DeadObjectException.java.
use super::remote_exception::{RemoteException,Kind};
use native_handler_runtime::CallbackFailure;
/// Holding table: base / member / original RemoteException superclass / final drop.
pub struct DeadObjectException{base:RemoteException}
impl DeadObjectException{
    /// Original no-argument constructor.
    pub fn new()->Result<Self,CallbackFailure>{Self::with_message(None)}
    /// Original String constructor.
    pub fn with_message(message:Option<&[u16]>)->Result<Self,CallbackFailure>{Self::declared(Kind::DeadObject,message)}
    pub(in crate::native_os_exceptions) fn declared(kind:Kind,message:Option<&[u16]>)->Result<Self,CallbackFailure>{
        Ok(Self{base:RemoteException::declared(kind,message,None,true,true)?})
    }
    /// Borrows the same original superclass, including its most-derived kind.
    pub fn as_remote(&self)->&RemoteException{&self.base}
    /// Borrows the same original Throwable.
    pub fn as_failure(&self)->&CallbackFailure{self.base.as_failure()}
    /// Transfers the same original Throwable.
    pub fn into_failure(self)->CallbackFailure{self.base.into_failure()}
}
