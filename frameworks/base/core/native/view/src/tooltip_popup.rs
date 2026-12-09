// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/TooltipPopup.java
//   Copyright (C) 2016 The Android Open Source Project

//! Original TooltipPopup window and position in its application window.
use super::{ConstructorResources, ViewBinding, ViewContext, ViewReference};
use crate::{
    native_layout_inflater::LayoutInflaterReference,
    native_spannable::TextRef,
    native_window_manager_global_registry::WindowManagerGlobal,
    native_window_manager_impl::WindowManagerReference,
    native_window_manager_layout_params::{WindowAttributes, WindowAttributesReference},
};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{styleables as r, ResourceReadError};
use std::sync::{atomic::Ordering::Relaxed, Arc, PoisonError};

type Result<T> = std::result::Result<T, CallbackFailure>;

pub(super) struct TooltipPopup {
    context: Arc<dyn ViewContext>,
    content: ViewBinding,
    message: ViewBinding,
    window: WindowAttributesReference,
}

impl TooltipPopup {
    pub(super) unsafe fn new(context: Arc<dyn ViewContext>) -> Result<Arc<Self>> {
        let inflater = unsafe { context.layout_inflater_reference()? };
        let inflater = unsafe { LayoutInflaterReference::from_borrowed_reference(&inflater) }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let content = unsafe {
            inflater.inflate(
                r::TOOLTIP_LAYOUT,
                None,
                false,
                &ConstructorResources::framework(),
            )?
        };
        let message = content
            .find_view_by_id(r::TOOLTIP_MESSAGE as i32)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if message.allocation()?.text_view_superclass().is_none() {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        let resources = unsafe { context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let title = unsafe {
            crate::native_system_resources::resources_text(&resources, r::TOOLTIP_POPUP_TITLE)?
        };
        let title = title.text().to_utf16()?;
        let attributes = Arc::new(WindowAttributes::default());
        *attributes
            .title
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(title.into());
        *attributes
            .package_name
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = context.op_package_name()?.map(Into::into);
        attributes.window_type.store(1005, Relaxed); // TYPE_APPLICATION_ABOVE_SUB_PANEL
        attributes.width.store(-2, Relaxed);
        attributes.height.store(-2, Relaxed);
        attributes.format.store(-3, Relaxed); // PixelFormat.TRANSLUCENT
        attributes.flags.store(8 | 16, Relaxed); // NOT_FOCUSABLE | NOT_TOUCHABLE
        attributes
            .window_animations
            .store(r::TOOLTIP_ANIMATION as i32, Relaxed);
        Ok(Arc::new(Self {
            context,
            content: content.inward_binding(),
            message: message.inward_binding(),
            window: WindowAttributesReference::from_attributes(attributes),
        }))
    }

    unsafe fn window_manager(&self) -> Result<WindowManagerReference> {
        let reference = self
            .context
            .window_manager_reference()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { WindowManagerReference::from_sdk_reference(&reference) }
    }

    pub(super) unsafe fn show(
        &self,
        anchor: &ViewReference,
        x: i32,
        y: i32,
        from_touch: bool,
        text: &TextRef,
    ) -> Result<()> {
        if self.content.inherited_view().parent()?.is_some() {
            unsafe { self.hide()? };
        }
        let message = self.message.rooted()?;
        message.with_read(|read| unsafe {
            message
                .allocation()?
                .text_view_superclass()
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?
                .set_text_sequence_super(Some(text.rooted()), read)
        })?;
        let content = self.content.rooted()?;
        unsafe { self.position(&content, anchor, [x, y], from_touch)? };
        unsafe {
            self.window_manager()?
                .add_view(Some(&content), &self.window)
        }
    }

    pub(super) unsafe fn hide(&self) -> Result<()> {
        if self.content.inherited_view().parent()?.is_some() {
            let content = self.content.rooted()?;
            unsafe { self.window_manager()?.remove_view(&content)? };
        }
        Ok(())
    }

    unsafe fn position(
        &self,
        content: &ViewReference,
        anchor: &ViewReference,
        [x, y]: [i32; 2],
        from_touch: bool,
    ) -> Result<()> {
        let view = anchor.view();
        let token = view.application_window_token();
        let params = self.window.attributes();
        *params.token.lock().unwrap_or_else(PoisonError::into_inner) = token.clone();
        let resources = unsafe { self.context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let dimension = |id| {
            resources
                .dimension_offset(id)
                .map_err(ResourceReadError::into_callback_failure)
        };
        let threshold = dimension(r::TOOLTIP_PRECISE_ANCHOR_THRESHOLD)?;
        let offset_x = if view.width() >= threshold {
            x
        } else {
            view.width() / 2
        };
        let (below, above) = if view.height() >= threshold {
            let extra = dimension(r::TOOLTIP_PRECISE_ANCHOR_EXTRA_OFFSET)?;
            (y.wrapping_add(extra), y.wrapping_sub(extra))
        } else {
            (view.height(), 0)
        };
        params.gravity.store(49, Relaxed); // TOP | CENTER_HORIZONTAL
        let offset = dimension(if from_touch {
            r::TOOLTIP_Y_OFFSET_TOUCH
        } else {
            r::TOOLTIP_Y_OFFSET_NON_TOUCH
        })?;
        let Some(app) = WindowManagerGlobal::get_instance().window_view_for_token(token.as_ref())
        else {
            crate::log_println::println(
                6,
                super::declaration_name!("TooltipPopup"),
                super::declaration_name!("Cannot find app view"),
            );
            return Ok(());
        };
        let visible = unsafe { app.view().window_display_frame(true)? };
        let mut anchor_pos = [0; 2];
        let mut app_pos = [0; 2];
        unsafe {
            app.view().location_on_screen(Some(&mut app_pos))?;
            view.location_on_screen(Some(&mut anchor_pos))?;
        }
        let x = anchor_pos[0].wrapping_sub(app_pos[0]);
        let y = anchor_pos[1].wrapping_sub(app_pos[1]);
        params.x.store(
            x.wrapping_add(offset_x)
                .wrapping_sub(app.view().width() / 2),
            Relaxed,
        );
        unsafe { content.measure(0, 0)? };
        let height = content.view().measured_height();
        let y_above = y
            .wrapping_add(above)
            .wrapping_sub(offset)
            .wrapping_sub(height);
        let y_below = y.wrapping_add(below).wrapping_add(offset);
        let chosen = if from_touch {
            if y_above >= 0 {
                y_above
            } else {
                y_below
            }
        } else if y_below.wrapping_add(height) <= visible.height() {
            y_below
        } else {
            y_above
        };
        params.y.store(chosen, Relaxed);
        Ok(())
    }
}
