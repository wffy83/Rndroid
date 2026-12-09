// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/UserHandle.java
// Copyright (C) 2011 The Android Open Source Project

//! Original UserHandle.toString on its same canonical Framework allocation.
use super::UserHandle;
use native_handler_runtime::CallbackFailure;
use std::fmt::Write;

impl UserHandle{
    /// Original ASCII literal + signed decimal mHandle + closing brace. No
    /// locale, hash, APP formatter or fresh UserHandle allocation is consulted.
    pub fn to_string_units(&self)->Result<Vec<u16>,CallbackFailure>{
        let mut output=Vec::new();
        // UserHandle{ + at most eleven i32 decimal units + }. Reserve before
        // the primitive formatter, whose writes then require no allocation.
        output.try_reserve_exact(23).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        struct Units<'a>(&'a mut Vec<u16>);
        impl std::fmt::Write for Units<'_>{
            fn write_str(&mut self,text:&str)->std::fmt::Result{
                self.0.extend(text.encode_utf16());Ok(())
            }
        }
        write!(Units(&mut output),"UserHandle{{{}}}",self.identifier)
            .expect("bounded primitive integer formatter writes only to an infallible reserved sink");
        Ok(output)
    }
}
