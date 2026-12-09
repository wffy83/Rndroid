// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original process View trace fields and the reached View traversal consumers.
//! Uses the original concrete constructor name without class reflection.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{View, ViewObject};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

const TRACE_TAG_APP: u64 = 1 << 12;
const TRAVERSAL: i32 = 0x0004_0000;
const REQUEST_LAYOUT: i32 = 0x0008_0000;
static TRACE_LAYOUT_STEPS: AtomicBool = AtomicBool::new(false);
static TRACE_REQUEST_LAYOUT_CLASS: Mutex<Option<Vec<u16>>> = Mutex::new(None);

/// Original static setter; an existing View's flags change only at its attach.
// API: M:android.view.View#setTraceLayoutSteps(boolean)
#[no_mangle]
pub extern "C" fn native_view_sdk_set_trace_layout_steps(enabled: bool) {
    TRACE_LAYOUT_STEPS.store(enabled, Ordering::SeqCst);
}
/// Original nullable String setter, copying its exact UTF-16 declaration value.
/// # Safety
/// Non-null input spans length units for this synchronous field assignment.
// API: M:android.view.View#setTracedRequestLayoutClassClass(String)
#[no_mangle]
pub unsafe extern "C" fn native_view_sdk_set_traced_request_layout_class(
    value: *const u16, length: usize) {
    let value = if value.is_null() { None } else { Some(if length == 0 { Vec::new() }
        else { std::slice::from_raw_parts(value, length).to_vec() }) };
    let retired = std::mem::replace(&mut *TRACE_REQUEST_LAYOUT_CLASS.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner), value);
    drop(retired);
}

pub(super) struct TracingStrings {
    class_simple_name: Vec<u16>,
    on_measure_before_layout: Vec<u16>,
    on_measure: Vec<u16>,
    on_layout: Vec<u16>,
    request_layout_prefix: Vec<u16>,
}
pub(super) enum Section { MeasureBeforeLayout, Measure, Layout }

impl View {
    fn with_simple_name<T>(&self, body: impl FnOnce(&[u16]) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        // The concrete constructor supplies the same binary name used by Class.getName.
        // For a top-level class, Class.getSimpleName strips its package prefix.
        let simple = self.class_name.rsplit(|&unit| unit == b'.' as u16).next().unwrap_or_default();
        if !simple.is_empty() && !simple.contains(&(b'$' as u16)) {
            return body(simple);
        }
        let declaration = self.application_class();
        if let Some(simple) = declaration.as_ref().and_then(|class| class.declaration_simple_name()) {
            return body(simple);
        }
        Err(CallbackFailure::new(std::io::Error::other(format!(
            "View traversal tracing requires the simple-name declaration for {}",
            String::from_utf16_lossy(&self.class_name)))))
    }
    #[inline(always)]
    unsafe fn ensure_tracing_strings<O: ViewObject + ?Sized>(&self, receiver: &O)
        -> Result<(), CallbackFailure> {
        self.ensure_tracing_strings_shared(receiver.as_view_object())
    }
    #[inline(never)]
    unsafe fn ensure_tracing_strings_shared(&self, receiver: &dyn ViewObject)
        -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .traversal_tracing.is_some() { return Ok(()); }
        let strings = self.with_simple_name(|class| {
            let name = |section: &str| -> Result<Vec<u16>, CallbackFailure> {
                let mut out: Vec<_> = section.encode_utf16().collect();
                out.push(b' ' as u16);
                out.extend_from_slice(class);
                self.append_id(&mut out, || receiver.get_id())?;
                // Preserve the original length-1 substring, including when <= 127.
                out.truncate(out.len().saturating_sub(1).min(126));
                Ok(out)
            };
            let mut request_layout_prefix = "requestLayout ".to_utf16_vec();
            request_layout_prefix.extend_from_slice(class);
            Ok(Arc::new(TracingStrings {
                class_simple_name: class.to_vec(),
                on_measure_before_layout: name("onMeasureBeforeLayout")?,
                on_measure: name("onMeasure")?, on_layout: name("onLayout")?,
                request_layout_prefix,
            }))
        })?;
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .traversal_tracing.replace(strings);
        drop(retired);
        Ok(())
    }
    #[inline(always)]
    pub(super) unsafe fn initialize_traversal_tracing<O: ViewObject + ?Sized>(&self, receiver: &O)
        -> Result<(), CallbackFailure> {
        self.initialize_traversal_tracing_shared(receiver.as_view_object())
    }
    #[inline(never)]
    unsafe fn initialize_traversal_tracing_shared(&self, receiver: &dyn ViewObject)
        -> Result<(), CallbackFailure> {
        if TRACE_LAYOUT_STEPS.load(Ordering::SeqCst) {
            self.ensure_tracing_strings(receiver)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags4 |= TRAVERSAL;
        }
        let requested = TRACE_REQUEST_LAYOUT_CLASS.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(requested) = requested {
            if self.with_simple_name(|simple| Ok(requested == simple))? {
                self.ensure_tracing_strings(receiver)?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags4 |= REQUEST_LAYOUT;
            }
        }
        // False/null do not clear bits already enabled by an earlier attach.
        Ok(())
    }
    pub(super) fn traversal_trace_begin(&self, section: Section) -> Result<(), CallbackFailure> {
        let strings = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.private_flags4 & TRAVERSAL == 0 { return Ok(()); }
            fields.traversal_tracing.clone()
        }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let name = match section { Section::MeasureBeforeLayout => &strings.on_measure_before_layout,
            Section::Measure => &strings.on_measure, Section::Layout => &strings.on_layout };
        native_trace_client::trace_begin_utf16(TRACE_TAG_APP, Some(name));
        Ok(())
    }
    pub(super) fn traversal_trace_end(&self) {
        // Each original tail rereads the enabled bit; this is not a finally guard.
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags4 & TRAVERSAL != 0 {
            native_trace_client::trace_end(TRACE_TAG_APP);
        }
    }
    pub(super) fn trace_request_layout(&self) -> Result<(), CallbackFailure> {
        let strings = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.private_flags4 & REQUEST_LAYOUT == 0 { return Ok(()); }
            fields.traversal_tracing.clone()
        }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_trace_client::instant_for_track_utf16(TRACE_TAG_APP,
            Some(&"requestLayoutTracing".to_utf16_vec()), Some(&strings.class_simple_name));
        let tag = "View".to_utf16_vec();
        let mut first: Vec<_> = "---- ST:".to_utf16_vec();
        first.extend_from_slice(&strings.request_layout_prefix);
        crate::native_log_output::debug_nullable(0, Some(&tag), Some(&first))?;
        let trace = native_thread_client::StackTrace::capture()
            .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        let mut text = strings.request_layout_prefix.clone();
        text.extend(": ".encode_utf16());
        // The actual creating-thread Native stack replaces only Java/VM stack
        // representation. No map is presented as a Java source file/line, and
        // partial captures are not described as complete semantic stacks.
        for index in 1..trace.info().count.min(21) {
            if let Some(frame) = trace.format_frame(index) {
                text.extend(String::from_utf8_lossy(&frame).encode_utf16());
                text.extend(" <- ".encode_utf16());
            }
        }
        crate::native_log_output::debug_nullable(0, Some(&tag), Some(&text)).map(|_| ())
    }
}
