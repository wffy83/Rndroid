// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListPopupWindow.java
//   Copyright (C) 2010 The Android Open Source Project

//! ListPopupWindow's optional prompt uses the original weighted LinearLayout.
use super::{ListPopupWindow, Result, MATCH_PARENT};
use crate::{
    native_adapter::list_view::ListView,
    native_linear_layout::{LayoutParams as LinearParams, LinearLayout},
    native_view::{
        ConstructorResources, LayoutParamsObject, MeasureSpec, ViewObject, ViewReference,
    },
};
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;

const POSITION_PROMPT_ABOVE: i32 = 0;
const POSITION_PROMPT_BELOW: i32 = 1;
const VERTICAL: i32 = 1;

impl ListPopupWindow {
    pub(super) unsafe fn set_prompt_view(&self, prompt: Option<ViewReference>) -> Result<()> {
        let showing = self.popup.is_showing();
        if showing {
            unsafe { self.remove_prompt_view()? };
        }
        let retired = std::mem::replace(&mut self.fields().prompt, prompt);
        drop(retired);
        if showing {
            unsafe { self.show()? };
        }
        Ok(())
    }

    pub(super) unsafe fn remove_prompt_view(&self) -> Result<()> {
        let prompt = self.fields().prompt.clone();
        let Some(prompt) = prompt else { return Ok(()) };
        let Some(parent) = prompt
            .view()
            .parent()?
            .and_then(|parent| parent.inherited_group())
        else {
            return Ok(());
        };
        let source = parent.view().reference()?;
        unsafe { parent.remove_view(Some(prompt.allocation()?), Some(&source), Some(&prompt)) }
    }

    pub(super) unsafe fn install_popup_content(&self, list: &Arc<ListView>) -> Result<i32> {
        let list_view = list.inherited_view().reference()?;
        let prompt = self.fields().prompt.clone();
        let Some(prompt) = prompt else {
            unsafe { self.publish_content(list, list_view)? };
            return Ok(0);
        };
        let container = unsafe {
            LinearLayout::new_context(self.context.clone(), &ConstructorResources::framework())?
        };
        container.set_orientation(VERTICAL)?;
        let reference = container.inherited_view().reference()?;
        let group = reference
            .allocation()?
            .inherited_group()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let position = self.fields().prompt_position;
        let add_prompt = || unsafe {
            group.add_view_at_in_source(Some(prompt.allocation()?), -1, Some(&prompt), Some(&reference))
        };
        let add_list = || unsafe {
            let params: Arc<dyn LayoutParamsObject> = LinearParams::with_weight(MATCH_PARENT, 0, 1.0);
            group.add_view_in_source(Some(list_view.allocation()?), -1, params, Some(&list_view), Some(&reference))
        };
        let installed = (|| {
            match position {
                POSITION_PROMPT_ABOVE => {
                    add_prompt()?;
                    add_list()?;
                }
                POSITION_PROMPT_BELOW => {
                    add_list()?;
                    add_prompt()?;
                }
                _ => {
                    crate::log_println::println(
                        6,
                        crate::native_view::declaration_name!("ListPopupWindow"),
                        &format!("Invalid hint position {position}").to_utf16_vec(),
                    );
                }
            }
            let width = self.fields().dimensions[0];
            let width_spec = if width >= 0 {
                MeasureSpec::make(width, MeasureSpec::AT_MOST)
            } else {
                MeasureSpec::UNSPECIFIED
            };
            unsafe { prompt.measure(width_spec, MeasureSpec::UNSPECIFIED)? };
            let height = measured_prompt_height(&prompt)?;
            unsafe { self.publish_content(list, reference.clone())? };
            Ok(height)
        })();
        if installed.is_err() && !self.shows_content(&reference) {
            // An application callback can retain this container or move a child.
            // Remove only the children this attempt still owns.
            for child in [&list_view, &prompt] {
                let parent = child.view().parent().ok().flatten().and_then(|parent| parent.inherited_group());
                if parent.is_some_and(|parent| Arc::ptr_eq(&parent, &group)) {
                    if let Ok(view) = child.allocation() {
                        let _ = unsafe { group.remove_view(Some(view), Some(&reference), Some(child)) };
                    }
                }
            }
        }
        installed
    }

    unsafe fn publish_content(&self, list: &Arc<ListView>, content: ViewReference) -> Result<()> {
        if !self.fields().list.as_ref().is_some_and(|current| Arc::ptr_eq(current, list)) {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        unsafe { self.popup.set_content(Some(content)) }
    }

    fn shows_content(&self, content: &ViewReference) -> bool {
        let popup = self.popup.state();
        popup.showing && popup.content.as_ref().is_some_and(|current| Arc::ptr_eq(current.view(), content.view()))
    }

    pub(super) fn prompt_height(&self) -> Result<i32> {
        let prompt = self.fields().prompt.clone();
        let Some(prompt) = prompt else { return Ok(0) };
        measured_prompt_height(&prompt)
    }
}

fn measured_prompt_height(prompt: &ViewReference) -> Result<i32> {
    let parameters = prompt.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let margins = parameters.group_parameters()
        .filter(|parameters| parameters.is_linear_layout())
        .and_then(|parameters| parameters.margin_fields())
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    let [_, top, _, bottom] = margins.margins();
    Ok(prompt.view().measured_height().wrapping_add(top).wrapping_add(bottom))
}
