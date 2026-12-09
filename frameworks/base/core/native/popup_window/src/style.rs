// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/PopupWindow.java
//   Copyright (C) 2007 The Android Open Source Project

//! PopupWindow(Context, AttributeSet, defStyleAttr, defStyleRes).
use super::{r, ContextLease, ContextOwnership, PopupWindow, Result};
use crate::{
    native_transition::{self, Transition},
    native_view::ViewContext,
};
use native_system_resources_client::{ThemedTypedArray, XmlResourceParser};
use std::sync::Arc;

impl PopupWindow {
    pub(crate) unsafe fn for_primary_action_mode(context: Arc<dyn ViewContext>, style: u32)
        -> Result<Arc<Self>> {
        let popup = Self::new_styled(context, None, [style, 0], ContextOwnership::Standalone)?;
        {
            let mut state = popup.state();
            state.options.window_type = 2; // TYPE_APPLICATION
            state.options.dimensions = [-1, -2];
        }
        Ok(popup)
    }

    pub(crate) unsafe fn for_list_text_filter(context: Arc<dyn ViewContext>) -> Result<Arc<Self>> {
        let popup = unsafe {
            Self::new_styled(context, None, [r::POPUP_WINDOW_STYLE, 0], ContextOwnership::Standalone)?
        };
        {
            let mut state = popup.state();
            state.options.focusable = false;
            state.options.touchable = false;
            state.options.input_method_mode = 2; // INPUT_METHOD_NOT_NEEDED
            state.options.dimensions = [-2; 2]; // WRAP_CONTENT
        }
        unsafe { popup.set_background(None)? };
        Ok(popup)
    }

    pub(crate) fn set_animation_style(&self, style: i32) {
        self.state().options.animation_style = style;
    }

    pub(super) unsafe fn new_styled(
        context: Arc<dyn ViewContext>,
        parser: Option<&mut XmlResourceParser>,
        style: [u32; 2],
        ownership: ContextOwnership,
    ) -> Result<Arc<Self>> {
        let popup = Self::allocate();
        let lease = Arc::new(ContextLease::new(context, ownership)?);
        popup.state().context = Some(lease.clone());
        let manager = lease.manager()?;
        popup.state().manager = manager;
        let context = lease.context.as_ref();

        let theme = unsafe { context.view_theme()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = if let Some(parser) = parser {
            theme.obtain_styled_attributes_xml_classified(
                parser,
                &r::POPUPWINDOW,
                style[0],
                style[1],
            )?
        } else {
            theme.obtain_styled_attributes_null_classified(&r::POPUPWINDOW, style[0], style[1])?
        };
        let drawable = crate::native_system_resources::styled_drawable(
            &attributes,
            r::POPUPWINDOW_POPUPBACKGROUND,
        )?
        .map(|drawable| Arc::new(std::sync::Mutex::new(drawable)));
        let elevation = attributes.get_dimension_classified(r::POPUPWINDOW_POPUPELEVATION, 0.0)?;
        let overlap = attributes.get_boolean_classified(r::POPUPWINDOW_OVERLAPANCHOR, false)?;
        let animation = if present_or_empty(&attributes, r::POPUPWINDOW_POPUPANIMATIONSTYLE)? {
            let resource =
                attributes.get_resource_id_classified(r::POPUPWINDOW_POPUPANIMATIONSTYLE, 0)?;
            if resource as u32 == r::LEGACY_ANIMATION {
                -1
            } else {
                resource
            }
        } else {
            -1
        };
        let enter = unsafe { load(context, &attributes, r::POPUPWINDOW_POPUPENTERTRANSITION)? };
        let exit = if present_or_empty(&attributes, r::POPUPWINDOW_POPUPEXITTRANSITION)? {
            unsafe { load(context, &attributes, r::POPUPWINDOW_POPUPEXITTRANSITION)? }
        } else {
            enter.as_ref().map(|enter| enter.clone_transition())
        };
        attributes.recycle_classified()?;
        {
            let mut state = popup.state();
            state.options.elevation = elevation;
            state.options.overlap_anchor = overlap;
            state.options.animation_style = animation;
            state.enter_transition = enter;
            state.exit_transition = exit;
        }
        unsafe { popup.set_background(drawable)? };
        Ok(popup)
    }
}

fn present_or_empty(attributes: &ThemedTypedArray, index: usize) -> Result<bool> {
    let (_, raw) = attributes.original_text_value(index)?;
    Ok(raw[0] != 0 || raw[1] == 1) // TYPE_NULL with DATA_NULL_EMPTY denotes @empty.
}

unsafe fn load(
    context: &dyn ViewContext,
    attributes: &ThemedTypedArray,
    index: usize,
) -> Result<Option<Arc<Transition>>> {
    let resource = attributes.get_resource_id_classified(index, 0)? as u32;
    if resource == 0 || resource == r::NO_TRANSITION {
        return Ok(None);
    }
    Ok(
        unsafe { native_transition::inflate_transition(context, resource)? }
            .filter(|transition| transition.transition_count() != Some(0)),
    )
}
