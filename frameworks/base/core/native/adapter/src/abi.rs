// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same-version SDK loans for the original adapter object and row callbacks.

use super::CallbackView;
use native_application_abi::{Reference, SharedReference};
use native_object_sdk::Object;
use std::{ffi::c_void, mem::MaybeUninit};

#[repr(C)]
pub(crate) struct Item {
    pub object: *const Object,
    pub text: *const Reference,
    pub utf16: *const u16,
    pub utf16_len: usize,
}

#[repr(C)]
pub(crate) struct ItemResult {
    pub object: MaybeUninit<Object>,
    pub text: MaybeUninit<Reference>,
}

pub(super) type CompareItems =
    unsafe extern "C" fn(*mut c_void, &Item, &Item, *mut i32) -> *mut c_void;

#[repr(u32)]
pub(super) enum AdapterRead {
    Count = 0,
    ItemId,
    StableIds,
    AllEnabled,
    Enabled,
    ViewType,
    ViewTypeCount,
    Empty,
}

#[repr(u8)]
pub(super) enum SourceKind {
    List,
    Fixed,
    AutofillOptions,
}

#[repr(u8)]
pub(super) enum SourceOperation {
    Get,
    Replace,
    Insert,
    Remove,
}

pub(super) type ItemReceiver = unsafe extern "C" fn(*mut c_void, &Item) -> *mut c_void;
pub(super) type FilterCompleted = unsafe extern "C" fn(*const c_void, i32) -> *mut c_void;
pub(super) type DataSetEvent = unsafe extern "C" fn(*const c_void, bool) -> *mut c_void;

#[repr(C)]
pub(crate) struct RecyclerListener {
    pub instance: Reference,
    pub scrap: unsafe extern "C" fn(*const c_void, &CallbackView) -> *mut c_void,
}

pub(crate) type ReclaimedView = unsafe extern "C" fn(*mut c_void, CallbackView) -> *mut c_void;

#[derive(Clone)]
#[repr(C)]
pub(super) struct BaseAdapter {
    pub instance: Reference,
    pub read: unsafe extern "C" fn(*const c_void, u32, i32, *mut i64) -> *mut c_void,
    pub item: unsafe extern "C" fn(*const c_void, i32, *mut c_void, ItemReceiver) -> *mut c_void,
    pub view: unsafe extern "C" fn(
        *const c_void,
        i32,
        *const CallbackView,
        *const CallbackView,
        bool,
        *mut bool,
        *mut Reference,
    ) -> *mut c_void,
    pub get_filter: Option<GetFilter>,
}

pub(super) type GetFilter =
    unsafe extern "C" fn(*const c_void, *mut bool, *mut Reference) -> *mut c_void;

#[repr(C)]
pub(super) struct FilterResult {
    pub count: i32,
    has_values: bool,
    values: MaybeUninit<Object>,
}

impl FilterResult {
    pub fn new(count: i32, values: Option<Object>) -> Self {
        Self {
            count,
            has_values: values.is_some(),
            values: values.map_or_else(MaybeUninit::uninit, MaybeUninit::new),
        }
    }

    pub fn take_values(&mut self) -> Option<Object> {
        std::mem::take(&mut self.has_values).then(|| unsafe { self.values.assume_init_read() })
    }
}

impl Drop for FilterResult {
    fn drop(&mut self) {
        drop(self.take_values());
    }
}

#[repr(C)]
pub(super) struct FilterDeclaration {
    pub worker: SharedReference,
    pub publisher: Reference,
    pub perform: FilterPerform,
    pub publish: FilterPublish,
    pub result_string: Option<FilterResultString>,
}

pub(super) type FilterPerform = unsafe extern "C" fn(
    *const c_void,
    *const u16,
    usize,
    *mut bool,
    *mut FilterResult,
) -> *mut c_void;
pub(super) type FilterPublish =
    unsafe extern "C" fn(*const c_void, *const u16, usize, *mut FilterResult) -> *mut c_void;
pub(super) type FilterResultString =
    unsafe extern "C" fn(*const c_void, Option<&Object>, *mut bool, *mut Reference) -> *mut c_void;

#[repr(C)]
pub(crate) struct ItemListener {
    pub instance: Reference,
    pub invoke: Invoke,
}

#[derive(Clone)]
#[repr(C)]
pub(crate) struct ItemListenerResult {
    pub reference: Reference,
    pub identity: usize,
}

pub(crate) type Invoke = unsafe extern "C" fn(
    *const c_void,
    &CallbackView,
    *const CallbackView,
    i32,
    i64,
    bool,
    *mut bool,
) -> *mut c_void;

pub(super) type SectionReceiver =
    unsafe extern "C" fn(output: *mut c_void, values: *const Item, count: usize) -> *mut c_void;

pub(super) type SectionIndex = unsafe extern "C" fn(*const c_void, i32, *mut i32) -> *mut c_void;

#[repr(C)]
pub(super) struct SectionIndexer {
    pub instance: Reference,
    pub sections: unsafe extern "C" fn(*const c_void, *mut c_void, SectionReceiver) -> *mut c_void,
    pub position_for_section: SectionIndex,
    pub section_for_position: SectionIndex,
}
