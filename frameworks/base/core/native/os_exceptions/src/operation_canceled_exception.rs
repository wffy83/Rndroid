// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/OperationCanceledException.java
//   Copyright (C) 2012 The Android Open Source Project

//! frameworks/base/core/java/android/os/OperationCanceledException.java.
use native_handler_runtime::CallbackFailure;
/// Holding table: original / member / CoreOj RuntimeException fields / last drop.
pub struct OperationCanceledException{original:CallbackFailure}
impl OperationCanceledException{
    /// Original no-argument constructor delegates to the nullable message constructor.
    pub fn new()->Result<Self,CallbackFailure>{Self::with_message(None)}
    /// Original default is used only for null, not for an empty String.
    pub fn with_message(message:Option<&[u16]>)->Result<Self,CallbackFailure>{
        const DEFAULT:&[u16]=&[84,104,101,32,111,112,101,114,97,116,105,111,110,32,104,97,115,32,98,101,101,110,32,99,97,110,99,101,108,101,100,46];
        Self::create(Some(message.unwrap_or(DEFAULT)))
    }
    fn create(message:Option<&[u16]>)->Result<Self,CallbackFailure>{Ok(Self{original:super::construct_checked(
        super::declaration("android.os.OperationCanceledException",true,0,false),super::ExceptionMessage::Direct(message),None,true,true)?})}
    /// Borrows the same original Throwable.
    pub fn as_failure(&self)->&CallbackFailure{&self.original}
    /// Transfers the same original Throwable.
    pub fn into_failure(self)->CallbackFailure{self.original}
}
