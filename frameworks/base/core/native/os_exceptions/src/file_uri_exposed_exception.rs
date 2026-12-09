// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/FileUriExposedException.java
//   Copyright (C) 2016 The Android Open Source Project

//! frameworks/base/core/java/android/os/FileUriExposedException.java.
use native_handler_runtime::CallbackFailure;
/// Holding table: original / member / CoreOj RuntimeException fields / last drop.
pub struct FileUriExposedException{original:CallbackFailure}
impl FileUriExposedException{
    /// Original nullable message constructor.
    pub fn with_message(message:Option<&[u16]>)->Result<Self,CallbackFailure>{Self::create(message)}
    fn create(message:Option<&[u16]>)->Result<Self,CallbackFailure>{Ok(Self{original:super::construct_checked(
        super::declaration("android.os.FileUriExposedException",true,0,false),super::ExceptionMessage::Direct(message),None,true,true)?})}
    /// Borrows the same original Throwable.
    pub fn as_failure(&self)->&CallbackFailure{&self.original}
    /// Transfers the same original Throwable.
    pub fn into_failure(self)->CallbackFailure{self.original}
}
