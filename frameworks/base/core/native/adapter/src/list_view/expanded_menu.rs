// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/ExpandedMenuView.java
//   Copyright (C) 2006 The Android Open Source Project

//! The original ExpandedMenuView subclass of ListView.
use super::{AdapterViewOwner, ListClass, ListView, Result, r};
use crate::{
    native_adapter::{AdapterItem, ItemClickListener, ListAdapter},
    native_menu::{MenuBuilder, MenuItem},
    native_view::{ConstructorResources, ViewContext, ViewReference},
};
use native_system_resources_client::{styleables, XmlResourceParser};
use std::sync::Arc;

pub(super) const CLASS: &[u16] =
    crate::native_view::declaration_name!("com.android.internal.view.menu.ExpandedMenuView");

#[derive(Default)]
pub(super) struct ExpandedMenu {
    menu: Option<Arc<MenuBuilder>>,
    animations: i32,
}

impl ListView {
    pub(crate) unsafe fn new_expanded_menu_xml(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        parser: &mut XmlResourceParser, source_layout: u32) -> Result<Arc<Self>> {
        let list = unsafe { Self::new_styled_list(context.clone(), ids, Some(&mut *parser),
            source_layout, [r::LIST_VIEW_STYLE, 0], ListClass::ExpandedMenu(ExpandedMenu::default()))? };
        let theme = unsafe { context.view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = theme.obtain_styled_attributes_xml_classified(
            parser, &[styleables::WINDOW[styleables::WINDOW_WINDOWANIMATIONSTYLE]], 0, 0)?;
        let animations = attributes.get_resource_id_classified(0, 0)?;
        attributes.recycle_classified()?;
        list.state().class = ListClass::ExpandedMenu(ExpandedMenu { menu: None, animations });
        let weak = Arc::downgrade(&list);
        let on_click: Arc<dyn ItemClickListener> = Arc::new(move |_: &ViewReference, _: Option<&ViewReference>, position, _| {
            let list = weak.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let adapter = list.adapter()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let item = match adapter.item(position)? {
                None => None,
                Some(AdapterItem::Object(item)) => Some(MenuItem::from_object(&item)?),
                Some(AdapterItem::Text(_)) => return Err(native_throwable_sdk::class_cast_message(None)),
            };
            let menu = match &list.state().class {
                ListClass::ExpandedMenu(expanded) => expanded.menu.clone(),
                _ => return Err(native_throwable_sdk::class_cast_message(None)),
            }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { menu.perform_item_action(item, None, 0)?; }
            Ok(())
        });
        list.base.set_on_item_click_listener(Some(on_click));
        Ok(list)
    }

    pub(crate) fn set_expanded_menu(&self, menu: Option<Arc<MenuBuilder>>,
        adapter: Arc<dyn ListAdapter>, click: Arc<dyn ItemClickListener>) -> Result<()> {
        let retired = {
            let mut state = self.state();
            let ListClass::ExpandedMenu(expanded) = &mut state.class else {
                return Err(native_throwable_sdk::class_cast_message(None));
            };
            std::mem::replace(&mut expanded.menu, menu)
        };
        drop(retired);
        self.set_adapter(Some(adapter))?;
        self.base.set_on_item_click_listener(Some(click));
        Ok(())
    }

    pub(crate) fn expanded_menu_animations(&self) -> Result<i32> {
        match &self.state().class {
            ListClass::ExpandedMenu(menu) => Ok(menu.animations),
            _ => Err(native_throwable_sdk::class_cast_message(None)),
        }
    }
}
