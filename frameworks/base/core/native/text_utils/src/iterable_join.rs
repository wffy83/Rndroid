// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextUtils.join(CharSequence,Iterable) over the actual caller's
//! original iterator. StringBuilder storage/growth stays in Core's same owner.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::appendable::carrier_failure;
use native_core_oj::native_string_builder::StringBuilder;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Finite original Iterator operations and same-object String.valueOf result.
/// None from next_text is a real null element, not iterator exhaustion.
pub trait JoinIterator{
    /// Original hasNext; the iterator decides its own fail-fast behavior.
    fn has_next(&mut self)->Result<bool,CallbackFailure>;
    /// Original next then that SAME object's actual toString, retaining any
    /// element loan/code until the formatter/callback has returned.
    fn next_text(&mut self)->Result<Option<Vec<u16>>,CallbackFailure>;
}

/// Original Iterable overload: iterator -> first hasNext -> new StringBuilder
/// -> first next -> (hasNext,append delimiter,next)* -> same builder.toString.
/// A null delimiter appends literal null. The actual iterable receiver/iterator
/// creation is supplied synchronously, not replaced by a value-list snapshot.
pub fn join_iterable<I:JoinIterator>(delimiter:Option<&[u16]>,
    iterator:impl FnOnce()->Result<I,CallbackFailure>)->Result<Arc<Vec<u16>>,CallbackFailure>{
    let mut iterator=iterator()?;
    if !iterator.has_next()?{return Ok(Arc::new(Vec::new()));}
    let builder=StringBuilder::new().map_err(carrier_failure)?;
    builder.append_utf16(iterator.next_text()?.as_deref()).map_err(carrier_failure)?;
    while iterator.has_next()?{
        builder.append_utf16(delimiter).map_err(carrier_failure)?;
        builder.append_utf16(iterator.next_text()?.as_deref()).map_err(carrier_failure)?;
    }
    builder.string_value().map_err(carrier_failure)
}
