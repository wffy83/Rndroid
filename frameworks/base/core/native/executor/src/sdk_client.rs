// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe SDK view of the original AsyncTask object and its subclass callbacks.
use super::task_abi::{Completion, ParameterizedWork, UncaughtFailure, Value};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, marker::PhantomData, mem::MaybeUninit, sync::Arc};

extern "C" {
    fn native_async_task_sdk_new(work: ParameterizedWork, output: *mut Reference) -> *mut c_void;
    fn native_async_task_sdk_execute(task: *const c_void, params: *const Value) -> *mut c_void;
}

/// Original AsyncTask virtual methods. Framework dispatches the work on its worker
/// and the result on the process main Handler, retaining the same subclass until
/// both paths have finished.
pub trait AsyncTaskSubclass: Send + Sync + Sized + 'static {
    /// The original parameter array held by the task, with null represented by None.
    type Params: Send + Sync + 'static;
    /// The value returned on the worker and delivered to the MAIN result callback.
    type Output: Send + Sync + 'static;

    /// Runs the subclass body on the original executor worker.
    fn do_in_background(
        self: &Arc<Self>,
        params: Option<&Self::Params>,
    ) -> Result<Option<Arc<Self::Output>>, CallbackFailure>;

    /// Receives the original result on the process main Handler after successful work.
    fn on_post_execute(&self, output: Option<Arc<Self::Output>>) -> Result<(), CallbackFailure>;
}

/// The original Framework AsyncTask with the parameter and result types of its subclass.
pub struct AsyncTask<T: AsyncTaskSubclass> {
    object: Reference,
    subclass: PhantomData<T>,
}

impl<T: AsyncTaskSubclass> Clone for AsyncTask<T> {
    fn clone(&self) -> Self {
        Self { object: self.object.clone(), subclass: PhantomData }
    }
}

impl<T: AsyncTaskSubclass> AsyncTask<T> {
    /// Runs the original superclass constructor. No worker starts yet. The
    /// original component or APP lease remains live through subclass retirement.
    pub fn new(subclass: Arc<T>, source: &SharedReference) -> Result<Self, CallbackFailure> {
        // This immutable, thread-safe Arc is the one Reference owned by the
        // resident Task. Only the callbacks below read its concrete type.
        let object = unsafe {
            Reference::from_raw_parts(Arc::into_raw(subclass).cast(), retain::<T>, release::<T>)
        };
        // The APP loader keeps code that has entered a component resident.
        // The explicit shared lease keeps the original data alive and permits
        // its retirement on either the worker or main path.
        let work = ParameterizedWork {
            object, background: background::<T>, post: post::<T>, source: source.as_reference(),
        };
        let mut output = MaybeUninit::uninit();
        let error = unsafe { native_async_task_sdk_new(work, output.as_mut_ptr()) };
        if error.is_null() {
            Ok(Self { object: unsafe { output.assume_init() }, subclass: PhantomData })
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(error) })
        }
    }

    /// Passes the same Params[] reference to the original serial executor. None
    /// represents a null parameter array.
    pub fn execute(&self, params: Option<Arc<T::Params>>) -> Result<(), CallbackFailure> {
        let params = params.map(Value::from_arc);
        let failure = unsafe {
            native_async_task_sdk_execute(self.object.as_ptr(), params.as_ref()
                .map_or(std::ptr::null(), std::ptr::from_ref))
        };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}

// API: C:android.os.AsyncTask#<init>()
unsafe extern "C" fn retain<T>(raw: *const c_void) {
    unsafe { Arc::increment_strong_count(raw.cast::<T>()) };
}

// API: C:android.os.AsyncTask#<init>()
unsafe extern "C" fn release<T>(raw: *const c_void) {
    unsafe { Arc::decrement_strong_count(raw.cast::<T>()) };
}

// API: M:android.os.AsyncTask#doInBackground(Params...)
unsafe extern "C" fn background<T: AsyncTaskSubclass>(
    raw: *const c_void, params: *const Value,
) -> Completion {
    let typed = raw.cast::<T>();
    let subclass = unsafe {
        Arc::increment_strong_count(typed);
        Arc::from_raw(typed)
    };
    // Only execute can supply this task's Params lease. The owner keeps it
    // through the callback and forwards null without substituting an array.
    let params = unsafe { (*params).as_ptr().cast::<T::Params>().as_ref() };
    match subclass.do_in_background(params) {
        Ok(value) => Completion::normal(value.map_or_else(Value::null, Value::from_arc)),
        Err(error) => error.into_future_completion(),
    }
}

// API: M:android.os.AsyncTask#onPostExecute(Result)
unsafe extern "C" fn post<T: AsyncTaskSubclass>(
    raw: *const c_void, value: *const Value,
) -> UncaughtFailure {
    let subclass = unsafe { &*raw.cast::<T>() };
    // Only background supplies a non-null result. Its Arc remains retained
    // through this callback, even when onPostExecute keeps another reference.
    let output = unsafe { (*value).as_ptr().cast::<T::Output>() };
    let output = if output.is_null() {
        None
    } else {
        Some(unsafe {
            Arc::increment_strong_count(output);
            Arc::from_raw(output)
        })
    };
    match subclass.on_post_execute(output) {
        Ok(()) => UncaughtFailure::success(),
        Err(error) => error.into_uncaught(),
    }
}
