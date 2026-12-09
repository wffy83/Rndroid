// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original resident mWindowCallbacks ArrayList and endDragResizing. The reverse
//! loop captures only its initial size, then reads each live slot after reentry.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::ViewRootImpl;
use native_handler_runtime::CallbackFailure;
use crate::native_view_root_impl::WindowCallbacks;
use std::sync::Arc;

impl ViewRootImpl {
    /// Original addWindowCallbacks, including ArrayList's accepted null element.
    /// # Safety
    /// Same main Root/View/component/image owns the callback registration.
    pub unsafe fn add_window_callbacks(&self, callback: Option<Arc<dyn WindowCallbacks>>) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_callbacks.push(callback);
    }

    /// Original selected Decor/Object identity removal, deleting the first match.
    /// No storage guard covers the retired callback's final release.
    /// # Safety
    /// Same original main owner and complete callback/component/image lease.
    pub unsafe fn remove_window_callbacks(&self, callback: Option<&Arc<dyn WindowCallbacks>>) {
        let removed = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.window_callbacks.iter().position(|candidate| match (candidate, callback) {
                (None, None) => true,
                (Some(candidate), Some(callback)) => std::ptr::eq(
                    Arc::as_ptr(candidate).cast::<()>(), Arc::as_ptr(callback).cast::<()>()),
                _ => false,
            }).map(|index| fields.window_callbacks.remove(index))
        };
        drop(removed);
    }

    pub(super) unsafe fn end_drag_resizing(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.drag_resizing { return Ok(()); }
            fields.drag_resizing = false;
        }
        let use_renderer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .use_mt_renderer;
        if use_renderer {
            let count = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .window_callbacks.len();
            for index in (0..count).rev() {
                let entry = {
                    let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.window_callbacks.get(index).cloned()
                        .ok_or(fields.window_callbacks.len())
                };
                let callback = entry.map_err(|size| {
                    native_throwable_sdk::index_out_of_bounds_message(Some(
                        &format!("Index {index} out of bounds for length {size}")
                            .to_utf16_vec()))
                })?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                callback.on_window_drag_resize_end()?;
            }
        }
        // Not a finally: a callback failure preserves the original false
        // mDragResizing prefix without setting mFullRedrawNeeded.
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .full_redraw_needed = true;
        Ok(())
    }
}
