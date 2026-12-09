// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/HeaderViewListAdapter.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/WrapperListAdapter.java
//   Copyright (C) 2008 The Android Open Source Project

//! Safe SDK access to the original mutable fixed rows and their adapter.
#![deny(unsafe_op_in_unsafe_fn)]

use super::{
    abi, check, receive, receive_item, Filter, Item, ItemValue, ListAdapter, View, ViewResult,
};
use crate::ViewObjectResult;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// An original ListView.FixedViewInfo record shared with its adapter.
#[derive(Clone)]
pub struct FixedViewInfo(Reference);

impl Default for FixedViewInfo {
    fn default() -> Self {
        Self::new()
    }
}

impl FixedViewInfo {
    /// Creates a nonselectable record with null View and data fields.
    pub fn new() -> Self {
        let mut output = MaybeUninit::uninit();
        unsafe {
            native_fixed_view_info_sdk_new(output.as_mut_ptr());
            Self(output.assume_init())
        }
    }

    /// Returns the retained View on its owning Looper.
    pub fn view(&self) -> Result<Option<ViewResult>> {
        optional(|present, output| unsafe {
            native_fixed_view_info_sdk_view(&self.0, present, output)
        })
        .map(|value| value.map(ViewResult::from_owned))
    }

    /// Sets the original nullable View on that View's owning Looper.
    pub fn set_view(&self, view: Option<&View<'_>>) -> Result<()> {
        check(unsafe {
            native_fixed_view_info_sdk_set(&self.0, 0, view.map(View::as_reference), None, false)
        })
    }

    /// Returns the original nullable data associated with the row.
    pub fn data(&self) -> Result<Option<ItemValue>> {
        receive_item(|kind, output| unsafe {
            native_fixed_view_info_sdk_data(&self.0, kind, output)
        })
    }

    /// Replaces the row data used by adapters that share this record.
    pub fn set_data(&self, data: Option<Item<'_>>) -> Result<()> {
        let data = Item::abi(data);
        check(unsafe { native_fixed_view_info_sdk_set(&self.0, 1, None, Some(&data), false) })
    }

    /// Returns the current selectability of this row.
    pub fn is_selectable(&self) -> Result<bool> {
        receive(|output| unsafe { native_fixed_view_info_sdk_selectable(&self.0, output) })
    }

    /// Changes the current row flag without recomputing an adapter's cached aggregate.
    pub fn set_selectable(&self, selectable: bool) -> Result<()> {
        check(unsafe { native_fixed_view_info_sdk_set(&self.0, 2, None, None, selectable) })
    }
}

/// The original mutable ArrayList of nullable fixed-row records.
#[derive(Clone)]
pub struct FixedViewInfos(Reference);

impl Default for FixedViewInfos {
    fn default() -> Self {
        Self::new()
    }
}

impl FixedViewInfos {
    /// Creates an empty ArrayList to share with one or more header or footer adapters.
    pub fn new() -> Self {
        let mut output = MaybeUninit::uninit();
        unsafe {
            native_fixed_view_infos_sdk_new(output.as_mut_ptr());
            Self(output.assume_init())
        }
    }

    /// Returns the current list size.
    pub fn count(&self) -> Result<i32> {
        receive(|output| unsafe { native_fixed_view_infos_sdk_count(&self.0, output) })
    }

    /// Reads the original nullable record at this position.
    pub fn get(&self, position: i32) -> Result<Option<FixedViewInfo>> {
        self.at(abi::SourceOperation::Get, position, None)
    }

    /// Inserts a nullable record at the given position.
    pub fn insert(&self, position: i32, row: Option<&FixedViewInfo>) -> Result<()> {
        self.at(abi::SourceOperation::Insert, position, row)
            .map(|_| ())
    }

    /// Replaces and returns the record at the given position.
    pub fn replace(
        &self,
        position: i32,
        row: Option<&FixedViewInfo>,
    ) -> Result<Option<FixedViewInfo>> {
        self.at(abi::SourceOperation::Replace, position, row)
    }

    /// Removes and returns the record at the given position.
    pub fn remove(&self, position: i32) -> Result<Option<FixedViewInfo>> {
        self.at(abi::SourceOperation::Remove, position, None)
    }

    fn at(
        &self,
        operation: abi::SourceOperation,
        position: i32,
        row: Option<&FixedViewInfo>,
    ) -> Result<Option<FixedViewInfo>> {
        optional(|present, output| unsafe {
            native_fixed_view_infos_sdk_at(
                &self.0,
                operation as u8,
                position,
                row.map(|row| &row.0),
                present,
                output,
            )
        })
        .map(|value| value.map(FixedViewInfo))
    }
}

/// An original HeaderViewListAdapter, including the retained fixed rows and wrapped adapter.
#[derive(Clone)]
pub struct HeaderViewListAdapter(ListAdapter);

impl HeaderViewListAdapter {
    /// Retains the same nullable header and footer lists and the original optional adapter.
    pub fn new(
        headers: Option<&FixedViewInfos>,
        footers: Option<&FixedViewInfos>,
        wrapped: Option<&ListAdapter>,
    ) -> Result<Self> {
        receive(|output| unsafe {
            native_header_view_adapter_sdk_new(
                headers.map(|rows| &rows.0),
                footers.map(|rows| &rows.0),
                wrapped.map(ListAdapter::as_reference),
                output,
            )
        })
        .map(|reference| Self(ListAdapter(reference)))
    }

    /// Borrows the same allocation through its ListAdapter API.
    pub fn as_list_adapter(&self) -> &ListAdapter {
        &self.0
    }

    /// Returns the current number of header rows.
    pub fn headers_count(&self) -> Result<i32> {
        self.counts().map(|[headers, _]| headers)
    }

    /// Returns the current number of footer rows.
    pub fn footers_count(&self) -> Result<i32> {
        self.counts().map(|[_, footers]| footers)
    }

    fn counts(&self) -> Result<[i32; 2]> {
        receive(|output| unsafe {
            native_header_view_adapter_sdk_counts(self.0.as_reference(), output)
        })
    }

    /// Removes the first header whose View is this same View, including null.
    pub fn remove_header(&self, view: Option<&View<'_>>) -> Result<bool> {
        self.remove(false, view)
    }

    /// Removes the first footer whose View is this same View, including null.
    pub fn remove_footer(&self, view: Option<&View<'_>>) -> Result<bool> {
        self.remove(true, view)
    }

    fn remove(&self, footer: bool, view: Option<&View<'_>>) -> Result<bool> {
        receive(|output| unsafe {
            native_header_view_adapter_sdk_remove(
                self.0.as_reference(),
                footer,
                view.map(View::as_reference),
                output,
            )
        })
    }

    /// Returns the original wrapped ListAdapter, if present.
    pub fn wrapped_adapter(&self) -> Result<Option<ListAdapter>> {
        self.wrapped(false).map(|value| value.map(ListAdapter))
    }

    /// Returns the wrapped adapter's original Filter, if supported.
    pub fn filter(&self) -> Result<Option<Filter>> {
        self.wrapped(true)
            .map(|value| value.map(Filter::from_owner))
    }

    fn wrapped(&self, filter: bool) -> Result<Option<Reference>> {
        optional(|present, output| unsafe {
            native_header_view_adapter_sdk_wrapped(self.0.as_reference(), filter, present, output)
        })
    }
}

impl TryFrom<ListAdapter> for HeaderViewListAdapter {
    type Error = CallbackFailure;

    fn try_from(adapter: ListAdapter) -> Result<Self> {
        let adapter = Self(adapter);
        adapter.counts()?;
        Ok(adapter)
    }
}

fn optional<T>(invoke: impl FnOnce(*mut bool, *mut T) -> *mut c_void) -> Result<Option<T>> {
    let mut value = MaybeUninit::uninit();
    let present = receive(|present| invoke(present, value.as_mut_ptr()))?;
    Ok(present.then(|| unsafe { value.assume_init() }))
}

extern "C" {
    fn native_fixed_view_info_sdk_new(output: *mut Reference);
    fn native_fixed_view_info_sdk_set(
        info: &Reference,
        field: u8,
        view: Option<&Reference>,
        data: Option<&abi::Item>,
        selectable: bool,
    ) -> *mut c_void;
    fn native_fixed_view_info_sdk_view(
        info: &Reference,
        present: *mut bool,
        output: *mut ViewObjectResult,
    ) -> *mut c_void;
    fn native_fixed_view_info_sdk_data(
        info: &Reference,
        kind: *mut i32,
        output: *mut abi::ItemResult,
    ) -> *mut c_void;
    fn native_fixed_view_info_sdk_selectable(info: &Reference, output: *mut bool) -> *mut c_void;
    fn native_fixed_view_infos_sdk_new(output: *mut Reference);
    fn native_fixed_view_infos_sdk_count(rows: &Reference, output: *mut i32) -> *mut c_void;
    fn native_fixed_view_infos_sdk_at(
        rows: &Reference,
        operation: u8,
        position: i32,
        row: Option<&Reference>,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_header_view_adapter_sdk_new(
        headers: Option<&Reference>,
        footers: Option<&Reference>,
        wrapped: Option<&Reference>,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_header_view_adapter_sdk_counts(
        adapter: &Reference,
        output: *mut [i32; 2],
    ) -> *mut c_void;
    fn native_header_view_adapter_sdk_remove(
        adapter: &Reference,
        footer: bool,
        view: Option<&Reference>,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_header_view_adapter_sdk_wrapped(
        adapter: &Reference,
        filter: bool,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
}
