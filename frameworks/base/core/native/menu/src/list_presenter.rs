// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/ListMenuPresenter.java
//   Copyright (C) 2011 The Android Open Source Project

//! ListMenuPresenter for the original expanded legacy options panel.
use super::{adapter::menu_row, popup::{inflater, lock}, show_menu_dialog, MenuBuilder, MenuItem,
    Presenter, PresenterCallback, Result};
use crate::{
    native_abs_saved_state::{SavedState, SavedStateLease},
    native_adapter::{Adapter, AdapterItem, BaseAdapter, BaseAdapterOverrides, ItemClickListener, ListAdapter},
    native_bundle_object::BundleReference,
    native_context_theme_wrapper::InflationThemeContext,
    native_layout_inflater::LayoutInflater,
    native_phone_window::PhoneWindow,
    native_sparse_array::SparseArray,
    native_view::{ConstructorResources, HierarchyState, ViewBinding, ViewContext, ViewGroup, ViewReference},
    native_window::{Window, WindowContext},
};
use binder::binder_impl::BorrowedParcel;
use native_system_resources_client::styleables as r;
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicI32, Ordering::Relaxed}};

const VIEWS: &str = "android:menu:list";
pub(crate) const PANEL_ID: i32 = r::LIST_MENU_PRESENTER as i32;

#[derive(Default)]
struct Fields {
    adapter: Option<Arc<BaseAdapter<PanelRows>>>,
    view: Option<ViewBinding>,
}

#[derive(Default)]
struct RowSource {
    menu: Option<Arc<MenuBuilder>>,
    inflater: Option<RowInflater>,
    item_offset: i32,
}

#[derive(Clone)]
struct RowInflater {
    original: Arc<LayoutInflater>,
    // The internal ViewContext is retained with its inflater. Escaping SDK
    // leases would also root the Activity through its original Context.
    _context: Arc<dyn ViewContext>,
}

pub(crate) struct ListMenuPresenter {
    same: Weak<Self>,
    window: Weak<Window>,
    callback: Arc<dyn PresenterCallback>,
    theme: u32,
    item_layout: u32,
    id: i32,
    source: Arc<Mutex<RowSource>>,
    fields: Mutex<Fields>,
}

impl ListMenuPresenter {
    pub(crate) fn for_panel(window: &Arc<Window>, theme: u32, item_layout: u32,
        callback: Arc<dyn PresenterCallback>) -> Arc<Self> {
        Self::new(window, theme, item_layout, PANEL_ID, None, callback)
    }

    pub(super) unsafe fn from_context(window: &Arc<Window>, context: &dyn WindowContext, item_layout: u32,
        callback: Arc<dyn PresenterCallback>) -> Result<Arc<Self>> {
        let inflater = RowInflater { original: unsafe { context.layout_inflater()? },
            _context: context.view_context()? };
        Ok(Self::new(window, 0, item_layout, 0, Some(inflater), callback))
    }

    fn new(window: &Arc<Window>, theme: u32, item_layout: u32, id: i32, inflater: Option<RowInflater>,
        callback: Arc<dyn PresenterCallback>) -> Arc<Self> {
        Arc::new_cyclic(|same| Self {
            same: same.clone(), window: Arc::downgrade(window), callback, theme, item_layout, id,
            source: Arc::new(Mutex::new(RowSource { inflater, ..RowSource::default() })),
            fields: Mutex::new(Fields::default()),
        })
    }

    fn adapter(&self) -> Result<Arc<BaseAdapter<PanelRows>>> {
        let existing = lock(&self.fields).adapter.clone();
        if let Some(adapter) = existing { return Ok(adapter); }
        // Finding the expanded item can call presenters and change the source.
        let rows = PanelRows { source: self.source.clone(), item_layout: self.item_layout,
            expanded: AtomicI32::new(-1) };
        rows.find_expanded()?;
        let adapter = Arc::new(BaseAdapter::new(rows));
        let retired = lock(&self.fields).adapter.replace(adapter.clone());
        drop(retired);
        Ok(adapter)
    }

    pub(super) fn list_adapter(&self) -> Result<Arc<dyn ListAdapter>> { Ok(self.adapter()?) }

    pub(super) fn item(&self, position: i32) -> Result<Arc<MenuItem>> {
        self.adapter()?.overrides().item_impl(position)
    }

    /// The presenter is already registered with the current menu when it first asks for this view.
    pub(crate) unsafe fn menu_view(&self, parent: &ViewReference) -> Result<ViewReference> {
        let view = lock(&self.fields).view.clone();
        if let Some(view) = view { return view.rooted(); }
        let layout = lock(&self.source).inflater.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = unsafe { layout.original.inflate(r::EXPANDED_MENU_LAYOUT, Some(parent.clone()),
            false, &ConstructorResources::framework())? };
        let retired = lock(&self.fields).view.replace(view.inward_binding());
        drop(retired);
        let adapter = self.adapter()?;
        let weak = self.same.clone();
        let click: Arc<dyn ItemClickListener> = Arc::new(move |_: &ViewReference, _: Option<&ViewReference>, position, _| {
            let presenter = weak.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let menu = presenter.menu()?;
            let item = presenter.item(position)?;
            unsafe { menu.perform_item_action(Some(item), Some(presenter.as_ref()), 0)?; }
            Ok(())
        });
        let allocation = view.allocation()?;
        let list = allocation.list_view_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        list.set_expanded_menu(None, adapter, click)?;
        Ok(view)
    }

    pub(crate) fn count(&self) -> Result<i32> { self.adapter()?.count() }

    pub(crate) fn set_item_index_offset(&self, offset: i32) -> Result<()> {
        lock(&self.source).item_offset = offset;
        let displayed = lock(&self.fields).view.is_some();
        if displayed { self.update_menu_view(false)?; }
        Ok(())
    }

    fn menu(&self) -> Result<Arc<MenuBuilder>> {
        lock(&self.source).menu.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn save_hierarchy(&self, bundle: &BundleReference) -> Result<()> {
        let views: HierarchyState = Arc::new(Mutex::new(SparseArray::new()));
        let view = lock(&self.fields).view.clone();
        if let Some(view) = view {
            unsafe { view.rooted()?.allocation()?.dispatch_save_instance_state(Some(&views))? };
        }
        bundle.put_sparse_saved_states(Some(VIEWS), Some(views))
    }

    pub(crate) fn restore_hierarchy(&self, bundle: &BundleReference) -> Result<()> {
        if let Some(states) = bundle.get_sparse_saved_states(VIEWS, PhoneWindow::saved_state_creator())? {
            let view = lock(&self.fields).view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { view.rooted()?.allocation()?.dispatch_restore_instance_state(Some(&states))? };
        }
        Ok(())
    }
}

impl Presenter for ListMenuPresenter {
    fn init_for_menu(&self, context: &Arc<dyn ViewContext>, menu: &MenuBuilder) -> Result<()> {
        let menu = menu.self_arc()?;
        let layout = if self.theme != 0 {
            let themed = unsafe { InflationThemeContext::new(context.clone(), self.theme)? };
            let original = unsafe { themed.layout_inflater_from(|| {
                Ok(inflater(context.as_ref())?.inflater().clone())
            })? };
            Some(RowInflater { original, _context: themed })
        } else {
            None
        };
        let retired = {
            let mut source = lock(&self.source);
            (source.menu.replace(menu), layout.and_then(|layout| source.inflater.replace(layout)))
        };
        drop(retired);
        self.update_menu_view(false)
    }

    fn update_menu_view(&self, _changed: bool) -> Result<()> {
        let adapter = lock(&self.fields).adapter.clone();
        if let Some(adapter) = adapter {
            adapter.overrides().find_expanded()?;
            adapter.notify_data_set_changed()?;
        }
        Ok(())
    }

    fn submenu_selected(&self, submenu: &Arc<MenuBuilder>) -> Result<bool> {
        if !submenu.has_visible_items()? { return Ok(false); }
        let window = self.window.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // The child stays live on its own attached WindowManager record.
        unsafe { show_menu_dialog(submenu.clone(), &window, None, None)? };
        self.callback.submenu_opened(Some(submenu))?;
        Ok(true)
    }

    fn close_menu(&self, menu: &MenuBuilder, all: bool) -> Result<()> { self.callback.menu_closed(menu, all) }
    fn flag_action_items(&self) -> Result<bool> { Ok(false) }
    fn expand_item(&self, _menu: &MenuBuilder, _item: &Arc<MenuItem>) -> Result<bool> { Ok(false) }
    fn collapse_item(&self, _menu: &MenuBuilder, _item: &Arc<MenuItem>) -> Result<bool> { Ok(false) }
    fn id(&self) -> i32 { self.id }

    fn save_instance_state(&self) -> Result<Option<SavedState>> {
        if lock(&self.fields).view.is_none() { return Ok(None); }
        let bundle = BundleReference::new();
        self.save_hierarchy(&bundle)?;
        Ok(Some(bundle.into_saved_state()))
    }

    fn restore_instance_state(&self, state: &SavedStateLease) -> Result<()> {
        let bundle = state.bundle_state().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        self.restore_hierarchy(&bundle)
    }

    fn has_restore_target(&self) -> bool { lock(&self.fields).view.is_some() }
}

pub(crate) fn read_state(source: &BorrowedParcel<'_>) -> Result<SavedStateLease> {
    BundleReference::read_nullable(source)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .into_saved_state().rooted()
}

struct PanelRows {
    source: Arc<Mutex<RowSource>>,
    item_layout: u32,
    expanded: AtomicI32,
}

impl PanelRows {
    fn menu(&self) -> Result<Arc<MenuBuilder>> {
        lock(&self.source).menu.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn find_expanded(&self) -> Result<()> {
        let menu = self.menu()?;
        let index = match menu.expanded_item() {
            Some(expanded) => menu.with_overflow_items(|items| items.iter()
                .position(|item| Arc::ptr_eq(item, &expanded)).map_or(-1, |index| index as i32))?,
            None => -1,
        };
        self.expanded.store(index, Relaxed);
        Ok(())
    }

    fn item_impl(&self, position: i32) -> Result<Arc<MenuItem>> {
        self.menu()?.with_overflow_items(|items| {
            let mut index = position.wrapping_add(lock(&self.source).item_offset);
            let expanded = self.expanded.load(Relaxed);
            if expanded >= 0 && index >= expanded { index = index.wrapping_add(1); }
            MenuBuilder::indexed_item(items, index)
        })?
            .map_err(MenuBuilder::index_failure)
    }
}

impl BaseAdapterOverrides for PanelRows {
    fn count(&self) -> Result<i32> {
        self.menu()?.with_overflow_items(|items| (items.len() as i32).wrapping_sub(lock(&self.source).item_offset)
            .wrapping_sub(i32::from(self.expanded.load(Relaxed) >= 0)))
    }

    fn item(&self, position: i32) -> Result<Option<AdapterItem>> {
        Ok(Some(AdapterItem::Object(self.item_impl(position)?.object()?)))
    }

    fn item_id(&self, position: i32) -> Result<i64> { Ok(i64::from(position)) }

    fn view(&self, position: i32, recycled: Option<&ViewReference>, parent: Option<&ViewGroup>) -> Result<Option<ViewReference>> {
        let inflater = lock(&self.source).inflater.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let row = menu_row(&inflater.original, self.item_layout, recycled, parent)?;
        let allocation = row.allocation()?;
        let item = allocation.list_menu_item_view().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        unsafe { item.initialize(self.item_impl(position)?, 0)? };
        Ok(Some(row))
    }
}
