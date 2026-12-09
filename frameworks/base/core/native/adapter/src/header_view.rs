// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/HeaderViewListAdapter.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/ListView.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/WrapperListAdapter.java
//   Copyright (C) 2008 The Android Open Source Project

//! ListView.FixedViewInfo, WrapperListAdapter and HeaderViewListAdapter.

use super::{
    filter::{Filter, Filterable},
    view::is_ancestor_or_self,
    Adapter, AdapterItem, ListAdapter, Result, HEADER_OR_FOOTER_VIEW_TYPE,
};
use crate::{
    native_array_list::List,
    native_database_observable::DataSetObserver,
    native_view::{object_owner::check_ui_owner, View, ViewBinding, ViewGroup, ViewReference},
};
use native_utf16::EncodeUtf16 as _;
use std::sync::{
    atomic::{AtomicBool, Ordering::Relaxed},
    Arc, Mutex, PoisonError, Weak,
};

#[derive(Default)]
pub(super) struct FixedRow {
    /// Inward member released with the row or its last declared owner.
    pub(super) view: Option<ViewBinding>,
    pub(super) data: Option<AdapterItem>,
    pub(super) selectable: bool,
}

/// One live adapter installation. The reverse links in the lists borrow this
/// token. The token itself never retains the View that installed the adapter.
pub(super) struct FixedRowHost(Weak<View>);

impl FixedRowHost {
    fn check(&self, row: Option<&ViewBinding>) -> Result<()> {
        if let (Some(host), Some(row)) = (self.0.upgrade(), row) {
            check_ui_owner(&host)?;
            check_fixed_row(&host, row.inherited_view())?;
        }
        Ok(())
    }
}

pub(super) fn check_fixed_row(host: &Arc<View>, row: &Arc<View>) -> Result<()> {
    if is_ancestor_or_self(host, row)? {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"A fixed row cannot contain its ListView".to_utf16_vec(),
        )));
    }
    Ok(())
}

#[derive(Default)]
struct FixedRowHosts(Vec<Weak<FixedRowHost>>);

impl FixedRowHosts {
    fn check(&mut self, view: Option<&ViewBinding>) -> Result<()> {
        self.0.retain(|host| host.strong_count() != 0);
        for host in self.0.iter().filter_map(Weak::upgrade) {
            host.check(view)?;
        }
        Ok(())
    }

    fn attach(&mut self, host: &Arc<FixedRowHost>) {
        self.0.retain(|host| host.strong_count() != 0);
        let host = Arc::downgrade(host);
        if !self.0.iter().any(|existing| existing.ptr_eq(&host)) {
            self.0.push(host);
        }
    }
}

#[derive(Default)]
pub(super) struct InlineRows {
    rows: Vec<FixedRow>,
    hosts: FixedRowHosts,
}

/// An independently mutable SDK row. Memberships track only its live aliases
/// into public ArrayLists, and never retain an adapter, list or View owner.
#[derive(Default)]
pub(super) struct DeclaredRow {
    fields: FixedRow,
    lists: Vec<(Weak<DeclaredRows>, usize)>,
}

impl DeclaredRow {
    pub(super) fn fields(&self) -> &FixedRow {
        &self.fields
    }

    pub(super) fn fields_mut(&mut self) -> &mut FixedRow {
        &mut self.fields
    }

    pub(super) fn replace_view(
        &mut self,
        view: Option<ViewBinding>,
    ) -> Result<Option<ViewBinding>> {
        self.lists.retain(|(list, _)| list.strong_count() != 0);
        for list in self.lists.iter().filter_map(|(list, _)| list.upgrade()) {
            list.check_hosts(view.as_ref())?;
        }
        Ok(std::mem::replace(&mut self.fields.view, view))
    }

    fn add_list(&mut self, list: &Arc<DeclaredRows>) {
        self.lists.retain(|(list, _)| list.strong_count() != 0);
        let list = Arc::downgrade(list);
        if let Some((_, count)) = self
            .lists
            .iter_mut()
            .find(|(existing, _)| existing.ptr_eq(&list))
        {
            *count += 1;
        } else {
            self.lists.push((list, 1));
        }
    }

    fn remove_list(&mut self, list: &DeclaredRows) {
        if let Some(index) = self
            .lists
            .iter()
            .position(|(entry, _)| std::ptr::eq(entry.as_ptr(), list))
        {
            let count = &mut self.lists[index].1;
            *count -= 1;
            if *count == 0 {
                self.lists.swap_remove(index);
            }
        }
    }
}

/// The canonical ArrayList of original nullable records. Its installed hosts
/// are consulted only on binding and mutations that can add a View relation.
pub(super) struct DeclaredRows {
    entries: List<Mutex<DeclaredRow>>,
    hosts: Mutex<FixedRowHosts>,
}

impl DeclaredRows {
    pub(super) fn new() -> Self {
        Self {
            entries: List::new(),
            hosts: Mutex::default(),
        }
    }

    pub(super) fn size(&self) -> i32 {
        self.entries.size()
    }

    pub(super) fn get(&self, position: i32) -> Result<Option<Arc<Mutex<DeclaredRow>>>> {
        self.entries.get(position)
    }

    fn check_hosts(&self, view: Option<&ViewBinding>) -> Result<()> {
        self.hosts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .check(view)
    }

    fn attach(&self, host: &Arc<FixedRowHost>) -> Result<()> {
        for index in 0..self.size() {
            if let Some(row) = self.get(index)? {
                host.check(
                    row.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .fields()
                        .view
                        .as_ref(),
                )?;
            }
        }
        self.hosts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .attach(host);
        Ok(())
    }

    pub(super) fn add_at(
        self: &Arc<Self>,
        position: i32,
        row: Option<Arc<Mutex<DeclaredRow>>>,
    ) -> Result<()> {
        let Some(row) = row else {
            return self.entries.add_at(position, None);
        };
        let mut record = row.lock().unwrap_or_else(PoisonError::into_inner);
        self.check_hosts(record.fields().view.as_ref())?;
        self.entries.add_at(position, Some(row.clone()))?;
        record.add_list(self);
        Ok(())
    }

    pub(super) fn set(
        self: &Arc<Self>,
        position: i32,
        row: Option<Arc<Mutex<DeclaredRow>>>,
    ) -> Result<Option<Arc<Mutex<DeclaredRow>>>> {
        let old = if let Some(row) = row {
            let mut record = row.lock().unwrap_or_else(PoisonError::into_inner);
            self.check_hosts(record.fields().view.as_ref())?;
            let old = self.entries.set(position, Some(row.clone()))?;
            record.add_list(self);
            old
        } else {
            self.entries.set(position, None)?
        };
        self.forget(&old);
        Ok(old)
    }

    pub(super) fn remove(&self, position: i32) -> Result<Option<Arc<Mutex<DeclaredRow>>>> {
        let old = self.entries.remove(position)?;
        self.forget(&old);
        Ok(old)
    }

    fn forget(&self, old: &Option<Arc<Mutex<DeclaredRow>>>) {
        if let Some(old) = old {
            old.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove_list(self);
        }
    }
}

/// ListView keeps its private rows inline. A public constructor keeps the original
/// CoreOj ArrayLists, whose independently mutable records also have SDK handles.
#[derive(Clone)]
pub(super) enum FixedViews {
    Empty,
    Inline(Arc<Mutex<InlineRows>>),
    Declared(Arc<DeclaredRows>),
}

impl Default for FixedViews {
    fn default() -> Self {
        Self::Inline(Arc::default())
    }
}

impl FixedViews {
    pub(super) fn count(&self) -> i32 {
        match self {
            Self::Empty => 0,
            Self::Inline(rows) => rows
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .rows
                .len() as i32,
            Self::Declared(rows) => rows.size(),
        }
    }

    fn with_row<T>(&self, position: i32, read: impl FnOnce(&FixedRow) -> T) -> Result<T> {
        match self {
            Self::Empty => Err(index_error(position, 0)),
            Self::Inline(rows) => {
                let rows = rows.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(row) = rows.rows.get(position as usize) {
                    return Ok(read(row));
                }
                let len = rows.rows.len();
                drop(rows);
                Err(index_error(position, len))
            }
            Self::Declared(rows) => {
                let row = rows
                    .get(position)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let row = row.lock().unwrap_or_else(PoisonError::into_inner);
                Ok(read(row.fields()))
            }
        }
    }

    pub(super) fn view(&self, position: i32) -> Result<Option<ViewBinding>> {
        self.with_row(position, |row| row.view.clone())
    }

    pub(super) fn push(&self, row: FixedRow) -> Result<()> {
        let Self::Inline(rows) = self else {
            unreachable!("ListView only appends to its own private row lists");
        };
        let mut rows = rows.lock().unwrap_or_else(PoisonError::into_inner);
        rows.hosts.check(row.view.as_ref())?;
        rows.rows
            .try_reserve(1)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        rows.rows.push(row);
        Ok(())
    }

    fn attach(&self, host: &Arc<FixedRowHost>) -> Result<()> {
        match self {
            Self::Empty => Ok(()),
            Self::Declared(rows) => rows.attach(host),
            Self::Inline(rows) => {
                let mut rows = rows.lock().unwrap_or_else(PoisonError::into_inner);
                for row in &rows.rows {
                    host.check(row.view.as_ref())?;
                }
                rows.hosts.attach(host);
                Ok(())
            }
        }
    }

    fn all_selectable(&self) -> Result<bool> {
        if let Self::Inline(rows) = self {
            return Ok(rows
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .rows
                .iter()
                .all(|row| row.selectable));
        }
        for position in 0..self.count() {
            if !self.with_row(position, |row| row.selectable)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(super) fn contains(&self, view: &ViewReference) -> bool {
        let Self::Inline(rows) = self else {
            unreachable!("ListView only checks its own private row lists");
        };
        rows.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .rows
            .iter()
            .any(|row| same_view(row, Some(view)))
    }

    pub(super) fn remove(&self, view: Option<&ViewReference>) -> Result<bool> {
        match self {
            Self::Empty => Ok(false),
            Self::Inline(rows) => {
                let retired = {
                    let mut rows = rows.lock().unwrap_or_else(PoisonError::into_inner);
                    rows.rows
                        .iter()
                        .position(|row| same_view(row, view))
                        .map(|index| rows.rows.remove(index))
                };
                Ok(retired.is_some())
            }
            Self::Declared(rows) => {
                for position in 0..rows.size() {
                    let Some(row) = rows.get(position)? else {
                        return Err(native_throwable_sdk::null_pointer_failure());
                    };
                    let matches = same_view(
                        row.lock().unwrap_or_else(PoisonError::into_inner).fields(),
                        view,
                    );
                    if matches {
                        rows.remove(position)?;
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }
}

fn same_view(row: &FixedRow, view: Option<&ViewReference>) -> bool {
    match (row.view.as_ref(), view) {
        (None, None) => true,
        (Some(row), Some(view)) => Arc::ptr_eq(row.inherited_view(), view.view()),
        _ => false,
    }
}

fn index_error(position: i32, len: usize) -> native_handler_runtime::CallbackFailure {
    native_throwable_sdk::index_out_of_bounds_message(Some(
        &format!("Index {position} out of bounds for length {len}").to_utf16_vec(),
    ))
}

pub(crate) trait WrapperListAdapter: ListAdapter {
    fn wrapped_adapter(&self) -> Option<Arc<dyn ListAdapter>>;
}

pub(crate) struct HeaderViewListAdapter {
    /// Original adapter and shared fixed-row lists, kept until wrapper release.
    adapter: Option<Arc<dyn ListAdapter>>,
    headers: FixedViews,
    footers: FixedViews,
    all_fixed_views_selectable: AtomicBool,
    filterable: bool,
}

enum Row<'a> {
    Fixed(&'a FixedViews, i32),
    Adapter(&'a dyn ListAdapter, i32),
}

impl HeaderViewListAdapter {
    pub(super) fn new(
        headers: FixedViews,
        footers: FixedViews,
        adapter: Option<Arc<dyn ListAdapter>>,
    ) -> Result<Self> {
        let all_fixed_views_selectable = headers.all_selectable()? && footers.all_selectable()?;
        let filterable = adapter
            .as_ref()
            .is_some_and(|adapter| adapter.filterable().is_some());
        Ok(Self {
            adapter,
            headers,
            footers,
            all_fixed_views_selectable: AtomicBool::new(all_fixed_views_selectable),
            filterable,
        })
    }

    pub(super) fn bind_fixed_rows(&self, owner: &Arc<View>) -> Result<Arc<FixedRowHost>> {
        let host = Arc::new(FixedRowHost(Arc::downgrade(owner)));
        let mut current = Some(self);
        while let Some(wrapper) = current {
            wrapper.headers.attach(&host)?;
            wrapper.footers.attach(&host)?;
            current = wrapper
                .adapter
                .as_deref()
                .and_then(ListAdapter::header_view_adapter);
        }
        Ok(host)
    }

    pub(crate) fn headers_count(&self) -> i32 {
        self.headers.count()
    }

    pub(crate) fn wrapped_adapter_ref(&self) -> Option<&dyn ListAdapter> {
        self.adapter.as_deref()
    }

    pub(super) fn footers_count(&self) -> i32 {
        self.footers.count()
    }

    pub(super) fn remove_header(&self, view: Option<&ViewReference>) -> Result<bool> {
        self.remove(&self.headers, view)
    }

    pub(super) fn remove_footer(&self, view: Option<&ViewReference>) -> Result<bool> {
        self.remove(&self.footers, view)
    }

    fn remove(&self, rows: &FixedViews, view: Option<&ViewReference>) -> Result<bool> {
        if !rows.remove(view)? {
            return Ok(false);
        }
        let selectable = self.headers.all_selectable()? && self.footers.all_selectable()?;
        self.all_fixed_views_selectable.store(selectable, Relaxed);
        Ok(true)
    }

    fn row(&self, position: i32) -> Result<Row<'_>> {
        let header_count = self.headers_count();
        if position < header_count {
            return Ok(Row::Fixed(&self.headers, position));
        }
        let position = position - header_count;
        let mut adapter_count = 0;
        if let Some(adapter) = self.adapter.as_deref() {
            adapter_count = adapter.count()?;
            if position < adapter_count {
                return Ok(Row::Adapter(adapter, position));
            }
        }
        Ok(Row::Fixed(
            &self.footers,
            position.wrapping_sub(adapter_count),
        ))
    }

    // ID and view-type getters do not index a header/footer for invalid positions.
    fn adapter_position(&self, position: i32) -> Result<Option<(&dyn ListAdapter, i32)>> {
        let header_count = self.headers_count();
        if let Some(adapter) = self.adapter.as_deref() {
            if position >= header_count {
                let position = position - header_count;
                if position < adapter.count()? {
                    return Ok(Some((adapter, position)));
                }
            }
        }
        Ok(None)
    }
}

impl Adapter for HeaderViewListAdapter {
    fn register_data_set_observer(
        &self,
        observer: Option<&Arc<dyn DataSetObserver>>,
    ) -> Result<()> {
        if let Some(adapter) = &self.adapter {
            adapter.register_data_set_observer(observer)?;
        }
        Ok(())
    }

    fn unregister_data_set_observer(
        &self,
        observer: Option<&Arc<dyn DataSetObserver>>,
    ) -> Result<()> {
        if let Some(adapter) = &self.adapter {
            adapter.unregister_data_set_observer(observer)?;
        }
        Ok(())
    }

    fn count(&self) -> Result<i32> {
        let fixed = self.footers_count().wrapping_add(self.headers_count());
        let count = self
            .adapter
            .as_ref()
            .map(|adapter| adapter.count())
            .transpose()?
            .unwrap_or(0);
        Ok(fixed.wrapping_add(count))
    }

    fn item(&self, position: i32) -> Result<Option<AdapterItem>> {
        match self.row(position)? {
            Row::Fixed(rows, position) => rows.with_row(position, |row| row.data.clone()),
            Row::Adapter(adapter, position) => adapter.item(position),
        }
    }

    fn item_id(&self, position: i32) -> Result<i64> {
        match self.adapter_position(position)? {
            Some((adapter, position)) => adapter.item_id(position),
            None => Ok(-1),
        }
    }

    fn has_stable_ids(&self) -> Result<bool> {
        match &self.adapter {
            Some(adapter) => adapter.has_stable_ids(),
            None => Ok(false),
        }
    }

    fn view(
        &self,
        position: i32,
        convert_view: Option<&ViewReference>,
        parent: Option<&ViewGroup>,
    ) -> Result<Option<ViewReference>> {
        match self.row(position)? {
            Row::Fixed(rows, position) => rows
                .view(position)?
                .map(|view| {
                    crate::native_view::object_owner::check_ui_owner(view.inherited_view())?;
                    view.rooted()
                })
                .transpose(),
            Row::Adapter(adapter, position) => adapter.view(position, convert_view, parent),
        }
    }

    fn item_view_type(&self, position: i32) -> Result<i32> {
        match self.adapter_position(position)? {
            Some((adapter, position)) => adapter.item_view_type(position),
            None => Ok(HEADER_OR_FOOTER_VIEW_TYPE),
        }
    }

    fn view_type_count(&self) -> Result<i32> {
        match &self.adapter {
            Some(adapter) => adapter.view_type_count(),
            None => Ok(1),
        }
    }

    fn is_empty(&self) -> Result<bool> {
        match &self.adapter {
            Some(adapter) => adapter.is_empty(),
            None => Ok(true),
        }
    }
}

impl ListAdapter for HeaderViewListAdapter {
    fn are_all_items_enabled(&self) -> Result<bool> {
        let Some(adapter) = &self.adapter else {
            return Ok(true);
        };
        let selectable = self.all_fixed_views_selectable.load(Relaxed);
        Ok(selectable && adapter.are_all_items_enabled()?)
    }

    fn is_enabled(&self, position: i32) -> Result<bool> {
        match self.row(position)? {
            Row::Fixed(rows, position) => rows.with_row(position, |row| row.selectable),
            Row::Adapter(adapter, position) => adapter.is_enabled(position),
        }
    }

    fn filterable(&self) -> Option<&dyn Filterable> {
        Some(self)
    }

    fn header_view_adapter(&self) -> Option<&HeaderViewListAdapter> {
        Some(self)
    }

}

impl Filterable for HeaderViewListAdapter {
    fn get_filter(&self) -> Result<Option<Arc<Filter>>> {
        if self.filterable {
            if let Some(filterable) = self.adapter.as_deref().and_then(ListAdapter::filterable) {
                return filterable.get_filter();
            }
        }
        Ok(None)
    }
}

impl WrapperListAdapter for HeaderViewListAdapter {
    fn wrapped_adapter(&self) -> Option<Arc<dyn ListAdapter>> {
        self.adapter.clone()
    }
}
