// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! View owns context menu creation and traverses the real parent chain.
use super::{View, ViewReference};
use crate::{native_adapter::context_menu_info::AdapterContextMenuInfo, native_menu::MenuBuilder};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, PoisonError};

type Result<T> = std::result::Result<T, CallbackFailure>;
pub(crate) type ContextMenuListener = dyn Fn(
    &MenuBuilder, &ViewReference, Option<&Arc<AdapterContextMenuInfo>>,
) -> Result<()> + Send + Sync;

impl View {
    /// Same hierarchy and receiver owner, including the original listener replacement.
    pub(crate) unsafe fn set_context_menu_listener(&self, listener: Option<Arc<ContextMenuListener>>) -> Result<()> {
        if !self.is_long_clickable() {
            unsafe { self.set_long_clickable(true)? };
        }
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut fields.context_menu_listener, listener)
        };
        drop(retired);
        Ok(())
    }

    pub(crate) unsafe fn show_context_menu(&self, point: Option<[f32; 2]>) -> Result<bool> {
        let view = self.reference()?;
        let receiver = view.allocation()?;
        if let Some(list) = receiver.list_view_superclass() {
            return unsafe { list.show_list_context_menu(&view, point) };
        }
        unsafe { self.show_context_menu_super(&view, point) }
    }

    pub(crate) unsafe fn show_context_menu_super(&self, view: &ViewReference, point: Option<[f32; 2]>) -> Result<bool> {
        let parent = self.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { parent.show_context_menu_for_child(Some(view), point) }
    }
}

pub(crate) unsafe fn create_context_menu(view: &ViewReference, menu: &MenuBuilder) -> Result<()> {
    let mut current = view.clone();
    loop {
        let receiver = current.allocation()?;
        let info = receiver.list_view_superclass().and_then(|list| list.context_menu_info());
        menu.set_context_menu_info(info.clone());
        unsafe { receiver.on_create_context_menu(menu)? };
        let listener = current.view().fields.lock().unwrap_or_else(PoisonError::into_inner)
            .context_menu_listener.clone();
        if let Some(listener) = listener {
            listener(menu, &current, info.as_ref())?;
        }
        menu.set_context_menu_info(None);
        let Some(parent) = current.view().parent()?.and_then(|parent| parent.field_view()) else { return Ok(()); };
        current = parent.reference()?;
    }
}
