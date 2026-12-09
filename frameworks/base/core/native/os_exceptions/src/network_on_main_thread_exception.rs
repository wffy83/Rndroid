// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/NetworkOnMainThreadException.java
//   Copyright (C) 2010 The Android Open Source Project

//! frameworks/base/core/java/android/os/NetworkOnMainThreadException.java.
use native_handler_runtime::CallbackFailure;
/// Holding table: original / member / CoreOj RuntimeException fields / last drop.
pub struct NetworkOnMainThreadException{original:CallbackFailure}
impl NetworkOnMainThreadException{
    /// Original implicit no-argument constructor.
    pub fn new()->Result<Self,CallbackFailure>{Self::create(None)}
    fn create(message:Option<&[u16]>)->Result<Self,CallbackFailure>{Ok(Self{original:super::construct_checked(
            super::declaration("android.os.NetworkOnMainThreadException",true,-6,false),super::ExceptionMessage::Direct(message),None,true,true)?})}
    /// Borrows the same original Throwable.
    pub fn as_failure(&self)->&CallbackFailure{&self.original}
    /// Transfers the same original Throwable.
    pub fn into_failure(self)->CallbackFailure{self.original}
}
