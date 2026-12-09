// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/ViewGroupOverlay.java
//   Copyright (C) 2013 The Android Open Source Project
// frameworks/base/core/java/android/view/ViewOverlay.java
//   Copyright (C) 2013 The Android Open Source Project

//! ViewOverlay and ViewGroupOverlay on the original parentless overlay ViewGroup.
use super::{
    AttachInfo, ConstructorResources, DrawableReference, DrawingCanvas, View, ViewGroup,
    ViewGroupLayout, ViewObject, ViewReadLoan, ViewReference,
};
use crate::native_graphics_drawable::BackgroundDrawableCallback;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, PoisonError, Weak},
};

struct DrawableEntry {
    reference: DrawableReference,
    identity: usize,
}

pub(crate) struct OverlayViewGroup {
    /// Original group / strong member / owns overlay children / overlay retirement.
    group: Arc<ViewGroup>,
    /// Actual host / back edge / invalidation and reparent coordinates / host retirement.
    host: Weak<View>,
    /// Overlay drawables / strong members / draw and callbacks / remove, clear or overlay retirement.
    drawables: Mutex<Vec<DrawableEntry>>,
}

impl View {
    /// # Safety
    /// The original View and Context remain live on their UI owner.
    pub(crate) unsafe fn overlay(
        self: &Arc<Self>,
    ) -> Result<Arc<OverlayViewGroup>, CallbackFailure> {
        if let Some(overlay) = self.existing_overlay() {
            return Ok(overlay);
        }
        let context = self
            .context()
            .cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let name = super::declaration_name!("android.view.ViewOverlay$OverlayViewGroup");
        let group =
            unsafe { ViewGroup::new_context(context, name, &ConstructorResources::framework())? };
        let overlay = Arc::new(OverlayViewGroup {
            group,
            host: Arc::downgrade(self),
            drawables: Mutex::new(Vec::new()),
        });
        let allocation: Arc<dyn ViewObject> = overlay.clone();
        overlay.group.view().bind_allocation(&allocation);
        overlay
            .group
            .view()
            .publish_attach_info(self.attach_info())?;
        unsafe { overlay.resize(self.width(), self.height())? };
        let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(fields.overlay.get_or_insert(overlay).clone())
    }

    pub(super) fn existing_overlay(&self) -> Option<Arc<OverlayViewGroup>> {
        self.fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .overlay
            .clone()
    }

    pub(super) fn overlay_host(&self) -> Option<Arc<View>> {
        let allocation = self
            .allocation
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()?
            .upgrade()?;
        allocation.overlay_host()
    }

    pub(super) unsafe fn draw_overlay(
        &self,
        canvas: &DrawingCanvas<'_>,
    ) -> Result<(), CallbackFailure> {
        if let Some(overlay) = self.existing_overlay() {
            if !overlay.is_empty() {
                unsafe { overlay.draw(canvas)? };
            }
        }
        Ok(())
    }
}

impl OverlayViewGroup {
    fn source(&self) -> Result<ViewReference, CallbackFailure> {
        self.group.view().reference()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.group.child_count() == 0
            && self
                .drawables
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
    }

    pub(super) unsafe fn resize(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        let mut fields = self
            .group
            .view()
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let node = fields
            .render_node
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        fields.bounds = [0, 0, width, height];
        drop(fields);
        unsafe { node.set_bounds(0, 0, width, height) };
        Ok(())
    }

    /// # Safety
    /// Complete original child and host are live on their hierarchy owner.
    pub(crate) unsafe fn add_view(
        &self,
        child: Option<&ViewReference>,
    ) -> Result<(), CallbackFailure> {
        let child = child.ok_or_else(|| non_null("view must be non-null"))?;
        // The host owns this group. Reject any addition that would make the
        // overlay own the host through its own children and keep both alive.
        let mut ancestor = self.host.upgrade();
        while let Some(view) = ancestor {
            if Arc::ptr_eq(&view, child.view()) {
                return Err(non_null(
                    "Cannot add the overlay host or its ancestor to the overlay",
                ));
            }
            ancestor = view
                .parent()?
                .and_then(|parent| parent.field_view())
                .or_else(|| view.overlay_host());
        }
        let source = self.source()?;
        if let Some(group) = child
            .view()
            .parent()?
            .and_then(|parent| parent.inherited_group())
        {
            if let Some(host) = self.host.upgrade() {
                let parent = group.view();
                if !Arc::ptr_eq(parent, &host)
                    && parent.parent()?.is_some()
                    && parent.is_attached_to_window()
                {
                    let mut old = [0; 2];
                    let mut new = [0; 2];
                    unsafe {
                        parent.location_on_screen(Some(&mut old))?;
                        host.location_on_screen(Some(&mut new))?;
                        child
                            .view()
                            .offset_left_and_right(old[0].wrapping_sub(new[0]))?;
                        child
                            .view()
                            .offset_top_and_bottom(old[1].wrapping_sub(new[1]))?;
                    }
                }
            }
            let parent = group.view().reference()?;
            unsafe { group.remove_view(Some(child.allocation()?), Some(&parent), Some(child))? };
            if let Some(transition) = group.layout_transition() {
                transition.cancel_type(crate::native_layout_transition::DISAPPEARING)?;
            }
            // The original final guard clears stale parent state after transition cancellation.
            child
                .view()
                .fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .parent = None;
        }
        unsafe {
            self.group.add_view_default_in_source(
                Some(child.allocation()?),
                Some(child),
                Some(&source),
            )
        }
    }

    /// # Safety
    /// Same View hierarchy and child source through detach.
    pub(crate) unsafe fn remove_view(
        &self,
        child: Option<&ViewReference>,
    ) -> Result<(), CallbackFailure> {
        let child = child.ok_or_else(|| non_null("view must be non-null"))?;
        unsafe {
            self.group.remove_view(
                Some(child.allocation()?),
                Some(&self.source()?),
                Some(child),
            )
        }
    }

    /// # Safety
    /// Same original Drawable and overlay host on their serialized owner.
    pub(crate) unsafe fn add_drawable(
        &self,
        drawable: Option<DrawableReference>,
    ) -> Result<(), CallbackFailure> {
        let drawable = drawable.ok_or_else(|| non_null("drawable must be non-null"))?;
        let identity = drawable
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_native_handle() as usize;
        {
            let mut drawables = self
                .drawables
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if drawables.iter().any(|entry| entry.identity == identity) {
                return Ok(());
            }
            drawables.push(DrawableEntry {
                reference: drawable.clone(),
                identity,
            });
        }
        unsafe { self.invalidate_overlay_drawable(&drawable)? };
        let callback: Arc<dyn BackgroundDrawableCallback> = self.group.view().clone();
        unsafe {
            super::with_drawable(&drawable, |drawable| {
                drawable.set_callback(Some(callback));
                Ok(())
            })
        }
    }

    /// # Safety
    /// Same original Drawable and overlay host on their serialized owner.
    pub(crate) unsafe fn remove_drawable(
        &self,
        drawable: Option<&DrawableReference>,
    ) -> Result<(), CallbackFailure> {
        let drawable = drawable.ok_or_else(|| non_null("drawable must be non-null"))?;
        let retired = {
            let mut drawables = self
                .drawables
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if drawables.capacity() == 0 {
                return Ok(());
            }
            let identity = drawable
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_native_handle() as usize;
            drawables
                .iter()
                .position(|entry| entry.identity == identity)
                .map(|index| drawables.remove(index))
        };
        drop(retired);
        unsafe {
            self.invalidate_overlay_drawable(drawable)?;
            super::with_drawable(drawable, |drawable| {
                drawable.set_callback(None);
                Ok(())
            })
        }
    }

    /// # Safety
    /// Complete host and overlay children on their original UI owner.
    pub(crate) unsafe fn clear(&self) -> Result<(), CallbackFailure> {
        unsafe { self.group.remove_all_views(Some(&self.source()?))? };
        let mut drawables = self
            .drawables
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let retired: Vec<_> = drawables.drain(..).collect();
        drop(drawables);
        for entry in retired {
            unsafe {
                super::with_drawable(&entry.reference, |drawable| {
                    drawable.set_callback(None);
                    Ok(())
                })?
            };
        }
        Ok(())
    }

    unsafe fn invalidate_overlay_drawable(
        &self,
        drawable: &DrawableReference,
    ) -> Result<(), CallbackFailure> {
        let bounds = unsafe { super::with_drawable(drawable, |drawable| drawable.bounds())? };
        self.group
            .view()
            .invalidate_rect([bounds.left, bounds.top, bounds.right, bounds.bottom])
    }

    pub(super) unsafe fn attach(
        &self,
        info: &Arc<AttachInfo>,
        visibility: i32,
    ) -> Result<(), CallbackFailure> {
        self.source()?
            .with_read(|read| unsafe { self.dispatch_attached_to_window(info, visibility, read) })
    }

    pub(super) unsafe fn detach(&self) -> Result<(), CallbackFailure> {
        self.source()?
            .with_read(|read| unsafe { self.dispatch_detached_from_window(read) })
    }

    pub(super) unsafe fn update_children_display_lists(&self) -> Result<(), CallbackFailure> {
        self.source()?
            .with_read(|read| unsafe { self.group.dispatch_get_display_list_for_children(read) })
    }

    unsafe fn draw(&self, canvas: &DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        self.source()?
            .with_read(|read| unsafe { self.dispatch_draw_in_read(canvas, read) })
    }
}

impl ViewObject for OverlayViewGroup {
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> {
        self.group.on_finish_inflate()
    }

    fn on_set_alpha(&self, alpha: i32) -> Result<bool, CallbackFailure> {
        self.group.on_set_alpha(alpha)
    }

    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> {
        self.group.resolve_layout_params()
    }

    fn has_transient_state(&self) -> bool {
        self.group.has_transient_state()
    }

    fn inherited_view(&self) -> Arc<View> {
        Arc::clone(self.group.view())
    }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> {
        Some(self.group.clone())
    }
    fn group_layout(&self) -> Option<&dyn ViewGroupLayout> {
        Some(self.group.as_ref())
    }
    fn overlay_host(&self) -> Option<Arc<View>> {
        self.host.upgrade()
    }

    unsafe fn on_layout(
        &self,
        _changed: bool,
        _left: i32,
        _top: i32,
        _right: i32,
        _bottom: i32,
    ) -> Result<(), CallbackFailure> {
        Ok(()) // Overlay children are positioned absolutely.
    }

    unsafe fn dispatch_draw_in_read(
        &self,
        canvas: &DrawingCanvas<'_>,
        read: &ViewReadLoan<'_>,
    ) -> Result<(), CallbackFailure> {
        unsafe { canvas.enable_z(true) };
        let rendered = unsafe { self.group.dispatch_draw_super(canvas, read) };
        unsafe { canvas.enable_z(false) };
        rendered?;
        let count = self
            .drawables
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len();
        for index in 0..count {
            let drawable = self.drawables.lock().unwrap_or_else(PoisonError::into_inner)
                .get(index).map(|entry| entry.reference.clone())
                .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
            unsafe { super::with_drawable(&drawable, |drawable| drawable.draw(canvas))? };
        }
        Ok(())
    }

    unsafe fn verify_drawable(&self, who: *const c_void) -> Result<bool, CallbackFailure> {
        Ok(self.group.view().verify_drawable(who)
            || self
                .drawables
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .any(|entry| entry.identity == who as usize))
    }

    unsafe fn invalidate_drawable(&self, who: *const c_void) -> Result<(), CallbackFailure> {
        let drawable = self
            .drawables
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|entry| entry.identity == who as usize)
            .map(|entry| entry.reference.clone());
        if let Some(drawable) = drawable {
            unsafe { self.invalidate_overlay_drawable(&drawable)? };
        }
        Ok(())
    }
}

fn non_null(message: &str) -> CallbackFailure {
    let message: Vec<_> = message.encode_utf16().collect();
    native_throwable_sdk::illegal_argument_message(Some(&message))
}
