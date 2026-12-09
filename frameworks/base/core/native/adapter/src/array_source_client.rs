// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe APP access to the data retained by the original ArrayAdapter constructors.
#![deny(unsafe_op_in_unsafe_fn)]

use super::{abi, check, receive, receive_item, ArrayAdapter, Item, ItemValue, ListAdapter};
use crate::ConstructorContext;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_spannable_client::CharSequence;
use std::{ffi::c_void, ptr};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// The same mutable ArrayList or fixed array supplied to one or more adapters.
#[derive(Clone)]
pub struct AdapterItems(Reference);

impl AdapterItems {
    /// Creates an original mutable ArrayList containing the supplied nullable values.
    pub fn list<'a>(items: impl IntoIterator<Item = Option<Item<'a>>>) -> Result<Self> {
        Self::construct(items, abi::SourceKind::List)
    }

    /// Creates a fixed-size array whose elements remain replaceable by the caller.
    pub fn array<'a>(items: impl IntoIterator<Item = Option<Item<'a>>>) -> Result<Self> {
        Self::construct(items, abi::SourceKind::Fixed)
    }

    fn construct<'a>(
        items: impl IntoIterator<Item = Option<Item<'a>>>,
        kind: abi::SourceKind,
    ) -> Result<Self> {
        let descriptors: Vec<_> = items.into_iter().map(Item::abi).collect();
        receive(|output| unsafe {
            native_array_adapter_items_sdk_new(
                kind as u8,
                descriptors.as_ptr(),
                descriptors.len(),
                output,
            )
        })
        .map(Self)
    }

    /// Returns the current size, including null items.
    pub fn count(&self) -> Result<i32> {
        receive(|output| unsafe { native_array_adapter_items_sdk_count(&self.0, output) })
    }

    /// Returns the same nullable element at this position.
    pub fn item(&self, position: i32) -> Result<Option<ItemValue>> {
        self.at(abi::SourceOperation::Get, position, None)
    }

    /// Replaces the same element seen by the adapter and returns the previous value.
    pub fn replace(&self, position: i32, item: Option<Item<'_>>) -> Result<Option<ItemValue>> {
        self.at(
            abi::SourceOperation::Replace,
            position,
            Some(&Item::abi(item)),
        )
    }

    /// Inserts a mutable-list item. A fixed array rejects a size change.
    pub fn insert(&self, position: i32, item: Option<Item<'_>>) -> Result<()> {
        let item = Item::abi(item);
        check(unsafe {
            native_array_adapter_items_sdk_at(
                &self.0,
                abi::SourceOperation::Insert as u8,
                position,
                Some(&item),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        })
    }

    /// Removes a mutable-list item and returns it. A fixed array rejects a size change.
    pub fn remove(&self, position: i32) -> Result<Option<ItemValue>> {
        self.at(abi::SourceOperation::Remove, position, None)
    }

    fn at(
        &self,
        operation: abi::SourceOperation,
        position: i32,
        value: Option<&abi::Item>,
    ) -> Result<Option<ItemValue>> {
        receive_item(|kind, output| unsafe {
            native_array_adapter_items_sdk_at(
                &self.0,
                operation as u8,
                position,
                value,
                kind,
                output,
            )
        })
    }
}

/// Strong handle to the original mutable, fixed-size `CharSequence[]`.
#[derive(Clone)]
pub struct AutofillOptions(AdapterItems);

impl AutofillOptions {
    /// Creates the array used by `BaseAdapter.setAutofillOptions`.
    pub fn new<'a>(options: impl IntoIterator<Item = Option<&'a CharSequence>>) -> Result<Self> {
        let items = options.into_iter().map(|value| value.map(Item::Text));
        AdapterItems::construct(items, abi::SourceKind::AutofillOptions).map(Self)
    }

    pub(super) fn from_owned(reference: Reference) -> Self {
        Self(AdapterItems(reference))
    }

    pub(super) fn as_reference(&self) -> &Reference {
        &self.0 .0
    }

    /// Checks whether two handles refer to the same array, including empty arrays.
    pub fn is_same_array(&self, other: &Self) -> bool {
        self.as_reference().as_ptr() == other.as_reference().as_ptr()
    }

    /// Returns the fixed length, including null elements.
    pub fn count(&self) -> Result<i32> {
        self.0.count()
    }

    /// Returns the original nullable element at this index.
    pub fn item(&self, index: i32) -> Result<Option<CharSequence>> {
        Self::text(self.0.item(index)?)
    }

    /// Replaces a slot in the original array and returns its former value.
    pub fn replace(&self, index: i32, value: Option<&CharSequence>) -> Result<Option<CharSequence>> {
        Self::text(self.0.replace(index, value.map(Item::Text))?)
    }

    fn text(item: Option<ItemValue>) -> Result<Option<CharSequence>> {
        match item {
            Some(ItemValue::Text(text)) => Ok(Some(text)),
            Some(ItemValue::Object(_)) => Err(native_throwable_sdk::class_cast_message(None)),
            None => Ok(None),
        }
    }
}

impl ArrayAdapter {
    /// Retains the supplied initial ArrayList or array. A null List is kept null.
    /// Changes made through `items` are visible until the original Filter replaces the source.
    pub fn from_items(
        context: &ConstructorContext,
        row_layout: u32,
        text_view_id: i32,
        items: Option<&AdapterItems>,
    ) -> Result<Self> {
        receive(|output| unsafe {
            native_array_adapter_sdk_from_items(
                context,
                row_layout,
                text_view_id,
                items.map(|items| &items.0),
                output,
            )
        })
        .map(|reference| Self(ListAdapter(reference)))
    }
}

extern "C" {
    fn native_array_adapter_items_sdk_new(
        kind: u8,
        items: *const abi::Item,
        count: usize,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_array_adapter_items_sdk_count(source: &Reference, output: *mut i32) -> *mut c_void;
    fn native_array_adapter_items_sdk_at(
        source: &Reference,
        operation: u8,
        position: i32,
        value: Option<&abi::Item>,
        kind: *mut i32,
        output: *mut abi::ItemResult,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_from_items(
        context: &ConstructorContext,
        layout: u32,
        text_view_id: i32,
        source: Option<&Reference>,
        output: *mut Reference,
    ) -> *mut c_void;
}
