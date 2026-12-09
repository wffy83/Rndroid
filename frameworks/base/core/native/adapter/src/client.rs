// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ArrayAdapter.java
//   Copyright (C) 2006 The Android Open Source Project

//! Safe Adapter and ArrayAdapter SDK capabilities.
#![deny(unsafe_op_in_unsafe_fn)]

use crate::{
    list_view::ListView, ConstructorContext, View, ViewObjectResult as CallbackView, ViewResult,
};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_object_sdk::Object;
use native_spannable_client::CharSequence;
use native_system_resources_client::Theme;
use std::{cmp::Ordering, ffi::c_void, mem::MaybeUninit, ptr};

mod abi;
mod array_source_client;
mod base_adapter_client;
mod data_set_observer_client;
mod filter_client;
mod header_view_client;
pub(crate) use abi::{Item as ItemArgument, ItemListener, ItemResult, ReclaimedView, RecyclerListener};
mod listener_client;
mod section_indexer_client;
mod spinner_client;
pub use spinner_client::{Spinner, SpinnerAdapter, SpinnerMode};
pub use crate::list_view::{
    OnScrollAction, SCROLL_STATE_FLING, SCROLL_STATE_IDLE, SCROLL_STATE_TOUCH_SCROLL,
    TRANSCRIPT_MODE_ALWAYS_SCROLL, TRANSCRIPT_MODE_DISABLED, TRANSCRIPT_MODE_NORMAL,
};
pub use array_source_client::{AdapterItems, AutofillOptions};
pub use base_adapter_client::{BaseAdapter, BaseAdapterCallbacks, FilterableAdapter};
pub use data_set_observer_client::{DataSetChange, DataSetObserver};
pub use filter_client::{Filter, FilterListener, FilterResults};
pub use header_view_client::{FixedViewInfo, FixedViewInfos, HeaderViewListAdapter};
pub(crate) use listener_client::{install_click, install_selected};
pub use listener_client::{ItemClickAction, ItemClickListener, ItemLongClickAction, ItemLongClickListener,
    ItemSelectedAction, ItemSelectedListener};
pub use section_indexer_client::SectionIndexer;

/// The original nullable objects accepted by Android's generic adapter APIs.
pub enum Item<'a> {
    /// Original Object-capability value, with virtual equality and toString.
    Object(&'a Object),
    /// Original CharSequence, including a mutable or styled value.
    Text(&'a CharSequence),
    /// UTF-16 units of a plain Android String to create for the item.
    String(&'a [u16]),
}

impl Item<'_> {
    pub(crate) fn abi(item: Option<Self>) -> abi::Item {
        let mut value = abi::Item {
            object: ptr::null(),
            text: ptr::null(),
            utf16: ptr::null(),
            utf16_len: 0,
        };
        match item {
            Some(Self::Object(object)) => value.object = object,
            Some(Self::Text(text)) => value.text = text.as_reference(),
            Some(Self::String(text)) => {
                value.utf16 = text.as_ptr();
                value.utf16_len = text.len();
            }
            None => {}
        }
        value
    }
}

/// The same retained result of Adapter.getItem.
pub enum ItemValue {
    /// The original arbitrary object.
    Object(Object),
    /// The original text or styled value issued by the Framework text owner.
    Text(CharSequence),
}

/// The original ListAdapter allocation through its View and data interface.
#[derive(Clone)]
pub struct ListAdapter(Reference);

impl ListAdapter {
    pub(crate) fn as_reference(&self) -> &Reference {
        &self.0
    }

    /// Returns the current item count.
    pub fn count(&self) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe { native_list_adapter_sdk_count(&self.0, output) })
    }

    /// Returns the stable-ID declaration from the original adapter.
    pub fn has_stable_ids(&self) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe { native_list_adapter_sdk_has_stable_ids(&self.0, output) })
    }

    /// Returns the original row ID at the given position.
    pub fn item_id(&self, position: i32) -> Result<i64, CallbackFailure> {
        receive(|output| unsafe { native_list_adapter_sdk_item_id(&self.0, position, output) })
    }

    /// Returns the same original nullable adapter item.
    pub fn item(&self, position: i32) -> Result<Option<ItemValue>, CallbackFailure> {
        receive_item(|kind, value| unsafe {
            native_list_adapter_sdk_item(&self.0, position, kind, value)
        })
    }

    /// Returns whether a position is enabled in the original ListAdapter.
    pub fn is_enabled(&self, position: i32) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe { native_list_adapter_sdk_is_enabled(&self.0, position, output) })
    }

    /// Returns whether this original ListAdapter enables all its rows.
    pub fn are_all_items_enabled(&self) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe { native_list_adapter_sdk_are_all_items_enabled(&self.0, output) })
    }

    /// Returns the original recycling type for a row, including reserved negative types.
    pub fn item_view_type(&self, position: i32) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe {
            native_list_adapter_sdk_item_view_type(&self.0, position, output)
        })
    }

    /// Returns the number of recycling types supported by this adapter.
    pub fn view_type_count(&self) -> Result<i32, CallbackFailure> {
        receive(|output| unsafe { native_list_adapter_sdk_view_type_count(&self.0, output) })
    }

    /// Returns the original adapter's determination of its empty state.
    pub fn is_empty(&self) -> Result<bool, CallbackFailure> {
        receive(|output| unsafe { native_list_adapter_sdk_is_empty(&self.0, output) })
    }

    /// Returns the original nullable option array, retaining its mutable slots.
    pub fn autofill_options(&self) -> Result<Option<AutofillOptions>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let present = receive(|present| unsafe {
            native_list_adapter_sdk_autofill_options(&self.0, present, output.as_mut_ptr())
        })?;
        Ok(present.then(|| AutofillOptions::from_owned(unsafe { output.assume_init() })))
    }

    fn set_base_autofill_options(
        &self,
        options: Option<&AutofillOptions>,
    ) -> Result<(), CallbackFailure> {
        check(unsafe { native_base_adapter_sdk_set_autofill_options(
            &self.0, options.map(AutofillOptions::as_reference),
        ) })
    }

    /// Supplies a row, with an optional reusable row and actual ViewGroup parent.
    pub fn row(
        &self,
        position: i32,
        recycled: Option<&View<'_>>,
        parent: Option<&View<'_>>,
    ) -> Result<Option<ViewResult>, CallbackFailure> {
        adapter_row(&self.0, position, recycled, parent, false)
    }
}

fn adapter_row(
    adapter: &Reference,
    position: i32,
    recycled: Option<&View<'_>>,
    parent: Option<&View<'_>>,
    dropdown: bool,
) -> Result<Option<ViewResult>, CallbackFailure> {
    let mut output = MaybeUninit::uninit();
    let present = receive(|present| unsafe {
        native_list_adapter_sdk_view(
            adapter,
            position,
            recycled.map_or(ptr::null(), |view| view.as_reference()),
            parent.map_or(ptr::null(), |view| view.as_reference()),
            dropdown,
            present,
            output.as_mut_ptr(),
        )
    })?;
    // Only a present result initializes the owned View.
    Ok(present.then(|| ViewResult::from_owned(unsafe { output.assume_init() })))
}

pub(crate) fn receive_item(
    invoke: impl FnOnce(*mut i32, *mut ItemResult) -> *mut c_void,
) -> Result<Option<ItemValue>, CallbackFailure> {
    let mut result = ItemResult {
        object: MaybeUninit::uninit(),
        text: MaybeUninit::uninit(),
    };
    let kind = receive(|kind| invoke(kind, &mut result))?;
    // The provider initializes precisely the field selected by this result tag.
    Ok(match kind {
        1 => Some(ItemValue::Object(unsafe { result.object.assume_init() })),
        2 => Some(ItemValue::Text(unsafe {
            CharSequence::from_reference(result.text.assume_init())
        })),
        _ => None,
    })
}

pub(crate) fn selected_position(view: &View<'_>) -> Result<i32, CallbackFailure> {
    receive(|output| unsafe { native_list_view_sdk_selected_item_position(view.as_reference(), output) })
}

pub(crate) fn item(view: &View<'_>, selected: bool, position: i32) -> Result<Option<ItemValue>, CallbackFailure> {
    receive_item(|kind, output| unsafe {
        native_adapter_view_sdk_item(view.as_reference(), selected, position, kind, output)
    })
}

pub(crate) fn item_id(view: &View<'_>, selected: bool, position: i32) -> Result<i64, CallbackFailure> {
    receive(|output| unsafe {
        native_adapter_view_sdk_item_id(view.as_reference(), selected, position, output)
    })
}

pub(crate) fn count(view: &View<'_>) -> Result<i32, CallbackFailure> {
    receive(|output| unsafe { native_adapter_view_sdk_count(view.as_reference(), output) })
}

pub(crate) fn position_for_view(view: &View<'_>, child: Option<&View<'_>>) -> Result<i32, CallbackFailure> {
    receive(|output| unsafe {
        native_adapter_view_sdk_position_for_view(view.as_reference(), child.map(View::as_reference), output)
    })
}

pub(crate) fn set_empty_view(view: &View<'_>, empty: Option<&View<'_>>) -> Result<(), CallbackFailure> {
    check(unsafe { native_adapter_view_sdk_set_empty_view(view.as_reference(), empty.map(View::as_reference)) })
}

pub(crate) fn associated_view(view: &View<'_>, empty: bool) -> Result<Option<ViewResult>, CallbackFailure> {
    let mut output = MaybeUninit::uninit();
    let present = receive(|present| unsafe {
        native_adapter_view_sdk_child(view.as_reference(), empty, present, output.as_mut_ptr())
    })?;
    Ok(present.then(|| ViewResult::from_owned(unsafe { output.assume_init() })))
}

/// A ListAdapter created by the original Framework ArrayAdapter owner.
#[derive(Clone)]
pub struct ArrayAdapter(ListAdapter);

fn borrowed_comparator_item(input: &abi::Item) -> Option<ItemValue> {
    if let Some(object) = unsafe { input.object.as_ref() } {
        return Some(ItemValue::Object(object.clone()));
    }
    unsafe {
        input
            .text
            .as_ref()
            .map(|text| ItemValue::Text(CharSequence::from_reference(text.clone())))
    }
}

// API: M:android.widget.ArrayAdapter#sort(java.util.Comparator<?superT>)
unsafe extern "C" fn compare_items<F>(
    data: *mut c_void,
    first: &abi::Item,
    second: &abi::Item,
    result: *mut i32,
) -> *mut c_void
where
    F: FnMut(Option<&ItemValue>, Option<&ItemValue>) -> Result<Ordering, CallbackFailure>,
{
    let compare = unsafe { &mut *data.cast::<F>() };
    let first = borrowed_comparator_item(first);
    let second = borrowed_comparator_item(second);
    let ordering = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        compare(first.as_ref(), second.as_ref())
    }))
    .unwrap_or_else(|_| {
        Err(CallbackFailure::new(std::io::Error::other(
            "ArrayAdapter comparator panicked",
        )))
    });
    match ordering {
        Ok(ordering) => {
            unsafe { result.write(ordering as i32) };
            ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

impl ArrayAdapter {
    /// Creates an empty mutable adapter with the supplied row layout.
    pub fn new(context: &ConstructorContext, row_layout: u32) -> Result<Self, CallbackFailure> {
        Self::with_text_view(context, row_layout, 0)
    }

    /// Uses the supplied text View ID in the row layout.
    pub fn with_text_view(
        context: &ConstructorContext,
        row_layout: u32,
        text_view_id: i32,
    ) -> Result<Self, CallbackFailure> {
        Self::construct(context, row_layout, text_view_id, None)
    }

    /// Declares a SectionIndexer on this ArrayAdapter. ListView invokes it on the constructing Looper.
    /// The indexer's fields can be prepared on another thread before being moved into this constructor.
    pub fn new_with_section_indexer<T: SectionIndexer>(
        context: &ConstructorContext,
        row_layout: u32,
        text_view_id: i32,
        indexer: T,
    ) -> Result<Self, CallbackFailure> {
        let indexer = section_indexer_client::declaration(std::rc::Rc::new(indexer));
        Self::construct(context, row_layout, text_view_id, Some(&indexer))
    }

    fn construct(
        context: &ConstructorContext,
        row_layout: u32,
        text_view_id: i32,
        indexer: Option<&abi::SectionIndexer>,
    ) -> Result<Self, CallbackFailure> {
        receive(|output| unsafe {
            native_array_adapter_sdk_new(context, row_layout, text_view_id, indexer, output)
        })
        .map(|reference| Self(ListAdapter(reference)))
    }

    /// Creates the original resource-backed, fixed-size adapter.
    pub fn from_resource(
        context: &ConstructorContext,
        text_array: u32,
        row_layout: u32,
    ) -> Result<Self, CallbackFailure> {
        receive(|output| unsafe {
            native_array_adapter_sdk_from_resource(context, text_array, row_layout, output)
        })
        .map(|reference| Self(ListAdapter(reference)))
    }

    /// Borrows the original adapter for ListView and inherited operations.
    pub fn as_list_adapter(&self) -> &ListAdapter {
        &self.0
    }

    /// Appends one nullable object using the original notification policy.
    pub fn add(&self, item: Option<Item<'_>>) -> Result<(), CallbackFailure> {
        let item = Item::abi(item);
        check(unsafe { native_array_adapter_sdk_add(&self.0 .0, &item) })
    }

    /// Appends the values together and notifies observers once.
    pub fn add_all<'a>(
        &self,
        items: impl IntoIterator<Item = Option<Item<'a>>>,
    ) -> Result<(), CallbackFailure> {
        let descriptors: Vec<_> = items.into_iter().map(Item::abi).collect();
        check(unsafe {
            native_array_adapter_sdk_add_all(&self.0 .0, descriptors.as_ptr(), descriptors.len())
        })
    }

    /// Inserts one nullable object at the specified position.
    pub fn insert(&self, position: i32, item: Option<Item<'_>>) -> Result<(), CallbackFailure> {
        let item = Item::abi(item);
        check(unsafe { native_array_adapter_sdk_insert(&self.0 .0, &item, position) })
    }

    /// Removes the first equal item using the original Object equality.
    pub fn remove(&self, item: Option<Item<'_>>) -> Result<(), CallbackFailure> {
        let item = Item::abi(item);
        check(unsafe { native_array_adapter_sdk_remove(&self.0 .0, &item) })
    }

    /// Clears the current source through the original data owner.
    pub fn clear(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_array_adapter_sdk_clear(&self.0 .0) })
    }

    /// Sorts the original adapter data using a synchronous, fallible comparator.
    pub fn sort<F>(&self, mut compare: F) -> Result<(), CallbackFailure>
    where
        F: FnMut(Option<&ItemValue>, Option<&ItemValue>) -> Result<Ordering, CallbackFailure>,
    {
        check(unsafe {
            native_array_adapter_sdk_sort(
                &self.0 .0,
                ptr::from_mut(&mut compare).cast(),
                Some(compare_items::<F>),
            )
        })
    }

    /// Sorts by each item's original Comparable order, as in `sort(null)`.
    pub fn sort_naturally(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_array_adapter_sdk_sort(&self.0 .0, ptr::null_mut(), None) })
    }

    /// Returns the first equal item position, or -1.
    pub fn position(&self, item: Option<Item<'_>>) -> Result<i32, CallbackFailure> {
        let item = Item::abi(item);
        receive(|output| unsafe { native_array_adapter_sdk_position(&self.0 .0, &item, output) })
    }

    /// Controls automatic notifications after data mutation.
    pub fn set_notify_on_change(&self, enabled: bool) -> Result<(), CallbackFailure> {
        check(unsafe { native_array_adapter_sdk_notify_on_change(&self.0 .0, enabled) })
    }

    /// Notifies the original observer set and re-enables automatic notification.
    pub fn notify_data_set_changed(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_array_adapter_sdk_notify(&self.0 .0) })
    }

    /// Notifies the original observers that the adapter's data is invalid.
    pub fn notify_data_set_invalidated(&self) -> Result<(), CallbackFailure> {
        check(unsafe { native_array_adapter_sdk_notify_invalidated(&self.0 .0) })
    }

    /// Replaces the explicit autofill options. A null sequence restores the inherited behavior.
    pub fn set_autofill_options(
        &self,
        options: Option<&AutofillOptions>,
    ) -> Result<(), CallbackFailure> {
        self.0.set_base_autofill_options(options)
    }

    /// Sets or clears the original Theme used only for dropdown row inflation.
    pub fn set_drop_down_view_theme(&self, theme: Option<&Theme>) -> Result<(), CallbackFailure> {
        let theme = theme.map(Theme::as_reference);
        check(unsafe {
            native_array_adapter_sdk_set_drop_down_view_theme(&self.0 .0, theme.as_ref())
        })
    }

    /// Returns the original Theme of the dropdown Context, when present.
    pub fn drop_down_view_theme(&self) -> Result<Option<Theme>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let present = receive(|present| unsafe {
            native_array_adapter_sdk_drop_down_view_theme(&self.0 .0, present, output.as_mut_ptr())
        })?;
        if !present {
            return Ok(None);
        }
        Theme::from_reference(unsafe { output.assume_init() })
            .map(Some)
            .map_err(|_| native_throwable_sdk::class_cast_message(None))
    }

    /// Sets the layout resource used to create dropdown rows.
    pub fn set_drop_down_view_resource(&self, row_layout: u32) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_array_adapter_sdk_set_drop_down_view_resource(&self.0 .0, row_layout)
        })
    }

    /// Supplies a Spinner dropdown row from the same original adapter.
    pub fn drop_down_row(
        &self,
        position: i32,
        recycled: Option<&View<'_>>,
        parent: Option<&View<'_>>,
    ) -> Result<Option<ViewResult>, CallbackFailure> {
        adapter_row(self.0.as_reference(), position, recycled, parent, true)
    }
}

impl ListView {
    /// Replaces the adapter and its original dataset-observer registration.
    pub fn set_adapter(&self, adapter: Option<&ListAdapter>) -> Result<(), CallbackFailure> {
        check(unsafe {
            native_list_view_sdk_set_adapter(
                self.view().as_reference(),
                adapter.map_or(ptr::null(), |adapter| ptr::from_ref(&adapter.0)),
            )
        })
    }

    /// Returns the installed adapter, including the header/footer wrapper if present.
    pub fn adapter(&self) -> Result<Option<ListAdapter>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let present = receive(|present| unsafe {
            native_list_view_sdk_adapter(self.view().as_reference(), present, output.as_mut_ptr())
        })?;
        Ok(present.then(|| ListAdapter(unsafe { output.assume_init() })))
    }
}

fn receive<T>(call: impl FnOnce(*mut T) -> *mut c_void) -> Result<T, CallbackFailure> {
    let mut output = MaybeUninit::uninit();
    check(call(output.as_mut_ptr()))?;
    // Every caller supplies an SDK operation that writes on success.
    Ok(unsafe { output.assume_init() })
}

fn check(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

extern "C" {
    fn native_list_view_sdk_selected_item_position(
        view: *const Reference,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_adapter_view_sdk_set_empty_view(
        view: *const Reference,
        empty: Option<&Reference>,
    ) -> *mut c_void;
    fn native_adapter_view_sdk_child(
        view: *const Reference,
        empty: bool,
        present: *mut bool,
        output: *mut CallbackView,
    ) -> *mut c_void;
    fn native_adapter_view_sdk_item(
        view: *const Reference,
        selected: bool,
        position: i32,
        kind: *mut i32,
        output: *mut ItemResult,
    ) -> *mut c_void;
    fn native_adapter_view_sdk_item_id(
        view: *const Reference,
        selected: bool,
        position: i32,
        output: *mut i64,
    ) -> *mut c_void;
    fn native_adapter_view_sdk_count(view: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_adapter_view_sdk_position_for_view(
        view: *const Reference,
        child: Option<&Reference>,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_new(
        context: &ConstructorContext,
        layout: u32,
        text_view_id: i32,
        indexer: Option<&abi::SectionIndexer>,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_from_resource(
        context: &ConstructorContext,
        strings: u32,
        layout: u32,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_add(reference: &Reference, value: &abi::Item) -> *mut c_void;
    fn native_array_adapter_sdk_insert(
        reference: &Reference,
        value: &abi::Item,
        position: i32,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_add_all(
        reference: &Reference,
        values: *const abi::Item,
        count: usize,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_remove(reference: &Reference, value: &abi::Item) -> *mut c_void;
    fn native_array_adapter_sdk_clear(reference: &Reference) -> *mut c_void;
    fn native_array_adapter_sdk_sort(
        reference: &Reference,
        comparator: *mut c_void,
        compare: Option<abi::CompareItems>,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_position(
        reference: &Reference,
        value: &abi::Item,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_notify(reference: &Reference) -> *mut c_void;
    fn native_array_adapter_sdk_notify_invalidated(reference: &Reference) -> *mut c_void;
    fn native_base_adapter_sdk_set_autofill_options(
        reference: &Reference,
        options: Option<&Reference>,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_set_drop_down_view_theme(
        reference: &Reference,
        theme: Option<&Reference>,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_drop_down_view_theme(
        reference: &Reference,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_notify_on_change(
        reference: &Reference,
        enabled: bool,
    ) -> *mut c_void;
    fn native_array_adapter_sdk_set_drop_down_view_resource(
        reference: &Reference,
        layout: u32,
    ) -> *mut c_void;
    fn native_list_adapter_sdk_count(reference: &Reference, output: *mut i32) -> *mut c_void;
    fn native_list_adapter_sdk_are_all_items_enabled(
        reference: &Reference,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_list_adapter_sdk_item_view_type(
        reference: &Reference,
        position: i32,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_list_adapter_sdk_view_type_count(
        reference: &Reference,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_list_adapter_sdk_is_empty(reference: &Reference, output: *mut bool) -> *mut c_void;
    fn native_list_adapter_sdk_autofill_options(
        reference: &Reference,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_list_adapter_sdk_item_id(
        reference: &Reference,
        position: i32,
        output: *mut i64,
    ) -> *mut c_void;
    fn native_list_adapter_sdk_has_stable_ids(
        reference: &Reference,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_list_adapter_sdk_item(
        reference: &Reference,
        position: i32,
        kind: *mut i32,
        output: *mut abi::ItemResult,
    ) -> *mut c_void;
    fn native_list_adapter_sdk_is_enabled(
        reference: &Reference,
        position: i32,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_list_adapter_sdk_view(
        reference: &Reference,
        position: i32,
        recycled: *const Reference,
        parent: *const Reference,
        dropdown: bool,
        present: *mut bool,
        output: *mut CallbackView,
    ) -> *mut c_void;
    fn native_list_view_sdk_set_adapter(view: &Reference, adapter: *const Reference)
        -> *mut c_void;
    fn native_list_view_sdk_adapter(
        view: &Reference,
        present: *mut bool,
        output: *mut Reference,
    ) -> *mut c_void;
}
