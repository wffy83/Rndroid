// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/Adapter.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/BaseAdapter.java
//   Copyright (C) 2007 The Android Open Source Project
// frameworks/base/core/java/android/widget/ListAdapter.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/SpinnerAdapter.java
//   Copyright (C) 2007 The Android Open Source Project

//! android.widget.Adapter, ListAdapter, SpinnerAdapter and BaseAdapter.
//!
//! A concrete adapter retains its source, observer registrations, and optional
//! autofill options array. Child views are supplied as owned results, and the
//! list owns the views after admission. Adapter methods borrow the parent and
//! optional recycled child through the callback. They hold no adapter data lock
//! while invoking the source or delivering data-set notifications.

use crate::{
    native_database_observable::{DataSetObservable, DataSetObserver},
    native_spannable::{Text, TextRef},
    native_view::{ViewGroup, ViewReference},
};
use native_handler_runtime::CallbackFailure;
use native_object_sdk::Object;
use crate::native_view::object_abi::Object as CallbackView;
use std::sync::{Arc, Mutex, PoisonError};

mod abi;
pub(crate) use abi::{ItemListener, ItemResult};
mod array_adapter;
pub(crate) mod abs_spinner;
mod callback_owner;
pub(crate) mod context_menu_info;
mod filter;
mod header_view;
mod list_binding;
pub(crate) mod list_view;
pub(crate) mod list_layout_params;
mod recycle_bin;
mod section_indexer;
mod sdk;
pub(crate) mod spinner;
pub(crate) use spinner::sdk::acquire_spinner_adapter;
pub(crate) use sdk::{acquire_adapter, foreign_click_listener, foreign_selected_listener, write_item_result};
mod view;
pub(crate) use view::{direct_click_listener_failure, ItemClickListener, ItemSelectedListener};

pub(crate) const IGNORE_ITEM_VIEW_TYPE: i32 = -1;
pub(crate) const HEADER_OR_FOOTER_VIEW_TYPE: i32 = -2;
pub(crate) const NO_SELECTION: i32 = i32::MIN;
type AutofillSlots = Mutex<Box<[Option<Arc<dyn Text>>]>>;
pub(crate) type AutofillOptions = Arc<AutofillSlots>;
type Result<T> = std::result::Result<T, CallbackFailure>;

/// The same Object or CharSequence allocation from the adapter's source.
/// Resource entries keep their original styled text and null slots.
#[derive(Clone)]
pub(crate) enum AdapterItem {
    Object(Object),
    Text(TextRef),
}

pub(crate) trait Adapter: Send + Sync {
    fn register_data_set_observer(&self, observer: Option<&Arc<dyn DataSetObserver>>) -> Result<()>;
    fn unregister_data_set_observer(&self, observer: Option<&Arc<dyn DataSetObserver>>) -> Result<()>;
    fn count(&self) -> Result<i32>;
    fn item(&self, position: i32) -> Result<Option<AdapterItem>>;
    fn item_id(&self, position: i32) -> Result<i64>;
    fn has_stable_ids(&self) -> Result<bool>;
    fn view(&self, position: i32, convert_view: Option<&ViewReference>, parent: Option<&ViewGroup>)
        -> Result<Option<ViewReference>>;
    fn item_view_type(&self, position: i32) -> Result<i32>;
    fn view_type_count(&self) -> Result<i32>;
    fn is_empty(&self) -> Result<bool>;

    fn autofill_options(&self) -> Result<Option<AutofillOptions>> {
        Ok(None)
    }
}

pub(crate) trait ListAdapter: Adapter {
    fn are_all_items_enabled(&self) -> Result<bool>;
    fn is_enabled(&self, position: i32) -> Result<bool>;

    fn into_spinner_adapter(self: Arc<Self>) -> Option<Arc<dyn SpinnerAdapter>> {
        None
    }

    fn notify_base_data_set(&self, _invalidated: bool) -> Result<()> {
        Err(native_throwable_sdk::class_cast_message(None))
    }

    fn set_base_autofill_options(&self, _options: Option<AutofillOptions>) -> Result<()> {
        Err(native_throwable_sdk::class_cast_message(None))
    }

    fn array_adapter(&self) -> Option<&array_adapter::ArrayAdapter> {
        None
    }

    fn filterable(&self) -> Option<&dyn filter::Filterable> {
        None
    }

    fn header_view_adapter(&self) -> Option<&header_view::HeaderViewListAdapter> {
        None
    }

    fn menu_adapter(&self) -> Option<&crate::native_menu::adapter::MenuRows> {
        None
    }

    fn section_indexer(&self) -> Option<&dyn section_indexer::SectionIndexer> {
        None
    }
}

pub(crate) trait SpinnerAdapter: Adapter {
    fn drop_down_view(&self, position: i32, convert_view: Option<&ViewReference>, parent: Option<&ViewGroup>)
        -> Result<Option<ViewReference>>;

    fn as_list_adapter(&self) -> Option<&dyn ListAdapter> { None }

}

/// The inherited virtuals of a concrete BaseAdapter. Required methods are
/// abstract in the AOSP class. Defaults retain the same virtual dispatch.
pub(crate) trait BaseAdapterOverrides: Send + Sync + 'static {
    fn count(&self) -> Result<i32>;
    fn item(&self, position: i32) -> Result<Option<AdapterItem>>;
    fn item_id(&self, position: i32) -> Result<i64>;
    fn view(&self, position: i32, convert_view: Option<&ViewReference>, parent: Option<&ViewGroup>)
        -> Result<Option<ViewReference>>;

    fn has_stable_ids(&self) -> Result<bool> {
        Ok(false)
    }

    fn are_all_items_enabled(&self) -> Result<bool> {
        Ok(true)
    }

    fn is_enabled(&self, _position: i32) -> Result<bool> {
        Ok(true)
    }

    fn filterable(&self) -> Option<&dyn filter::Filterable> {
        None
    }

    fn section_indexer(&self) -> Option<&dyn section_indexer::SectionIndexer> {
        None
    }

    fn menu_rows(&self) -> Option<&crate::native_menu::adapter::MenuRows> {
        None
    }

    fn before_data_set_changed(&self) -> Result<()> {
        Ok(())
    }

    fn drop_down_view(&self, position: i32, convert_view: Option<&ViewReference>, parent: Option<&ViewGroup>)
        -> Result<Option<ViewReference>> {
        self.view(position, convert_view, parent)
    }

    fn item_view_type(&self, _position: i32) -> Result<i32> {
        Ok(0)
    }

    fn view_type_count(&self) -> Result<i32> {
        Ok(1)
    }

    fn is_empty(&self) -> Result<bool> {
        Ok(self.count()? == 0)
    }
}

pub(crate) struct BaseAdapter<O> {
    /// Same inherited observer and autofill fields / owned / final adapter drop.
    base: BaseAdapterState,
    /// Declaring adapter data / owned / supplies virtual operations / final adapter drop.
    overrides: O,
}

struct BaseAdapterState {
    /// DataSetObservable / owned / holds registrations / final adapter drop.
    data_set: DataSetObservable,
    /// Original options array / member / shared with its caller / replacement or drop.
    autofill_options: Mutex<Option<AutofillOptions>>,
}

impl BaseAdapterState {
    fn new() -> Self {
        Self {
            data_set: DataSetObservable::new(),
            autofill_options: Mutex::new(None),
        }
    }

    fn set_autofill_options(&self, options: Option<AutofillOptions>) {
        let previous = std::mem::replace(
            &mut *self.autofill_options.lock().unwrap_or_else(PoisonError::into_inner),
            options,
        );
        drop(previous);
    }

    fn autofill_options(&self) -> Option<AutofillOptions> {
        self.autofill_options.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl<O: BaseAdapterOverrides> BaseAdapter<O> {
    pub(crate) fn new(overrides: O) -> Self {
        Self { base: BaseAdapterState::new(), overrides }
    }

    pub(crate) fn overrides(&self) -> &O { &self.overrides }

    pub(crate) fn notify_data_set_changed(&self) -> Result<()> {
        self.overrides.before_data_set_changed()?;
        self.base.data_set.notify_changed()
    }

    pub(crate) fn notify_data_set_invalidated(&self) -> Result<()> {
        self.base.data_set.notify_invalidated()
    }

    pub(crate) fn set_autofill_options(&self, options: Option<AutofillOptions>) {
        self.base.set_autofill_options(options);
    }
}

impl<O: BaseAdapterOverrides> Adapter for BaseAdapter<O> {
    fn register_data_set_observer(&self, observer: Option<&Arc<dyn DataSetObserver>>) -> Result<()> {
        self.base.data_set.register_observer(observer)
    }

    fn unregister_data_set_observer(&self, observer: Option<&Arc<dyn DataSetObserver>>) -> Result<()> {
        self.base.data_set.unregister_observer(observer)
    }

    fn count(&self) -> Result<i32> {
        self.overrides.count()
    }

    fn item(&self, position: i32) -> Result<Option<AdapterItem>> {
        self.overrides.item(position)
    }

    fn item_id(&self, position: i32) -> Result<i64> {
        self.overrides.item_id(position)
    }

    fn has_stable_ids(&self) -> Result<bool> {
        self.overrides.has_stable_ids()
    }

    fn view(&self, position: i32, convert_view: Option<&ViewReference>, parent: Option<&ViewGroup>)
        -> Result<Option<ViewReference>> {
        self.overrides.view(position, convert_view, parent)
    }

    fn item_view_type(&self, position: i32) -> Result<i32> {
        self.overrides.item_view_type(position)
    }

    fn view_type_count(&self) -> Result<i32> {
        self.overrides.view_type_count()
    }

    fn is_empty(&self) -> Result<bool> {
        self.overrides.is_empty()
    }

    fn autofill_options(&self) -> Result<Option<AutofillOptions>> {
        Ok(self.base.autofill_options())
    }
}

impl<O: BaseAdapterOverrides> ListAdapter for BaseAdapter<O> {
    fn into_spinner_adapter(self: Arc<Self>) -> Option<Arc<dyn SpinnerAdapter>> {
        Some(self)
    }

    fn are_all_items_enabled(&self) -> Result<bool> {
        self.overrides.are_all_items_enabled()
    }

    fn is_enabled(&self, position: i32) -> Result<bool> {
        self.overrides.is_enabled(position)
    }

    fn notify_base_data_set(&self, invalidated: bool) -> Result<()> {
        if invalidated {
            self.notify_data_set_invalidated()
        } else {
            self.notify_data_set_changed()
        }
    }

    fn set_base_autofill_options(&self, options: Option<AutofillOptions>) -> Result<()> {
        self.set_autofill_options(options);
        Ok(())
    }

    fn filterable(&self) -> Option<&dyn filter::Filterable> {
        self.overrides.filterable()
    }

    fn section_indexer(&self) -> Option<&dyn section_indexer::SectionIndexer> {
        self.overrides.section_indexer()
    }

    fn menu_adapter(&self) -> Option<&crate::native_menu::adapter::MenuRows> {
        self.overrides.menu_rows()
    }
}

impl<O: BaseAdapterOverrides> SpinnerAdapter for BaseAdapter<O> {
    fn drop_down_view(&self, position: i32, convert_view: Option<&ViewReference>, parent: Option<&ViewGroup>)
        -> Result<Option<ViewReference>> {
        self.overrides.drop_down_view(position, convert_view, parent)
    }

    fn as_list_adapter(&self) -> Option<&dyn ListAdapter> { Some(self) }
}
