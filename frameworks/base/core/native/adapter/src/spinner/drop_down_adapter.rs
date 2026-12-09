// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/Spinner.java
//   Copyright (C) 2007 The Android Open Source Project

//! Spinner.DropDownAdapter adapts the selected-view factory to a popup list.
//! Both consume the original adapter, data observers, and item identities.

use super::super::{Adapter, AdapterItem, ListAdapter, Result, SpinnerAdapter};
use crate::{native_database_observable::DataSetObserver, native_view::{ViewGroup, ViewReference}};
use native_system_resources_client::Theme;
use std::sync::Arc;

pub(super) struct DropDownAdapter(Option<Arc<dyn SpinnerAdapter>>);

impl DropDownAdapter {
    /// Apply the Popup Context theme only to an adapter with no existing dropdown theme.
    /// The adapter may invoke the same Context source during inflater construction.
    pub(super) unsafe fn new(adapter: Option<Arc<dyn SpinnerAdapter>>, theme: Option<Theme>) -> Result<Arc<Self>> {
        if let (Some(theme), Some(array)) = (theme, adapter.as_ref()
            .and_then(|adapter| adapter.as_list_adapter())
            .and_then(ListAdapter::array_adapter)) {
            if unsafe { array.drop_down_view_theme()? }.is_none() {
                unsafe { array.set_drop_down_view_theme(Some(theme))? };
            }
        }
        Ok(Arc::new(Self(adapter)))
    }
}

impl Adapter for DropDownAdapter {
    fn count(&self) -> Result<i32> { self.0.as_ref().map_or(Ok(0), |adapter| adapter.count()) }

    fn item(&self, position: i32) -> Result<Option<AdapterItem>> {
        self.0.as_ref().map_or(Ok(None), |adapter| adapter.item(position))
    }

    fn item_id(&self, position: i32) -> Result<i64> {
        self.0.as_ref().map_or(Ok(-1), |adapter| adapter.item_id(position))
    }

    fn has_stable_ids(&self) -> Result<bool> {
        self.0.as_ref().map_or(Ok(false), |adapter| adapter.has_stable_ids())
    }

    fn view(&self, position: i32, recycled: Option<&ViewReference>, parent: Option<&ViewGroup>)
        -> Result<Option<ViewReference>> {
        self.drop_down_view(position, recycled, parent)
    }

    fn register_data_set_observer(&self, observer: Option<&Arc<dyn DataSetObserver>>) -> Result<()> {
        self.0.as_ref().map_or(Ok(()), |adapter| adapter.register_data_set_observer(observer))
    }

    fn unregister_data_set_observer(&self, observer: Option<&Arc<dyn DataSetObserver>>) -> Result<()> {
        self.0.as_ref().map_or(Ok(()), |adapter| adapter.unregister_data_set_observer(observer))
    }

    fn item_view_type(&self, _position: i32) -> Result<i32> { Ok(0) }
    fn view_type_count(&self) -> Result<i32> { Ok(1) }
    fn is_empty(&self) -> Result<bool> { Ok(self.count()? == 0) }
}

impl ListAdapter for DropDownAdapter {
    fn are_all_items_enabled(&self) -> Result<bool> {
        self.0.as_ref().and_then(|adapter| adapter.as_list_adapter())
            .map_or(Ok(true), ListAdapter::are_all_items_enabled)
    }

    fn is_enabled(&self, position: i32) -> Result<bool> {
        self.0.as_ref().and_then(|adapter| adapter.as_list_adapter())
            .map_or(Ok(true), |adapter| adapter.is_enabled(position))
    }

    fn into_spinner_adapter(self: Arc<Self>) -> Option<Arc<dyn SpinnerAdapter>> { Some(self) }
}

impl SpinnerAdapter for DropDownAdapter {
    fn as_list_adapter(&self) -> Option<&dyn ListAdapter> { Some(self) }

    fn drop_down_view(&self, position: i32, recycled: Option<&ViewReference>, parent: Option<&ViewGroup>)
        -> Result<Option<ViewReference>> {
        self.0.as_ref().map_or(Ok(None), |adapter| adapter.drop_down_view(position, recycled, parent))
    }
}
