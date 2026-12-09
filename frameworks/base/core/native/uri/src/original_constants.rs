// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/net/Uri.java
// Copyright (C) 2007 The Android Open Source Project

//! Original Uri.EMPTY and the owner's same encoded-string equality operation.
use super::{Uri,UriBuilder};
use std::sync::Mutex;

static EMPTY:Mutex<Option<Uri>>=Mutex::new(None);
impl Uri{
    /// Retains the same original Uri.EMPTY allocation. The existing stack-only
    /// empty Builder reaches exactly HierarchicalUri(null,Part.NULL,
    /// PathPart.EMPTY,Part.NULL,Part.NULL), with no URI parsing or StringUri.
    pub fn empty()->Self{
        let mut original=EMPTY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        original.get_or_insert_with(||UriBuilder::new().build()).clone()
    }
    /// Original Uri.equals after its caller's actual Uri class check: compare
    /// this toString with the other toString, retaining each implementation.
    pub fn equals(&self,other:&Self)->bool{self.spelling()==other.spelling()}
}
