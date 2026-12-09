// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Filter subclass, result delivery and SDK loans.
use super::super::filter::{
    default_result_string, Filter, FilterListener, FilterOverrides, FilterResults, Filterable,
};
use super::{abi, array_adapter, callback_result, finish, Result};
use crate::{
    native_handler_runtime_owner::OwnerLocalValue,
    native_spannable::{self, TextLease},
    native_view::{constructor_context, object_abi::ConstructorContext},
};
use native_application_abi::{DeclaredReferenceClass, Reference, SharedReference};
use native_handler_runtime::{CallbackFailure, Handler, LooperError};
use native_object_sdk::Object;
use std::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr,
    sync::{Arc, Mutex, PoisonError},
};

static FILTER: DeclaredReferenceClass = DeclaredReferenceClass::new();
static LISTENER: DeclaredReferenceClass = DeclaredReferenceClass::new();

struct AppFilter {
    worker: SharedReference,
    perform: abi::FilterPerform,
    result_string: Option<abi::FilterResultString>,
    publisher: OwnerLocalValue<(Reference, abi::FilterPublish)>,
}

impl FilterOverrides for AppFilter {
    fn perform_filtering(
        &self,
        constraint: Option<&[u16]>,
    ) -> Result<Option<Arc<Mutex<FilterResults>>>> {
        let (data, length) = constraint_arguments(constraint);
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        callback_result(unsafe {
            (self.perform)(
                self.worker.as_reference().as_ptr(),
                data,
                length,
                &mut present,
                output.as_mut_ptr(),
            )
        })?;
        Ok(present.then(|| {
            let mut output = unsafe { output.assume_init() };
            Arc::new(Mutex::new(FilterResults {
                count: output.count,
                values: output.take_values().map(|value| Arc::new(value) as _),
            }))
        }))
    }

    fn publish_results(
        &self,
        constraint: Option<&[u16]>,
        results: Option<&Arc<Mutex<FilterResults>>>,
    ) -> Result<()> {
        let (data, length) = constraint_arguments(constraint);
        let mut wire = results.map(|results| {
            let results = results.lock().unwrap_or_else(PoisonError::into_inner);
            let object = results
                .values
                .as_deref()
                .and_then(|value| value.downcast_ref::<Object>())
                .cloned();
            abi::FilterResult::new(results.count, object)
        });
        let result = self
            .publisher
            .with(|(publisher, call)| {
                callback_result(unsafe {
                    call(
                        publisher.as_ptr(),
                        data,
                        length,
                        wire.as_mut().map_or(ptr::null_mut(), ptr::from_mut),
                    )
                })
            })
            .map_err(CallbackFailure::new)?;
        if let (Some(results), Some(mut wire)) = (results, wire) {
            let retired = {
                let mut results = results.lock().unwrap_or_else(PoisonError::into_inner);
                results.count = wire.count;
                std::mem::replace(
                    &mut results.values,
                    wire.take_values().map(|value| Arc::new(value) as _),
                )
            };
            drop(retired);
        }
        result
    }

    fn convert_result_to_string(&self, value: Option<&Object>) -> Result<Option<TextLease>> {
        let Some(converter) = self.result_string else {
            return default_result_string(value);
        };
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        callback_result(unsafe {
            converter(
                self.worker.as_reference().as_ptr(),
                value,
                &mut present,
                output.as_mut_ptr(),
            )
        })?;
        if !present {
            return Ok(None);
        }
        unsafe { native_spannable::sdk::acquire(&output.assume_init()).map(Some) }
    }
}

fn constraint_arguments(value: Option<&[u16]>) -> (*const u16, usize) {
    value.map_or((ptr::null(), 0), |value| (value.as_ptr(), value.len()))
}

struct FilterCallback {
    handler: Handler,
    callback: OwnerLocalValue<(Reference, abi::FilterCompleted)>,
}

impl FilterListener for FilterCallback {
    fn on_filter_complete(&self, count: i32) -> Result<()> {
        self.callback
            .with(|(instance, callback)| {
                callback_result(unsafe { callback(instance.as_ptr(), count) })
            })
            .map_err(CallbackFailure::new)?
    }
}

// API: C:android.widget.Filter#<init>(), M:android.widget.ArrayAdapter#getFilter()
unsafe extern "C" fn retain_filter(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<Filter>()) };
}

// API: C:android.widget.Filter#<init>(), M:android.widget.ArrayAdapter#getFilter()
unsafe extern "C" fn release_filter(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<Filter>()) });
}

// API: M:android.widget.Filter.FilterListener#onFilterComplete(int)
unsafe extern "C" fn retain_listener(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<FilterCallback>()) };
}

// API: M:android.widget.Filter.FilterListener#onFilterComplete(int)
unsafe extern "C" fn release_listener(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<FilterCallback>()) });
}

pub(super) fn filter(reference: &Reference) -> Result<Arc<Filter>> {
    if !reference.has_class(FILTER.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let retained = reference.as_ptr().cast::<Filter>();
    unsafe { Arc::increment_strong_count(retained) };
    Ok(unsafe { Arc::from_raw(retained) })
}

pub(super) fn reference(filter: Arc<Filter>) -> Reference {
    unsafe {
        Reference::from_class_parts(
            Arc::into_raw(filter).cast(),
            retain_filter,
            release_filter,
            FILTER.identity(),
        )
    }
}

/// # Safety
/// Both callback sources have their declared thread affordances and output is writable.
// API: C:android.widget.Filter#<init>(), M:android.widget.Filter#performFiltering(CharSequence), M:android.widget.Filter#publishResults(CharSequence,android.widget.Filter.FilterResults)
#[no_mangle]
pub unsafe extern "C" fn native_filter_sdk_new(
    declaration: &abi::FilterDeclaration,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let handler = Handler::new_current()?;
        let publisher =
            OwnerLocalValue::bind((declaration.publisher.clone(), declaration.publish), None)
                .map_err(|_| CallbackFailure::new(LooperError::WrongThread))?;
        let owner = Arc::new(AppFilter {
            worker: declaration.worker.clone(),
            perform: declaration.perform,
            result_string: declaration.result_string,
            publisher,
        });
        unsafe { output.write(reference(Filter::with_result_handler(owner, handler))) };
        Ok(())
    })())
}

fn listener(reference: &Reference, handler: &Handler) -> Result<Arc<FilterCallback>> {
    if !reference.has_class(LISTENER.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let pointer = reference.as_ptr().cast::<FilterCallback>();
    if !handler.is_same_looper(&unsafe { &*pointer }.handler) {
        return Err(CallbackFailure::new(LooperError::WrongThread));
    }
    unsafe { Arc::increment_strong_count(pointer) };
    Ok(unsafe { Arc::from_raw(pointer) })
}

/// # Safety
/// The original ArrayAdapter and writable Context result remain live through return.
// API: M:android.widget.ArrayAdapter#getContext()
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_context(
    reference: &Reference,
    output: *mut ConstructorContext,
) -> *mut c_void {
    finish((|| {
        let context = array_adapter(reference)?.context().clone();
        let object = context.retained_context()?;
        unsafe {
            output.write(constructor_context::for_inflation(context, object));
        }
        Ok(())
    })())
}

/// # Safety
/// The original ArrayAdapter and writable Filter result remain live through return.
// API: M:android.widget.ArrayAdapter#getFilter()
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_filter(
    adapter: &Reference,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let filter = array_adapter(adapter)?
            .get_filter()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { output.write(reference(filter)) };
        Ok(())
    })())
}

/// # Safety
/// The original Filter, APP callback and result slot are live on the result Looper.
// API: M:android.widget.Filter.FilterListener#onFilterComplete(int)
#[no_mangle]
pub unsafe extern "C" fn native_filter_sdk_listener(
    reference: &Reference,
    instance: &Reference,
    callback: abi::FilterCompleted,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let owner = filter(reference)?;
        let handler = owner.result_handler();
        if !handler.is_current_thread() {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        let callback = OwnerLocalValue::bind((instance.clone(), callback), None)
            .map_err(|_| CallbackFailure::new(LooperError::WrongThread))?;
        let lease = Arc::new(FilterCallback {
            handler: handler.clone(),
            callback,
        });
        unsafe {
            output.write(Reference::from_class_parts(
                Arc::into_raw(lease).cast(),
                retain_listener,
                release_listener,
                LISTENER.identity(),
            ));
        }
        Ok(())
    })())
}

/// # Safety
/// The original Filter, nullable text and optional result listener are valid input loans.
// API: M:android.widget.Filter#filter(CharSequence), M:android.widget.Filter#filter(CharSequence,android.widget.Filter.FilterListener)
#[no_mangle]
pub unsafe extern "C" fn native_filter_sdk_submit(
    reference: &Reference,
    constraint: Option<&Reference>,
    completed: Option<&Reference>,
) -> *mut c_void {
    finish((|| {
        let filter = filter(reference)?;
        let constraint = constraint
            .map(|text| unsafe { native_spannable::sdk::acquire(text) })
            .transpose()?;
        let listener = completed
            .map(|value| listener(value, filter.result_handler()))
            .transpose()?
            .map(|listener| listener as Arc<dyn FilterListener>);
        filter.filter_with_listener(constraint.as_ref().map(|value| value.text()), listener)
    })())
}

/// # Safety
/// The original filter, nullable Object and nullable output storage are live through return.
// API: M:android.widget.Filter#convertResultToString(Object)
#[no_mangle]
pub unsafe extern "C" fn native_filter_sdk_result_string(
    reference: &Reference,
    value: Option<&Object>,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let text = filter(reference)?.convert_result_to_string(value)?;
        unsafe {
            present.write(text.is_some());
            if let Some(text) = text {
                output.write(native_spannable::sdk::reference(text));
            }
        }
        Ok(())
    })())
}
