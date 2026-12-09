// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/MenuAdapter.java
//   Copyright (C) 2015 The Android Open Source Project

//! com/android/internal/view/menu/MenuAdapter.java on the original BaseAdapter.
use super::{MenuBuilder, MenuItem, Result};
use crate::{
    native_adapter::{AdapterItem, BaseAdapter, BaseAdapterOverrides, ListAdapter},
    native_layout_inflater::{LayoutInflater, LayoutInflaterReference},
    native_view::{ConstructorResources, ViewGroup, ViewReference},
};
use std::sync::{
    atomic::{AtomicBool, AtomicI32, Ordering::Relaxed},
    Arc,
};

pub(crate) type MenuAdapter = BaseAdapter<MenuRows>;

pub(crate) struct MenuRows {
    /// MenuBuilder / owned / reads current rows and expanded item / adapter drop.
    menu: Arc<MenuBuilder>,
    /// LayoutInflater / shared / inflates the original item layout / adapter drop.
    inflater: Arc<LayoutInflater>,
    expanded_index: AtomicI32,
    force_show_icon: AtomicBool,
    overflow_only: bool,
    item_layout: u32,
}

impl MenuRows {
    pub(crate) fn from_popup_adapter(
        outer: &dyn ListAdapter,
    ) -> Result<(&dyn ListAdapter, &Self)> {
        let adapter = if let Some(wrapper) = outer.header_view_adapter() {
            wrapper.wrapped_adapter_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        } else {
            outer
        };
        let rows = adapter.menu_adapter()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        Ok((adapter, rows))
    }

    pub(crate) fn menu(&self) -> &Arc<MenuBuilder> {
        &self.menu
    }

    pub(crate) fn menu_item(&self, position: i32) -> Result<Arc<MenuItem>> {
        self.menu.with_popup_items(self.overflow_only, |items| {
            MenuBuilder::indexed_item(items, Self::item_index(position, self.expanded_index.load(Relaxed)))
        })?.map_err(MenuBuilder::index_failure)
    }

    fn item_index(position: i32, expanded: i32) -> i32 {
        if expanded >= 0 && position >= expanded {
            position.wrapping_add(1)
        } else {
            position
        }
    }

    fn group_boundary(&self, position: i32) -> Result<bool> {
        self.menu.with_popup_items(self.overflow_only, |items| {
            let expanded = self.expanded_index.load(Relaxed);
            let group = |position| {
                let index = Self::item_index(position, expanded);
                items.get(index as usize).map(|item| item.group()).ok_or((index, items.len()))
            };
            let current = group(position)?;
            Ok(position > 0 && current != group(position - 1)?)
        })?.map_err(MenuBuilder::index_failure)
    }

    fn find_expanded_index(&self) -> Result<()> {
        let position = if let Some(expanded) = self.menu.expanded_item() {
            self.menu.with_overflow_items(|items| {
                items.iter().position(|item| Arc::ptr_eq(item, &expanded))
                    .map_or(-1, |index| index as i32)
            })?
        } else {
            -1
        };
        self.expanded_index.store(position, Relaxed);
        Ok(())
    }
}

impl MenuAdapter {
    pub(crate) fn new_menu_adapter(
        menu: Arc<MenuBuilder>,
        inflater: LayoutInflaterReference,
        overflow_only: bool,
        item_layout: u32,
    ) -> Result<Arc<Self>> {
        let rows = MenuRows {
            menu,
            inflater: inflater.inflater().clone(),
            overflow_only,
            item_layout,
            expanded_index: AtomicI32::new(-1),
            force_show_icon: AtomicBool::new(false),
        };
        rows.find_expanded_index()?;
        Ok(Arc::new(Self::new(rows)))
    }

    pub(crate) fn menu(&self) -> &Arc<MenuBuilder> {
        &self.overrides().menu
    }
    pub(crate) fn menu_item(&self, position: i32) -> Result<Arc<MenuItem>> {
        self.overrides().menu_item(position)
    }

    pub(crate) fn force_show_icon(&self) -> bool {
        self.overrides().force_show_icon.load(Relaxed)
    }
    pub(crate) fn set_force_show_icon(&self, force: bool) {
        self.overrides().force_show_icon.store(force, Relaxed);
    }

}

impl BaseAdapterOverrides for MenuRows {
    fn menu_rows(&self) -> Option<&Self> {
        Some(self)
    }

    fn before_data_set_changed(&self) -> Result<()> {
        self.find_expanded_index()
    }

    fn count(&self) -> Result<i32> {
        self.menu.with_popup_items(self.overflow_only, |items| {
            (items.len() as i32).wrapping_sub(i32::from(self.expanded_index.load(Relaxed) >= 0))
        })
    }

    fn item(&self, position: i32) -> Result<Option<AdapterItem>> {
        self.menu_item(position)?
            .object()
            .map(|object| Some(AdapterItem::Object(object)))
    }

    fn item_id(&self, position: i32) -> Result<i64> {
        Ok(i64::from(position))
    }

    fn view(
        &self,
        position: i32,
        recycled: Option<&ViewReference>,
        parent: Option<&ViewGroup>,
    ) -> Result<Option<ViewReference>> {
        let row = menu_row(&self.inflater, self.item_layout, recycled, parent)?;
        let boundary = self.group_boundary(position)?;
        let divider = self.menu.group_divider_enabled() && boundary;
        let allocation = row.allocation()?;
        let item_view = allocation.list_menu_item_view().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        unsafe { item_view.set_group_divider(divider)? };
        if self.force_show_icon.load(Relaxed) {
            item_view.set_force_show_icon(true);
        }
        unsafe { item_view.initialize(self.menu_item(position)?, 0)? };
        Ok(Some(row))
    }
}

pub(super) fn menu_row(inflater: &Arc<LayoutInflater>, layout: u32, recycled: Option<&ViewReference>,
    parent: Option<&ViewGroup>) -> Result<ViewReference> {
    if let Some(row) = recycled { return Ok(row.clone()); }
    let parent = parent.map(|parent| parent.view().reference()).transpose()?;
    unsafe { inflater.inflate(layout, parent, false, &ConstructorResources::framework()) }
}
