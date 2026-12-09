// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/MenuDialogHelper.java
//   Copyright (C) 2006 The Android Open Source Project

//! AlertController.RecycleListView shares the original ListView's rows and recycler.
use super::{AdapterViewOwner, ListClass, ListView, Result};
use crate::{native_adapter::{ItemClickListener, ListAdapter}, native_view::{ConstructorResources, ViewContext}};
use native_system_resources_client::XmlResourceParser;
use std::sync::Arc;

pub(super) const CLASS: &[u16] = crate::native_view::declaration_name!("com.android.internal.app.AlertController$RecycleListView");

impl ListView {
    pub(crate) unsafe fn new_alert_list_xml(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        parser: &mut XmlResourceParser, source_layout: u32) -> Result<Arc<Self>> {
        use crate::native_alert_controller::resources as r;
        let list = unsafe {
            Self::new_styled_list(context.clone(), ids, Some(&mut *parser), source_layout,
                [super::r::LIST_VIEW_STYLE, 0], ListClass::Alert([-1, -1]))?
        };
        let theme = unsafe { context.view_theme()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = theme.obtain_styled_attributes_xml_classified(parser, &r::RECYCLELISTVIEW, 0, 0)?;
        let padding = [attributes.get_dimension_pixel_offset(r::RECYCLELISTVIEW_PADDINGTOPNOTITLE, -1)?,
            attributes.get_dimension_pixel_offset(r::RECYCLELISTVIEW_PADDINGBOTTOMNOBUTTONS, -1)?];
        attributes.recycle_classified()?;
        list.state().class = ListClass::Alert(padding);
        Ok(list)
    }

    pub(crate) unsafe fn set_alert_decor(&self, title: bool, buttons: bool) -> Result<()> {
        if title && buttons { return Ok(()); }
        let ListClass::Alert([top, bottom]) = self.state().class else {
            return Err(native_throwable_sdk::class_cast_message(None));
        };
        let [left, normal_top, right, normal_bottom] = self.base.view().resolved_padding()?;
        unsafe { self.base.view().set_padding([left, if title { normal_top } else { top },
            right, if buttons { normal_bottom } else { bottom }]) }
    }

    pub(crate) unsafe fn prepare_alert_list(&self, click: Arc<dyn ItemClickListener>, single_choice: bool) -> Result<()> {
        self.base.set_on_item_click_listener(Some(click));
        if single_choice {
            unsafe { self.set_choice_mode(1)? };
        }
        Ok(())
    }

    pub(crate) fn set_alert_adapter(&self, adapter: Arc<dyn ListAdapter>, checked: i32, offset: i32) -> Result<()> {
        self.set_adapter(Some(adapter))?;
        if checked >= 0 {
            self.set_item_checked(checked, true)?;
            self.set_selection_from_top(checked, offset)?;
        }
        Ok(())
    }
}
