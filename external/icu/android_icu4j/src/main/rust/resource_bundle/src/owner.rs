// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUResourceBundle's unique node/cache owner, linked once in the original
//! shared ICU module. Its concrete loader calls the ULocale and Reader C owners.
#![allow(missing_docs)]
mod alias;
mod available;
mod fallback_data;
mod loader;
mod loading;
mod lookup;
mod nodes;
mod parent_locale;
mod result;
mod values;

use native_icu_resource_bundle_abi::{Bytes, Failure, Ints, Query, Span, Strings, Text, View};
use nodes::Node;
use result::Outcome;
use std::ffi::c_void;

#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_find(
    node: *const c_void,
    key: *const u16,
    length: usize,
    mode: u8,
) -> *mut c_void {
    let mut outcome = Outcome::new();
    let result = loader::BundleLoader {
        outcome: &mut outcome,
    }
    .find(node.cast(), std::slice::from_raw_parts(key, length), mode);
    outcome.finish(result);
    Box::into_raw(Box::new(outcome)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_at_index(
    node: *const c_void,
    index: i32,
) -> *mut c_void {
    let mut outcome = Outcome::new();
    let result = loader::BundleLoader {
        outcome: &mut outcome,
    }
    .at_index(node.cast(), index);
    outcome.finish(result);
    Box::into_raw(Box::new(outcome)).cast()
}

#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_all_items(
    node: *const c_void,
    path: *const u16,
    length: usize,
    context: *mut c_void,
    sink: native_icu_resource_bundle_abi::Sink,
) -> *mut c_void {
    let mut outcome = Outcome::new();
    let result = loader::BundleLoader {
        outcome: &mut outcome,
    }
    .all_items(
        node.cast(),
        std::slice::from_raw_parts(path, length),
        context,
        sink,
    );
    outcome.finish(result);
    Box::into_raw(Box::new(outcome)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_locale_id(
    node: *const c_void,
    context: *mut c_void,
    receive: Text,
) {
    let locale = &(*node.cast::<Node>()).whole.locale;
    receive(context, locale.as_ptr(), locale.len());
}

#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_open(
    name: *const u16,
    length: usize,
    kind: u8,
) -> *mut c_void {
    let base = loader::base();
    native_icu_bundle_open_in(base.as_ptr(), base.len(), name, length, kind)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_open_in(
    base: *const u16,
    base_length: usize,
    name: *const u16,
    length: usize,
    kind: u8,
) -> *mut c_void {
    let mut outcome = Outcome::new();
    let result = loader::BundleLoader {
        outcome: &mut outcome,
    }
    .open(
        std::slice::from_raw_parts(base, base_length),
        std::slice::from_raw_parts(name, length),
        loader::open_type(kind),
    );
    outcome.finish(result);
    Box::into_raw(Box::new(outcome)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_get(
    node: *const c_void,
    key: *const u16,
    length: usize,
) -> *mut c_void {
    let mut outcome = Outcome::new();
    let result = loader::BundleLoader {
        outcome: &mut outcome,
    }
    .get(node.cast(), std::slice::from_raw_parts(key, length));
    outcome.finish(result);
    Box::into_raw(Box::new(outcome)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_index(node: *const c_void, index: i32) -> *mut c_void {
    let mut outcome = Outcome::new();
    let result = loader::BundleLoader {
        outcome: &mut outcome,
    }
    .index(node.cast(), index);
    outcome.finish(result);
    Box::into_raw(Box::new(outcome)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_get_with_fallback(
    node: *const c_void,
    path: *const u16,
    length: usize,
) -> *mut c_void {
    let mut outcome = Outcome::new();
    let result = loader::BundleLoader {
        outcome: &mut outcome,
    }
    .get_path(node.cast(), std::slice::from_raw_parts(path, length));
    outcome.finish(result);
    Box::into_raw(Box::new(outcome)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_string_with_fallback(
    node: *const c_void,
    path: *const u16,
    length: usize,
    required: bool,
) -> *mut c_void {
    let mut outcome = Outcome::new();
    let result = loader::BundleLoader {
        outcome: &mut outcome,
    }
    .string_path(
        node.cast(),
        std::slice::from_raw_parts(path, length),
        required,
    );
    match result {
        Ok(text) => outcome.text = text,
        Err(error) => outcome.error = Some(error),
    }
    Box::into_raw(Box::new(outcome)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_path_text(
    result: *const c_void,
    context: *mut c_void,
    receive: Text,
) -> bool {
    if let Some(text) = &(*result.cast::<Outcome>()).text {
        receive(context, text.as_ptr(), text.len());
        true
    } else {
        false
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_take(result: *mut c_void) -> *const c_void {
    (*result.cast::<Outcome>()).take_node().cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_take_data_error(result: *mut c_void) -> *mut c_void {
    (*result.cast::<Outcome>()).take_data_error()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_result_drained(result: *const c_void) -> bool {
    (*result.cast::<Outcome>()).drained()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_key(
    node: *const c_void,
    context: *mut c_void,
    receive: Text,
) -> bool {
    let node = node.cast::<Node>();
    if nodes::container(node).is_null() {
        true
    } else {
        receive(context, (*node).key.as_ptr(), (*node).key.len());
        false
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_view(result: *const c_void, output: *mut View) {
    use lookup::Error;
    let result = &*result.cast::<Outcome>();
    let span = |text: &[u16]| Span {
        data: text.as_ptr(),
        length: text.len(),
    };
    let mut view = View {
        code: 0,
        detail: 0,
        arg0: 0,
        arg1: 0,
        arg2: 0,
        node: result.node.cast(),
        source: std::ptr::null(),
        message: span(&[]),
        class_name: span(&[]),
        key: span(&[]),
        key_is_null: true,
    };
    match &result.error {
        None => {}
        Some(Error::Missing {
            message,
            class_name,
            key,
        }) => {
            view.code = 1;
            view.message = span(message);
            view.class_name = span(class_name);
            if let Some(key) = key {
                view.key = span(key);
                view.key_is_null = false;
            }
        }
        Some(Error::Value(error)) => {
            view.code = 2;
            view.detail = match error {
                values::Error::TypeMismatch => 1,
                values::Error::IndexOutOfBounds => 2,
                values::Error::NumberFormat(value) => {
                    view.message = span(value);
                    3
                }
                values::Error::InvalidFormat => 4,
                values::Error::UnknownType => 5,
                values::Error::Reader { code, detail } => {
                    view.arg0 = *code;
                    view.arg1 = *detail;
                    6
                }
                values::Error::Allocation => 7,
            };
        }
        Some(Error::Alias(error)) => {
            view.code = 3;
            view.detail = match error {
                alias::Error::CircularReference => 1,
                alias::Error::Substring { begin, end, length } => {
                    view.arg0 = *begin;
                    view.arg1 = *end;
                    view.arg2 = *length;
                    2
                }
                alias::Error::Allocation => 3,
            };
        }
        Some(Error::ReaderOpen(result)) => {
            view.code = 4;
            view.source = *result;
        }
        Some(Error::ULocale(result)) => {
            view.code = 5;
            view.source = *result;
        }
        Some(Error::SinkStopped) => view.code = 6,
    }
    *output = view;
}

fn query(value: Result<i32, values::Error>) -> Query {
    let (code, detail, value) = match value {
        Ok(value) => (0, 0, value),
        Err(values::Error::TypeMismatch) => (1, 0, 0),
        Err(values::Error::Reader { code, detail }) => (code, detail, 0),
        Err(values::Error::Allocation) => (4, 0, 0),
        // These non-Reader failures arise in lookup/construct, not the value
        // queries below. They are transported by Outcome at those entry points.
        Err(_) => unreachable!("node value query cannot create lookup/constructor errors"),
    };
    Query {
        code,
        detail,
        value,
    }
}

#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_retain(node: *const c_void) {
    nodes::retain(node.cast());
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_release(node: *const c_void) -> *mut c_void {
    Box::into_raw(Box::new(Outcome::for_node_release(node.cast()))).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    match (*result.cast::<Outcome>()).cleanup_next() {
        Some(value) => {
            *failure = value;
            true
        }
        None => false,
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_result_release(result: *mut c_void) -> bool {
    let result = result.cast::<Outcome>();
    if !(*result).drained() {
        return false;
    }
    (*result).release_opens();
    drop(Box::from_raw(result));
    true
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_type(node: *const c_void) -> i32 {
    (*node.cast::<Node>()).view().kind()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_size(node: *const c_void) -> Query {
    query((*node.cast::<Node>()).view().size())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_int(node: *const c_void) -> Query {
    query((*node.cast::<Node>()).view().int())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_string(
    node: *const c_void,
    context: *mut c_void,
    receive: Text,
) -> Query {
    query((*node.cast::<Node>()).string().map(|value| {
        receive(context, value.as_ptr(), value.len());
        0
    }))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_strings(
    node: *const c_void,
    context: *mut c_void,
    receive: Strings,
) -> Query {
    query((*node.cast::<Node>()).view().string_array().map(|values| {
        for (index, value) in values.iter().enumerate() {
            receive(context, index, values.len(), value.as_ptr(), value.len());
        }
        values.len() as i32
    }))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_vector(
    node: *const c_void,
    context: *mut c_void,
    receive: Ints,
) -> Query {
    query((*node.cast::<Node>()).view().vector().map(|value| {
        receive(context, value.as_ptr(), value.len());
        0
    }))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_bundle_binary(
    node: *const c_void,
    context: *mut c_void,
    receive: Bytes,
) -> Query {
    query((*node.cast::<Node>()).view().binary().map(|value| {
        receive(context, value.as_ptr(), value.len());
        0
    }))
}
