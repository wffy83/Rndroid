// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/os/DeadSystemRuntimeException.java.
use super::{dead_system_exception::DeadSystemException,ExceptionMessage as Message};
use native_handler_runtime::CallbackFailure;
/// Holding table: original / member / same RuntimeException superclass / drop.
pub struct DeadSystemRuntimeException{original:CallbackFailure}
impl DeadSystemRuntimeException{
    /// Original sole constructor: construct a NEW checked cause, then call super.
    pub fn new()->Result<Self,CallbackFailure>{
        let dead=DeadSystemException::new()?;
        Ok(Self{original:super::construct_checked(super::declaration(
            "android.os.DeadSystemRuntimeException",true,0,false),Message::CauseToString,
            Some(super::cause(Some(dead.as_failure()))?),true,true)?})
    }
    /// Borrows this exact original Throwable.
    pub fn as_failure(&self)->&CallbackFailure{&self.original}
    /// Transfers this exact original Throwable.
    pub fn into_failure(self)->CallbackFailure{self.original}
}
