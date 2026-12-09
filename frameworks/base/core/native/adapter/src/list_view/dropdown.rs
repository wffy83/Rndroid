// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/DropDownListView.java
//   Copyright (C) 2015 The Android Open Source Project
// frameworks/base/core/java/android/widget/MenuPopupWindow.java
//   Copyright (C) 2015 The Android Open Source Project

//! DropDownListView extends the same ListView owner and RecycleBin.
use super::{ListView, MenuHoverListener, MenuNavigation, Result};
use crate::{
    native_adapter::{
        view::AdapterViewOwner, AdapterItem, ItemClickListener, ItemSelectedListener, ListAdapter,
    },
    native_view::{
        ConstructorResources, DrawableReference, ViewContext, ViewObject, ViewReference,
    },
};
use std::sync::{Arc, Weak};

pub(super) struct Dropdown {
    pub(super) hijack_focus: bool,
    pub(super) selection_hidden: bool,
    pub(super) draws_pressed: bool,
    menu_class: bool,
    /// MenuNavigation / strong member / menu keys and hover / released with the list.
    pub(super) menu: Option<Arc<MenuNavigation>>,
}

impl Dropdown {
    pub(super) fn class_name(&self) -> &'static [u16] {
        if self.menu_class {
            crate::native_view::declaration_name!(
                "android.widget.MenuPopupWindow$MenuDropDownListView"
            )
        } else {
            crate::native_view::declaration_name!("android.widget.DropDownListView")
        }
    }
}

impl ListView {
    pub(super) unsafe fn obtain_list_row(
        &self,
        position: i32,
        is_scrap: &mut bool,
    ) -> Result<ViewReference> {
        let row = self
            .binding
            .recycler()
            .obtain_view(self, position, is_scrap)?;
        if self.state().class.dropdown().is_some() {
            let allocation = row.allocation()?;
            let text = allocation.text_view_superclass().map(|text| text.text_view_owner());
            if let Some(text) = text {
                unsafe { text.set_horizontally_scrolling(true) }
                    .inspect_err(|_| self.retire_failed_row(&row))?;
            }
        }
        Ok(row)
    }

    /// Original DropDownListView(Context, hijackFocus) and transparent cache hint.
    /// # Safety
    /// The same Context and original View owner stay live through construction.
    pub(crate) unsafe fn new_dropdown(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        hijack_focus: bool,
    ) -> Result<Arc<Self>> {
        unsafe { Self::new_dropdown_list(context, ids, hijack_focus, super::r::DROPDOWN_LIST_VIEW_STYLE, None) }
    }

    /// # Safety
    /// The menu's original Context and View owner remain live.
    pub(crate) unsafe fn new_menu_dropdown(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        hijack_focus: bool,
        listener: Weak<dyn MenuHoverListener>,
    ) -> Result<Arc<Self>> {
        unsafe {
            Self::new_dropdown_list(context, ids, hijack_focus, super::r::DROPDOWN_LIST_VIEW_STYLE, Some(listener))
        }
    }

    unsafe fn new_dropdown_list(
        context: Arc<dyn ViewContext>,
        ids: &ConstructorResources,
        hijack_focus: bool,
        style_attribute: u32,
        menu_listener: Option<Weak<dyn MenuHoverListener>>,
    ) -> Result<Arc<Self>> {
        let state = Dropdown {
            hijack_focus,
            selection_hidden: false,
            draws_pressed: false,
            menu_class: menu_listener.is_some(),
            menu: None,
        };
        let list = unsafe {
            Self::new_styled_list(
                context,
                ids,
                None,
                0,
                [style_attribute, 0],
                super::ListClass::Dropdown(state),
            )?
        };
        list.set_cache_color_hint(0)?;
        if let Some(listener) = menu_listener {
            let context = list.base.view().context()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let resources = unsafe { context.view_resources()? }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let configuration = crate::native_system_resources::configuration_for_resources(&resources)?;
            let rtl = configuration.with_fields(|configuration| configuration.screen_layout & 0xc0 == 0x80);
            let navigation = MenuNavigation::new(rtl, listener);
            list.state().class.dropdown_mut().expect("new Dropdown list").menu = Some(navigation);
        }
        Ok(list)
    }

    pub(super) fn hijacks_focus(&self) -> bool {
        self.state()
            .class
            .dropdown()
            .is_some_and(|dropdown| dropdown.hijack_focus)
    }

    pub(crate) fn add_dropdown_header(self: &Arc<Self>, view: &ViewReference) -> Result<()> {
        self.binding.add_header_view(self, Some(view), None, false)
    }

    pub(crate) fn bind_dropdown_adapter(
        &self,
        adapter: Option<Arc<dyn ListAdapter>>,
    ) -> Result<()> {
        self.set_adapter(adapter)
    }

    /// # Safety
    /// Both original Drawable and View are retained on their hierarchy owner.
    pub(crate) unsafe fn set_dropdown_selector(&self, selector: DrawableReference) -> Result<()> {
        unsafe { self.set_selector(Some(selector)) }
    }

    pub(crate) fn select_dropdown_item(&self, position: i32) -> Result<()> {
        self.set_selection(position)
    }

    pub(crate) fn clear_dropdown_selection(&self) -> Result<()> {
        self.set_dropdown_selection_hidden(true);
        self.hide_selector()?;
        self.inherited_view().request_layout()
    }

    pub(super) fn clear_dropdown_selected_positions(&self) -> Result<()> {
        self.base.set_selected_position_int(self, super::INVALID_POSITION)?;
        self.base.set_next_selected_position_int(self, super::INVALID_POSITION)
    }

    pub(crate) fn set_dropdown_selection_hidden(&self, hidden: bool) {
        if let Some(dropdown) = self.state().class.dropdown_mut() {
            dropdown.selection_hidden = hidden;
        }
    }

    pub(crate) fn check_dropdown_selection(&self, position: i32) -> Result<()> {
        self.set_dropdown_selection_hidden(false);
        self.set_selection(position)?;
        if self.binding.choices().mode != 0 {
            self.set_item_checked(position, true)?;
        }
        Ok(())
    }

    pub(crate) fn dropdown_selection_identity(&self) -> (i32, i64) {
        let state = self.base.state();
        (state.next_selected_position, state.next_selected_row_id)
    }

    pub(crate) fn dropdown_selected_item(&self) -> Result<Option<AdapterItem>> {
        self.base.selected_item(self)
    }

    pub(crate) fn dropdown_selected_view(&self) -> Result<Option<ViewReference>> {
        self.selected_view()
    }

    pub(crate) fn dropdown_row(&self, position: i32) -> Result<Option<ViewReference>> {
        self.child(position.wrapping_sub(self.base.first_visible_position()))
    }

    pub(crate) fn dropdown_adapter(&self) -> Option<Arc<dyn ListAdapter>> {
        self.binding.adapter()
    }

    pub(crate) fn dropdown_row_counts(&self) -> (i32, i32) {
        (self.base.count(), self.base.group().child_count() as i32)
    }

    pub(crate) fn set_dropdown_item_click_listener(&self, click: Option<Arc<dyn ItemClickListener>>) {
        self.base.set_on_item_click_listener(click);
    }

    pub(crate) fn set_dropdown_item_selected_listener(&self, selected: Arc<dyn ItemSelectedListener>) {
        self.base.set_on_item_selected_listener(Some(selected));
    }

    pub(crate) fn dropdown_selectable_position(&self, position: i32, down: bool) -> Result<i32> {
        self.look_for_selectable_position(position, down)
    }

    /// # Safety
    /// The actual adapter and recycled rows remain live on the same UI owner.
    pub(crate) unsafe fn measure_dropdown_children(&self, width: i32, maximum: i32) -> Result<i32> {
        unsafe { self.measure_height_of_children(width, 0, -1, maximum, -1) }
    }
}
