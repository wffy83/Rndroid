// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original live divider fields, bounds, two-axis drawing and RTL end spacing.
use super::*;
use super::measurement::{margins, params};

impl LinearLayout {
    /// Original show-divider flags.
    pub fn show_dividers(&self) -> i32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).show_dividers }
    /// Original field commit, setWillNotDraw and requestLayout sequence.
    /// # Safety
    /// The same original constructor/owner retains the actual Context and
    /// whole LinearLayout allocation through View.setFlags callbacks.
    pub unsafe fn set_show_dividers(&self, flags: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.show_dividers == flags { return Ok(()); }
            fields.show_dividers = flags;
        }
        self.group.view().set_will_not_draw(!self.showing_dividers())?;
        self.group.view().request_layout()
    }
    /// Same original Drawable allocation, not a new constant-state instance.
    pub fn divider_drawable(&self) -> Option<DrawableReference> {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).divider.clone()
    }
    /// Original divider inset.
    pub fn divider_padding(&self) -> i32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).divider_padding }
    /// Original intrinsic divider width retained at setDividerDrawable.
    pub fn divider_width(&self) -> i32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).divider_width }
    /// Commits the padding first, then conditionally requests layout and invalidates.
    pub fn set_divider_padding(&self, padding: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.divider_padding == padding { return Ok(()); }
            fields.divider_padding = padding;
        }
        if self.showing_dividers() {
            self.group.view().request_layout()?;
            self.group.view().invalidate()?;
        }
        Ok(())
    }
    fn showing_dividers(&self) -> bool {
        let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        fields.show_dividers != 0 && fields.divider.is_some()
    }
    pub(super) fn has_divider_after_child_at(&self, index: usize) -> Result<bool, CallbackFailure> {
        let flags = self.show_dividers();
        if flags == 0 { return Ok(false); }
        let count = self.group.child_count();
        for next in index + 1..count {
            if let Some(child) = self.measure_child(next)? {
                if child.view().visibility() != 8 { return Ok(self.show_dividers() & 2 != 0); }
            }
        }
        Ok(self.show_dividers() & 4 != 0)
    }
    fn last_non_gone_child(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> {
        for index in (0..self.group.child_count()).rev() {
            if let Some(child) = self.measure_child(index)? {
                if child.view().visibility() != 8 { return Ok(Some(child)); }
            }
        }
        Ok(None)
    }
    pub(super) unsafe fn draw_dividers_vertical(&self, canvas: &crate::native_view::DrawingCanvas<'_>)
        -> Result<(), CallbackFailure> {
        let count = self.group.child_count();
        for index in 0..count {
            if let Some(child) = self.measure_child(index)? {
                if child.view().visibility() != 8 && self.has_divider_before_child_at(index)? {
                    let parameters = params(&child)?;
                    let top = child.view().bounds()[1].wrapping_sub(margins(parameters.as_ref())?[1])
                        .wrapping_sub(self.fields.lock().unwrap_or_else(|e| e.into_inner()).divider_height);
                    self.draw_horizontal_divider(canvas, top)?;
                }
            }
        }
        if self.has_divider_before_child_at(count)? {
            let bottom = match self.last_non_gone_child()? {
                None => self.group.view().height().wrapping_sub(self.group.view().padding()[3])
                    .wrapping_sub(self.fields.lock().unwrap_or_else(|e| e.into_inner()).divider_height),
                Some(child) => {
                    let parameters = params(&child)?;
                    child.view().bounds()[3].wrapping_add(margins(parameters.as_ref())?[3])
                }
            };
            self.draw_horizontal_divider(canvas, bottom)?;
        }
        Ok(())
    }
    pub(super) unsafe fn draw_dividers_horizontal(&self, canvas: &crate::native_view::DrawingCanvas<'_>)
        -> Result<(), CallbackFailure> {
        let count = self.group.child_count();
        let rtl = self.group.view().layout_direction()? == 1;
        for index in 0..count {
            if let Some(child) = self.measure_child(index)? {
                if child.view().visibility() != 8 && self.has_divider_before_child_at(index)? {
                    let parameters = params(&child)?;
                    let edges = margins(parameters.as_ref())?;
                    let position = if rtl { child.view().bounds()[2].wrapping_add(edges[2]) }
                        else { child.view().bounds()[0].wrapping_sub(edges[0]).wrapping_sub(self.divider_width()) };
                    self.draw_vertical_divider(canvas, position)?;
                }
            }
        }
        if self.has_divider_before_child_at(count)? {
            let position = match self.last_non_gone_child()? {
                None if rtl => self.group.view().padding()[0],
                None => self.group.view().width().wrapping_sub(self.group.view().padding()[2])
                    .wrapping_sub(self.divider_width()),
                Some(child) => {
                    let parameters = params(&child)?;
                    let edges = margins(parameters.as_ref())?;
                    if rtl { child.view().bounds()[0].wrapping_sub(edges[0]).wrapping_sub(self.divider_width()) }
                    else { child.view().bounds()[2].wrapping_add(edges[2]) }
                }
            };
            self.draw_vertical_divider(canvas, position)?;
        }
        Ok(())
    }
    unsafe fn draw_horizontal_divider(&self, canvas: &crate::native_view::DrawingCanvas<'_>, top: i32)
        -> Result<(), CallbackFailure> {
        let divider = self.divider_drawable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handle = divider.lock().unwrap_or_else(|e| e.into_inner()).as_native_handle();
        crate::native_graphics_drawable::borrow_instance(handle).set_bounds(crate::native_graphics_drawable::Rect {
            left: self.group.view().padding()[0].wrapping_add(self.divider_padding()), top,
            right: self.group.view().width().wrapping_sub(self.group.view().padding()[2]).wrapping_sub(self.divider_padding()),
            bottom: top.wrapping_add(self.fields.lock().unwrap_or_else(|e| e.into_inner()).divider_height),
        })?;
        // setBounds can reenter and replace mDivider. The next original field
        // read draws that current allocation, not the earlier local receiver.
        let divider = self.divider_drawable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handle = divider.lock().unwrap_or_else(|e| e.into_inner()).as_native_handle();
        crate::native_graphics_drawable::borrow_instance(handle).draw(canvas)
    }
    unsafe fn draw_vertical_divider(&self, canvas: &crate::native_view::DrawingCanvas<'_>, left: i32)
        -> Result<(), CallbackFailure> {
        let divider = self.divider_drawable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handle = divider.lock().unwrap_or_else(|e| e.into_inner()).as_native_handle();
        crate::native_graphics_drawable::borrow_instance(handle).set_bounds(crate::native_graphics_drawable::Rect {
            left, top: self.group.view().padding()[1].wrapping_add(self.divider_padding()),
            right: left.wrapping_add(self.divider_width()),
            bottom: self.group.view().height().wrapping_sub(self.group.view().padding()[3]).wrapping_sub(self.divider_padding()),
        })?;
        let divider = self.divider_drawable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let handle = divider.lock().unwrap_or_else(|e| e.into_inner()).as_native_handle();
        crate::native_graphics_drawable::borrow_instance(handle).draw(canvas)
    }
}
