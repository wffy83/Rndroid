// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/os/DeadSystemException.java.
use super::{dead_object_exception::DeadObjectException,remote_exception::{Kind,RemoteException}};
use native_handler_runtime::CallbackFailure;
/// Holding table: base / member / original DeadObject superclass / final drop.
pub struct DeadSystemException{base:DeadObjectException}
impl DeadSystemException{
    /// Original sole no-argument constructor.
    pub fn new()->Result<Self,CallbackFailure>{Ok(Self{base:DeadObjectException::declared(Kind::DeadSystem,None)?})}
    /// Borrows the same original RemoteException superclass.
    pub fn as_remote(&self)->&RemoteException{self.base.as_remote()}
    /// Borrows this exact original Throwable.
    pub fn as_failure(&self)->&CallbackFailure{self.base.as_failure()}
    /// Transfers this exact original Throwable.
    pub fn into_failure(self)->CallbackFailure{self.base.into_failure()}
}
