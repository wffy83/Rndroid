// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ICUResourceBundle's internal node/result boundary. Runtime linkage must bind
//! the original Bundle/ULocale owners in the shared ICU module, never a resolver stub.
#![allow(missing_docs)]
pub use native_icu_resource_reader_abi::{Bytes, Failure, Ints, Query, ResourceValue, Text};
use std::ffi::c_void;
pub type Strings = unsafe extern "C" fn(*mut c_void, usize, usize, *const u16, usize);
/// Original synchronous Sink.put. False stops traversal at the caller's original
/// error, which the caller retains in context; Bundle code 6 is only a transport flag.
pub type Sink = unsafe extern "C" fn(*mut c_void, *const u16, usize, ResourceValue, bool) -> bool;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Span {
    pub data: *const u16,
    pub length: usize,
}
#[repr(C)]
pub struct View {
    /// 0 success; 1 MissingResource; 2 value error; 3 alias error;
    /// 4 original Reader Open; 5 original ULocale result. Source pointers borrow
    /// the original owner result, not flattened or inferred exception messages.
    pub code: i32,
    pub detail: i32,
    pub arg0: i32,
    pub arg1: i32,
    pub arg2: i32,
    pub node: *const c_void,
    pub source: *const c_void,
    pub message: Span,
    pub class_name: Span,
    pub key: Span,
    pub key_is_null: bool,
}
#[repr(C)]
pub struct LocaleNamesView {
    /// 0 success; 1 original ICUBinary FileData; 2 original Bundle View;
    /// 3 original ReaderValue query; 4 original ICUConfig View.
    pub code: i32,
    pub query_code: i32,
    pub detail: i32,
    pub source: *const c_void,
    /// Immutable shared set, borrowed while this result lives.
    pub set: *const c_void,
    pub size: usize,
}
extern "C" {
    pub fn native_icu_bundle_full_locale_names(base: *const u16, length: usize) -> *mut c_void;
    pub fn native_icu_bundle_locale_names_view(result: *const c_void, output: *mut LocaleNamesView);
    pub fn native_icu_bundle_locale_set_contains(
        set: *const c_void,
        name: *const u16,
        length: usize,
    ) -> bool;
    pub fn native_icu_bundle_locale_names_take_data_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_bundle_locale_names_cleanup_next(
        result: *mut c_void,
        failure: *mut Failure,
    ) -> bool;
    pub fn native_icu_bundle_locale_names_release(result: *mut c_void) -> bool;
    pub fn native_icu_bundle_locale_names_drained(result: *const c_void) -> bool;
    /// Original nullable queries: 0 findTopLevel(key), 1 at(key) (table only),
    /// 2 findWithFallback(path). Errors, including alias errors, are not caught.
    pub fn native_icu_bundle_find(
        node: *const c_void,
        key: *const u16,
        length: usize,
        mode: u8,
    ) -> *mut c_void;
    /// Original local handleGet(index), without parent fallback.
    pub fn native_icu_bundle_at_index(node: *const c_void, index: i32) -> *mut c_void;
    pub fn native_icu_bundle_all_items(
        node: *const c_void,
        path: *const u16,
        length: usize,
        context: *mut c_void,
        sink: Sink,
    ) -> *mut c_void;
    /// Borrow the actual resource bundle locale ID (not the requested locale).
    pub fn native_icu_bundle_locale_id(node: *const c_void, context: *mut c_void, receive: Text);
    /// Selected ICU_BASE_NAME namespace. OpenType 0 DefaultRoot, 1 Root, 2 Only, 3 Direct.
    pub fn native_icu_bundle_open(locale: *const u16, length: usize, open_type: u8) -> *mut c_void;
    /// Original ICU_BASE_NAME or slash-separated data subdirectory, same OpenType.
    pub fn native_icu_bundle_open_in(
        base: *const u16,
        base_length: usize,
        locale: *const u16,
        length: usize,
        open_type: u8,
    ) -> *mut c_void;
    pub fn native_icu_bundle_get(
        node: *const c_void,
        key: *const u16,
        length: usize,
    ) -> *mut c_void;
    pub fn native_icu_bundle_index(node: *const c_void, index: i32) -> *mut c_void;
    pub fn native_icu_bundle_get_with_fallback(
        node: *const c_void,
        path: *const u16,
        length: usize,
    ) -> *mut c_void;
    /// required=false is findStringWithFallback (null on absence, marker returned verbatim).
    /// required=true is getStringWithFallback (absence/marker are original MissingResource).
    /// Same original Outcome error and explicit cleanup contract; no output node.
    pub fn native_icu_bundle_string_with_fallback(
        node: *const c_void,
        path: *const u16,
        length: usize,
        required: bool,
    ) -> *mut c_void;
    /// Borrow the successful string-path result, returning false for a normal null result.
    pub fn native_icu_bundle_path_text(
        result: *const c_void,
        context: *mut c_void,
        receive: Text,
    ) -> bool;
    pub fn native_icu_bundle_view(result: *const c_void, view: *mut View);
    pub fn native_icu_bundle_take(result: *mut c_void) -> *const c_void;
    pub fn native_icu_bundle_take_data_error(result: *mut c_void) -> *mut c_void;
    pub fn native_icu_bundle_result_drained(result: *const c_void) -> bool;
    /// True is original null root key; otherwise invokes the synchronous callback.
    pub fn native_icu_bundle_key(node: *const c_void, context: *mut c_void, receive: Text) -> bool;
    /// Every node argument is a live reference retained throughout the call.
    pub fn native_icu_bundle_retain(node: *const c_void);
    /// Consumes the node reference; drain and destroy the returned cleanup result.
    pub fn native_icu_bundle_release(node: *const c_void) -> *mut c_void;
    pub fn native_icu_bundle_cleanup_next(result: *mut c_void, failure: *mut Failure) -> bool;
    /// False leaves the result intact, including any original error metadata.
    pub fn native_icu_bundle_result_release(result: *mut c_void) -> bool;
    pub fn native_icu_bundle_type(node: *const c_void) -> i32;
    pub fn native_icu_bundle_size(node: *const c_void) -> Query;
    pub fn native_icu_bundle_int(node: *const c_void) -> Query;
    /// Query codes retain Reader's 0 normal / 1 type / 2 buffer / 3 format / 4 allocation.
    /// All callbacks are synchronous and borrow storage only for the call.
    pub fn native_icu_bundle_string(
        node: *const c_void,
        context: *mut c_void,
        receive: Text,
    ) -> Query;
    /// Validate the entire array before callbacks; aliases are not string-array members.
    pub fn native_icu_bundle_strings(
        node: *const c_void,
        context: *mut c_void,
        receive: Strings,
    ) -> Query;
    pub fn native_icu_bundle_vector(
        node: *const c_void,
        context: *mut c_void,
        receive: Ints,
    ) -> Query;
    pub fn native_icu_bundle_binary(
        node: *const c_void,
        context: *mut c_void,
        receive: Bytes,
    ) -> Query;
}
