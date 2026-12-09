// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/SpanSet.java
// Copyright (C) 2012 The Android Open Source Project

//! Original SpanSet endpoint/cache arrays. Reentrant Layout callbacks may use
//! the same cache; no native field/element guard crosses a virtual read.
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{Span, SpanKind, SpanLease, Spanned, TextRange};
use std::sync::{Arc, Mutex};
type Array<T> = Arc<Mutex<Box<[T]>>>;
struct Fields {
    count: usize, spans: Option<Array<Option<Span>>>,
    starts: Option<Array<i32>>, ends: Option<Array<i32>>, flags: Option<Array<i32>>,
}
/// Original package-private SpanSet, shared only with its actual Layout owner.
/// Arrays are original per-cache allocations, not a second span registry.
pub struct SpanSet { kind: SpanKind, fields: Mutex<Fields> }
impl SpanSet {
    pub(super) fn new(kind: SpanKind) -> Self {
        Self { kind, fields: Mutex::new(Fields { count: 0, spans: None,
            starts: None, ends: None, flags: None }) }
    }
    pub(super) fn number_of_spans(&self) -> usize {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).count
    }
    pub(super) fn span(&self, index: usize) -> Result<Option<Span>, CallbackFailure> {
        let spans = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spans.clone();
        read(spans, index)
    }
    pub(super) fn start(&self, index: usize) -> Result<i32, CallbackFailure> {
        let starts = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).starts.clone();
        read(starts, index)
    }
    pub(super) fn end(&self, index: usize) -> Result<i32, CallbackFailure> {
        let ends = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ends.clone();
        read(ends, index)
    }
    pub(super) fn init(&self, spanned: &dyn Spanned, range: TextRange)
        -> Result<Vec<SpanLease>, CallbackFailure> {
        let spans = spanned.get_spans_rooted(range, Some(self.kind), true)?;
        {
            let length = spans.len();
            let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spans.clone();
            let too_short = old.as_ref().map_or(true, |array| array.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).len() < length);
            if length > 0 && too_short {
                // Four distinct original new-array/field-assignment points.
                // Later allocation failure retains every earlier assignment.
                let array = allocated(length, None)?;
                let old = std::mem::replace(&mut self.fields.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).spans, Some(array));
                drop(old);
                let array = allocated(length, 0)?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).starts = Some(array);
                let array = allocated(length, 0)?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ends = Some(array);
                let array = allocated(length, 0)?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags = Some(array);
            }
            let previous = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let previous = fields.count; fields.count = 0; previous
            };
            for span in &spans {
                let start = spanned.span_start(span.span())?;
                let end = spanned.span_end(span.span())?;
                if start == end { continue; }
                let flags = spanned.span_flags(span.span())?;
                let index = self.number_of_spans();
                let array = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spans.clone();
                write(array, index, Some(span.span().clone()))?;
                let array = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).starts.clone();
                write(array, index, start)?;
                let array = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ends.clone();
                write(array, index, end)?;
                let array = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags.clone();
                write(array, index, flags)?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).count += 1;
            }
            let count = self.number_of_spans();
            if count < previous {
                let array = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spans.clone();
                clear(array, count, previous)?;
            }
        }
        // Keep the entire source result across later cache initialization,
        // getChars and every callback, rather than rooting one current target.
        Ok(spans)
    }
    pub(super) fn intersects(&self, range: TextRange) -> Result<bool, CallbackFailure> {
        for index in 0..self.number_of_spans() {
            if self.start(index)? < range.end && self.end(index)? > range.start { return Ok(true); }
        }
        Ok(false)
    }
    pub(super) fn next_transition(&self, start: i32, mut limit: i32) -> Result<i32, CallbackFailure> {
        for index in 0..self.number_of_spans() {
            let at = self.start(index)?; let end = self.end(index)?;
            if at > start && at < limit { limit = at; }
            if end > start && end < limit { limit = end; }
        }
        Ok(limit)
    }
    pub(super) fn recycle(&self) {
        let (array, count) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.spans.clone(), fields.count)
        };
        // Original count/endpoint fields stay intact. Completed SpanSet.init
        // callers always supply this valid range; clearing itself allocates no
        // retirement vector and releases targets outside both native guards.
        if let Some(array) = array { for index in 0..count {
            let old = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].take();
            drop(old);
        } }
    }
}
fn allocated<T: Clone>(length: usize, value: T) -> Result<Array<T>, CallbackFailure> {
    let mut values = Vec::new();
    values.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize(length, value); Ok(Arc::new(Mutex::new(values.into_boxed_slice())))
}
fn read<T: Clone>(array: Option<Array<T>>, index: usize) -> Result<T, CallbackFailure> {
    let array = array.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let result = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned();
    result.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))
}
fn write<T>(array: Option<Array<T>>, index: usize, value: T) -> Result<(), CallbackFailure> {
    let array = array.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let old = {
        let mut array = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let destination = array.get_mut(index).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))?;
        std::mem::replace(destination, value)
    };
    drop(old); Ok(())
}
fn clear(array: Option<Array<Option<Span>>>, start: usize, end: usize) -> Result<(), CallbackFailure> {
    let array = array.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    for index in start..end {
        let old = {
            let mut array = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            array.get_mut(index).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))?.take()
        };
        drop(old);
    }
    Ok(())
}
