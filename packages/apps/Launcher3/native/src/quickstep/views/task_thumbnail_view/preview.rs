// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original TaskThumbnailView's data, shader, and cancellable visible-card loading.
use super::TaskThumbnailView;
use crate::quickstep::{
    task_thumbnail_cache::{TaskThumbnailCache, ThumbnailRequest},
    util::task_key_lru_cache::CacheKey,
};
use native_graphics_shader_client::{Shader, TileMode};
use native_handler_runtime::CallbackFailure;
use native_systemui_shared::thumbnail_data::ThumbnailData;
use native_view_client::{View, ViewResult};
use std::sync::Arc;

type Result<T> = std::result::Result<T, CallbackFailure>;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub(super) struct PreviewLayout {
    pub rotation: i32,
    pub large_screen: bool,
}

#[derive(Default)]
pub(super) struct Preview {
    pub visible: bool,
    pub locked: bool,
    removed: bool,
    key: Option<CacheKey>,
    layout: PreviewLayout,
    generation: u64,
    requested_resolution: Option<bool>,
    request: Option<ThumbnailRequest>,
    pub data: Option<Arc<ThumbnailData>>,
    pub shader: Option<Shader>,
}

impl Preview {
    fn clear_request(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.requested_resolution = None;
        if let Some(request) = self.request.take() { request.cancel(); }
    }
}
impl Drop for Preview {
    fn drop(&mut self) { self.clear_request(); }
}

impl TaskThumbnailView {
    pub(in crate::quickstep::views) unsafe fn bind_task(&self, view: &View,
        binding: Option<(CacheKey, bool)>) -> Result<()> {
        {
            let mut preview = self.preview.borrow_mut();
            preview.clear_request();
            preview.visible = false;
            preview.removed = false;
            preview.key = binding.map(|(key, _)| key);
            preview.locked = binding.is_some_and(|(_, locked)| locked);
        }
        unsafe { self.replace_thumbnail(view, None) }
    }

    pub(in crate::quickstep::views) unsafe fn update_visibility(&self, receiver: &ViewResult,
        load: Option<(&Arc<TaskThumbnailCache>, i32, bool)>, force: bool) -> Result<()> {
        let Some((cache, rotation, large_screen)) = load else {
            let had_data = {
                let mut preview = self.preview.borrow_mut();
                if !preview.visible && preview.data.is_none() { return Ok(()); }
                preview.visible = false;
                preview.clear_request();
                preview.data.is_some()
            };
            if had_data { unsafe { self.replace_thumbnail(receiver.view(), None) }?; }
            return Ok(());
        };
        let layout = PreviewLayout { rotation, large_screen };
        let low_res = !cache.high_res_loading_state().is_enabled();
        let (changed, request) = {
            let mut preview = self.preview.borrow_mut();
            let changed = preview.layout != layout;
            preview.layout = layout;
            preview.visible = true;
            if preview.request.as_ref().is_some_and(|request| !request.is_pending()) {
                preview.clear_request();
            }
            let request = match preview.key {
                Some(key) if !preview.locked && !preview.removed
                    && !preview.data.as_ref().is_some_and(|value| value.matches_resolution(low_res))
                    && (force || preview.requested_resolution != Some(low_res)) => {
                    preview.clear_request();
                    preview.requested_resolution = Some(low_res);
                    Some((key, preview.generation))
                }
                _ => None,
            };
            (changed, request)
        };
        if changed { unsafe { self.update_thumbnail_matrix(receiver.view()) }?; }
        let Some((key, generation)) = request else { return Ok(()); };
        let original = receiver.weak_binding()?;
        let load = cache.load(key, low_res, Arc::new(move |thumbnail| unsafe {
            if !original.is_alive() { return Ok(()); }
            let receiver = original.rooted()?;
            TaskThumbnailView::with_result(&receiver, |view| {
                let current = {
                    let mut preview = view.preview.borrow_mut();
                    let current = preview.visible && !preview.locked && !preview.removed
                        && preview.key == Some(key) && preview.generation == generation;
                    if current { preview.request.take(); }
                    current
                };
                if current { view.replace_thumbnail(receiver.view(), Some(thumbnail))?; }
                Ok(())
            })
        }));
        let mut preview = self.preview.borrow_mut();
        if preview.generation != generation {
            if let Ok(Some(request)) = &load { request.cancel(); }
            return load.map(|_| ());
        }
        match load {
            Ok(request) => { preview.request = request; Ok(()) }
            Err(error) => { preview.clear_request(); Err(error) }
        }
    }

    pub(in crate::quickstep::views) unsafe fn on_snapshot_changed(&self, view: &View,
        task: i32, data: &Arc<ThumbnailData>) -> Result<()> {
        let use_data = {
            let mut preview = self.preview.borrow_mut();
            if preview.locked || preview.removed || !preview.key.is_some_and(|key| key.id == task) {
                return Ok(());
            }
            preview.clear_request();
            preview.visible
        };
        if use_data { unsafe { self.replace_thumbnail(view, Some(data.clone())) }?; }
        Ok(())
    }

    pub(in crate::quickstep::views) fn stop_removed_task_load(&self, id: i32) {
        let mut preview = self.preview.borrow_mut();
        if preview.key.is_some_and(|key| key.id == id) {
            preview.removed = true;
            preview.clear_request();
        }
    }

    unsafe fn replace_thumbnail(&self, view: &View, data: Option<Arc<ThumbnailData>>) -> Result<()> {
        let data = data.filter(|thumbnail| thumbnail.bitmap.is_some());
        let shader = if let Some(bitmap) = data.as_ref().and_then(|data| data.bitmap.as_ref()) {
            bitmap.prepare_to_draw()?;
            Some(native_bitmap_client::Bitmap::shader(Some(bitmap), TileMode::Clamp, TileMode::Clamp)?)
        } else { None };
        self.paint.borrow_mut().as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_shader(shader.as_ref())?;
        let retired = {
            let mut preview = self.preview.borrow_mut();
            (std::mem::replace(&mut preview.data, data), std::mem::replace(&mut preview.shader, shader))
        };
        drop(retired);
        unsafe { self.update_thumbnail_matrix(view) }
    }

    pub(super) unsafe fn update_thumbnail_matrix(&self, view: &View) -> Result<()> {
        let helper = self.preview_position_helper.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        helper.clear_orientation_change();
        let (data, shader, layout) = {
            let preview = self.preview.borrow();
            (preview.data.clone(), preview.shader.clone(), preview.layout)
        };
        if let (Some(data), Some(shader)) = (data, shader) {
            let bitmap = data.bitmap.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let size = [bitmap.width()?, bitmap.height()?];
            self.preview_rect.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .set([0, 0, size[0], size[1]])?;
            helper.update_thumbnail_matrix(size, &data, view.measured_size()?, layout.large_screen,
                layout.rotation, view.layout_direction()? == 1)?;
            shader.set_local_matrix(Some(&helper.matrix))?;
        }
        view.invalidate()
    }
}
