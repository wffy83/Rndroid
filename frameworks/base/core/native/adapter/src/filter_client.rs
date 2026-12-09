// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ArrayAdapter.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/Filter.java
//   Copyright (C) 2007 The Android Open Source Project

//! Safe APP declarations and calls for the original Filter.
#![deny(unsafe_op_in_unsafe_fn)]

use super::{abi, check, receive, ArrayAdapter};
use crate::ConstructorContext;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_object_sdk::Object;
use native_spannable_client::CharSequence;
use std::{
    ffi::c_void,
    mem::MaybeUninit,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
    rc::Rc,
    slice,
    sync::{Arc, Mutex, PoisonError},
};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// An original Filter. Submission and worker dispatch may happen off its result Looper.
#[derive(Clone)]
pub struct Filter(SharedReference);

/// The original callback, invoked and released on the Filter's result Looper.
#[derive(Clone)]
pub struct FilterListener(SharedReference);

/// The count and original nullable Object delivered from the filter worker.
pub struct FilterResults {
    /// The number of values reported by this Filter.
    pub count: i32,
    /// The value published on the constructing Looper.
    pub values: Option<Object>,
}

struct Worker<W, S> {
    filter: Mutex<W>,
    converter: Option<S>,
}

impl ArrayAdapter {
    /// Returns this adapter's original Context.
    pub fn context(&self) -> Result<ConstructorContext> {
        receive(|output| unsafe { native_array_adapter_sdk_context(self.0.as_reference(), output) })
    }

    /// Gets the same original filter, creating its result Handler on first access.
    pub fn filter(&self) -> Result<Filter> {
        let reference = receive(|output| unsafe {
            native_array_adapter_sdk_filter(self.0.as_reference(), output)
        })?;
        Ok(Filter::from_owner(reference))
    }
}

impl Filter {
    pub(super) fn from_owner(reference: Reference) -> Self {
        Self(unsafe { SharedReference::from_owned(reference) })
    }

    /// Declares a Filter on this Looper. The worker runs on the Filter's background thread.
    pub fn new<W, P>(worker: W, publish: P) -> Result<Self>
    where
        W: FnMut(Option<&[u16]>) -> Result<Option<FilterResults>> + Send + 'static,
        P: Fn(Option<&[u16]>, Option<&mut FilterResults>) -> Result<()> + 'static,
    {
        Self::construct::<W, P, fn(Option<&Object>) -> Result<Option<CharSequence>>>(
            worker, publish, None,
        )
    }

    /// Declares a Filter that also overrides the original result-to-text conversion.
    pub fn with_result_converter<W, P, S>(worker: W, publish: P, convert: S) -> Result<Self>
    where
        W: FnMut(Option<&[u16]>) -> Result<Option<FilterResults>> + Send + 'static,
        P: Fn(Option<&[u16]>, Option<&mut FilterResults>) -> Result<()> + 'static,
        S: Fn(Option<&Object>) -> Result<Option<CharSequence>> + Send + Sync + 'static,
    {
        Self::construct(worker, publish, Some(convert))
    }

    fn construct<W, P, S>(worker: W, publisher: P, converter: Option<S>) -> Result<Self>
    where
        W: FnMut(Option<&[u16]>) -> Result<Option<FilterResults>> + Send + 'static,
        P: Fn(Option<&[u16]>, Option<&mut FilterResults>) -> Result<()> + 'static,
        S: Fn(Option<&Object>) -> Result<Option<CharSequence>> + Send + Sync + 'static,
    {
        let result_string = converter
            .is_some()
            .then_some(convert::<W, S> as abi::FilterResultString);
        let worker = Arc::into_raw(Arc::new(Worker {
            filter: Mutex::new(worker),
            converter,
        }));
        let publisher = Rc::into_raw(Rc::new(publisher));
        let declaration = abi::FilterDeclaration {
            worker: unsafe {
                SharedReference::from_owned(Reference::from_raw_parts(
                    worker.cast(),
                    retain_worker::<W, S>,
                    release_worker::<W, S>,
                ))
            },
            publisher: unsafe {
                Reference::from_raw_parts(publisher.cast(), retain::<P>, release::<P>)
            },
            perform: perform::<W, S>,
            publish: publish::<P>,
            result_string,
        };
        let reference = receive(|output| unsafe { native_filter_sdk_new(&declaration, output) })?;
        Ok(Self(unsafe { SharedReference::from_owned(reference) }))
    }

    pub(super) fn into_reference(self) -> Reference {
        self.0.into_reference()
    }

    /// Declares a listener on the actual result Looper. The listener can accompany a request from another thread.
    pub fn listener<F>(&self, callback: F) -> Result<FilterListener>
    where
        F: Fn(i32) -> Result<()> + 'static,
    {
        let instance = Rc::into_raw(Rc::new(callback));
        let source =
            unsafe { Reference::from_raw_parts(instance.cast(), retain::<F>, release::<F>) };
        let reference = receive(|output| unsafe {
            native_filter_sdk_listener(self.0.as_reference(), &source, completed::<F>, output)
        })?;
        Ok(FilterListener(unsafe {
            SharedReference::from_owned(reference)
        }))
    }

    /// Schedules asynchronous filtering, replacing any older request still waiting to run.
    pub fn filter(&self, constraint: Option<&CharSequence>) -> Result<()> {
        self.filter_with_listener(constraint, None)
    }

    /// Schedules filtering and delivers the result count on the original result Looper.
    pub fn filter_with_listener(
        &self,
        constraint: Option<&CharSequence>,
        listener: Option<&FilterListener>,
    ) -> Result<()> {
        check(unsafe {
            native_filter_sdk_submit(
                self.0.as_reference(),
                constraint.map(CharSequence::as_reference),
                listener.map(|listener| listener.0.as_reference()),
            )
        })
    }

    /// Converts the filtered result through this adapter's original Filter override.
    pub fn convert_result_to_string(&self, value: Option<&Object>) -> Result<Option<CharSequence>> {
        let mut output = MaybeUninit::uninit();
        let present = receive(|present| unsafe {
            native_filter_sdk_result_string(
                self.0.as_reference(),
                value,
                present,
                output.as_mut_ptr(),
            )
        })?;
        Ok(present.then(|| unsafe { CharSequence::from_reference(output.assume_init()) }))
    }
}

// API: M:android.widget.Filter.FilterListener#onFilterComplete(int), M:android.widget.Filter#publishResults(CharSequence,android.widget.Filter.FilterResults)
unsafe extern "C" fn retain<F>(source: *const c_void) {
    unsafe { Rc::increment_strong_count(source.cast::<F>()) };
}

// API: M:android.widget.Filter.FilterListener#onFilterComplete(int), M:android.widget.Filter#publishResults(CharSequence,android.widget.Filter.FilterResults)
unsafe extern "C" fn release<F>(source: *const c_void) {
    drop(unsafe { Rc::from_raw(source.cast::<F>()) });
}

// API: M:android.widget.Filter.FilterListener#onFilterComplete(int)
unsafe extern "C" fn completed<F: Fn(i32) -> Result<()>>(
    source: *const c_void,
    count: i32,
) -> *mut c_void {
    let callback = unsafe { &*source.cast::<F>() };
    call(|| callback(count))
}

fn call(callback: impl FnOnce() -> Result<()>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(callback))
        .unwrap_or_else(|_| {
            Err(CallbackFailure::new(std::io::Error::other(
                "Filter callback panicked",
            )))
        })
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.widget.Filter#performFiltering(CharSequence)
unsafe extern "C" fn retain_worker<W, S>(source: *const c_void) {
    unsafe { Arc::increment_strong_count(source.cast::<Worker<W, S>>()) };
}

// API: M:android.widget.Filter#performFiltering(CharSequence)
unsafe extern "C" fn release_worker<W, S>(source: *const c_void) {
    drop(unsafe { Arc::from_raw(source.cast::<Worker<W, S>>()) });
}

// API: M:android.widget.Filter#performFiltering(CharSequence)
unsafe extern "C" fn perform<W, S>(
    source: *const c_void,
    constraint: *const u16,
    length: usize,
    present: *mut bool,
    output: *mut abi::FilterResult,
) -> *mut c_void
where
    W: FnMut(Option<&[u16]>) -> Result<Option<FilterResults>>,
{
    let worker = unsafe { &*source.cast::<Worker<W, S>>() };
    let constraint =
        (!constraint.is_null()).then(|| unsafe { slice::from_raw_parts(constraint, length) });
    call(|| {
        let result = worker.filter.lock().unwrap_or_else(PoisonError::into_inner)(constraint)?;
        unsafe {
            present.write(result.is_some());
            if let Some(result) = result {
                output.write(abi::FilterResult::new(result.count, result.values));
            }
        }
        Ok(())
    })
}

// API: M:android.widget.Filter#publishResults(CharSequence,android.widget.Filter.FilterResults)
unsafe extern "C" fn publish<P>(
    source: *const c_void,
    constraint: *const u16,
    length: usize,
    result: *mut abi::FilterResult,
) -> *mut c_void
where
    P: Fn(Option<&[u16]>, Option<&mut FilterResults>) -> Result<()>,
{
    let publisher = unsafe { &*source.cast::<P>() };
    let constraint =
        (!constraint.is_null()).then(|| unsafe { slice::from_raw_parts(constraint, length) });
    let mut wire = unsafe { result.as_mut() };
    let mut result = wire.as_deref_mut().map(|value| FilterResults {
        count: value.count,
        values: value.take_values(),
    });
    let failure = call(|| publisher(constraint, result.as_mut()));
    if let (Some(wire), Some(result)) = (wire, result) {
        *wire = abi::FilterResult::new(result.count, result.values);
    }
    failure
}

// API: M:android.widget.Filter#convertResultToString(Object)
unsafe extern "C" fn convert<W, S>(
    source: *const c_void,
    value: Option<&Object>,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void
where
    S: Fn(Option<&Object>) -> Result<Option<CharSequence>>,
{
    let worker = unsafe { &*source.cast::<Worker<W, S>>() };
    call(|| {
        let text = worker
            .converter
            .as_ref()
            .expect("registered Filter converter")(value)?;
        unsafe {
            present.write(text.is_some());
            if let Some(text) = text {
                output.write(text.as_reference().clone());
            }
        }
        Ok(())
    })
}

extern "C" {
    fn native_filter_sdk_new(
        declaration: &abi::FilterDeclaration,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_context(
        adapter: &Reference,
        output: *mut ConstructorContext,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_filter(adapter: &Reference, output: *mut Reference) -> *mut c_void;
    fn native_filter_sdk_listener(
        filter: &Reference,
        instance: &Reference,
        callback: abi::FilterCompleted,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_filter_sdk_submit(
        filter: &Reference,
        constraint: Option<&Reference>,
        completed: Option<&Reference>,
    ) -> *mut c_void;
    fn native_filter_sdk_result_string(
        filter: &Reference,
        value: Option<&Object>,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
}
