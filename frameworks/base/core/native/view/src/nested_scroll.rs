// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! View's nested scroll child state and ViewGroup's accepted axes.
use super::{nested_scroll_callback_abi::{Action, SuperCall}, View, ViewGroup, ViewObject, ViewParent, ViewReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr};
use std::sync::{Arc, PoisonError, Weak};

const NESTED_SCROLLING_ENABLED: i32 = 0x80;
pub(crate) const SCROLL_AXIS_VERTICAL: i32 = 2;

impl View {
    pub(crate) fn is_nested_scrolling_enabled(&self) -> bool {
        self.fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .private_flags3
            & NESTED_SCROLLING_ENABLED
            != 0
    }

    /// # Safety
    /// Same complete View and UI hierarchy through parent notification.
    pub(crate) unsafe fn set_nested_scrolling_enabled(
        &self,
        enabled: bool,
    ) -> Result<(), CallbackFailure> {
        if !enabled {
            unsafe { self.stop_nested_scroll()? };
        }
        let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
        if enabled {
            fields.private_flags3 |= NESTED_SCROLLING_ENABLED;
        } else {
            fields.private_flags3 &= !NESTED_SCROLLING_ENABLED;
        }
        Ok(())
    }

    fn nested_scrolling_parent(&self) -> Option<Arc<dyn ViewParent>> {
        self.fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .nested_scrolling_parent
            .as_ref()
            .and_then(Weak::upgrade)
    }

    pub(crate) fn has_nested_scrolling_parent(&self) -> bool {
        self.nested_scrolling_parent().is_some()
    }

    /// # Safety
    /// Same complete View on the hierarchy owner through synchronous ancestors' callbacks.
    pub(crate) unsafe fn start_nested_scroll(&self, axes: i32) -> Result<bool, CallbackFailure> {
        if self.has_nested_scrolling_parent() {
            return Ok(true);
        }
        if !self.is_nested_scrolling_enabled() {
            return Ok(false);
        }
        let Some(mut parent) = self.parent()? else {
            return Ok(false);
        };
        let target = self.reference()?;
        let mut child = target.clone();
        loop {
            if unsafe { parent.on_start_nested_scroll(&child, &target, axes)? } {
                self.fields
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .nested_scrolling_parent = Some(Arc::downgrade(&parent));
                unsafe { parent.on_nested_scroll_accepted(&child, &target, axes)? };
                return Ok(true);
            }
            let Some(view) = parent.field_view() else {
                break;
            };
            child = view.reference()?;
            let Some(next) = view.parent()? else {
                break;
            };
            parent = next;
        }
        Ok(false)
    }

    /// # Safety
    /// Same UI hierarchy and child source through the parent callback.
    pub(crate) unsafe fn stop_nested_scroll(&self) -> Result<(), CallbackFailure> {
        let parent = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .nested_scrolling_parent
            .clone();
        let Some(parent) = parent else {
            return Ok(());
        };
        if let Some(parent) = parent.upgrade() {
            let target = self.reference()?;
            unsafe { parent.on_stop_nested_scroll(&target)? };
        }
        self.fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .nested_scrolling_parent = None;
        Ok(())
    }

    fn active_nested_parent(&self) -> Option<Arc<dyn ViewParent>> {
        let fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
        if fields.private_flags3 & NESTED_SCROLLING_ENABLED == 0 {
            return None;
        }
        fields
            .nested_scrolling_parent
            .as_ref()
            .and_then(Weak::upgrade)
    }

    /// # Safety
    /// Same attached or detached View on its UI owner.
    pub(crate) unsafe fn dispatch_nested_scroll(
        self: &Arc<Self>,
        consumed: [i32; 2],
        unconsumed: [i32; 2],
        mut offset: Option<&mut [i32; 2]>,
    ) -> Result<bool, CallbackFailure> {
        let Some(parent) = self.active_nested_parent() else {
            return Ok(false);
        };
        if consumed == [0, 0] && unconsumed == [0, 0] {
            if let Some(offset) = offset {
                *offset = [0, 0];
            }
            return Ok(false);
        }
        let origin = unsafe { self.nested_scroll_origin(offset.as_deref_mut())? };
        unsafe { parent.on_nested_scroll(&self.reference()?, consumed, unconsumed)? };
        unsafe { self.nested_scroll_offset(offset, origin)? };
        Ok(true)
    }

    /// # Safety
    /// Same UI hierarchy and exclusive output buffers through the parent callback.
    pub(crate) unsafe fn dispatch_nested_pre_scroll(
        self: &Arc<Self>,
        delta: [i32; 2],
        consumed: Option<&mut [i32; 2]>,
        mut offset: Option<&mut [i32; 2]>,
    ) -> Result<bool, CallbackFailure> {
        let Some(parent) = self.active_nested_parent() else {
            return Ok(false);
        };
        if delta == [0, 0] {
            if let Some(offset) = offset {
                *offset = [0, 0];
            }
            return Ok(false);
        }
        let origin = unsafe { self.nested_scroll_origin(offset.as_deref_mut())? };
        let mut scratch = [0; 2];
        let consumed = consumed.unwrap_or(&mut scratch);
        *consumed = [0, 0];
        unsafe { parent.on_nested_pre_scroll(&self.reference()?, delta, consumed)? };
        unsafe { self.nested_scroll_offset(offset, origin)? };
        Ok(*consumed != [0, 0])
    }

    unsafe fn nested_scroll_origin(
        self: &Arc<Self>,
        offset: Option<&mut [i32; 2]>,
    ) -> Result<[i32; 2], CallbackFailure> {
        let Some(offset) = offset else {
            return Ok([0, 0]);
        };
        unsafe { self.location_in_window(Some(offset))? };
        Ok(*offset)
    }

    unsafe fn nested_scroll_offset(
        self: &Arc<Self>,
        offset: Option<&mut [i32; 2]>,
        origin: [i32; 2],
    ) -> Result<(), CallbackFailure> {
        if let Some(offset) = offset {
            unsafe { self.location_in_window(Some(offset))? };
            *offset = [
                offset[0].wrapping_sub(origin[0]),
                offset[1].wrapping_sub(origin[1]),
            ];
        }
        Ok(())
    }

    /// # Safety
    /// Same UI hierarchy and full View source through the parent callback.
    pub(crate) unsafe fn dispatch_nested_fling(
        &self,
        velocity: [f32; 2],
        consumed: bool,
    ) -> Result<bool, CallbackFailure> {
        let Some(parent) = self.active_nested_parent() else {
            return Ok(false);
        };
        unsafe { parent.on_nested_fling(&self.reference()?, velocity, consumed) }
    }

    /// # Safety
    /// Same UI hierarchy and full View source through the parent callback.
    pub(crate) unsafe fn dispatch_nested_pre_fling(
        &self,
        velocity: [f32; 2],
    ) -> Result<bool, CallbackFailure> {
        let Some(parent) = self.active_nested_parent() else {
            return Ok(false);
        };
        unsafe { parent.on_nested_pre_fling(&self.reference()?, velocity) }
    }
}

impl ViewGroup {
    pub(super) unsafe fn dispatch_nested_parent(&self, target: &ViewReference,
        action: Action<&ViewReference>, mut consumed: Option<&mut [i32; 2]>,
    ) -> Result<bool, CallbackFailure> {
        let receiver = self.view.reference()?.allocation()?;
        let base = ParentCall { receiver: receiver.as_ref(), target, action };
        if let Some(class) = self.view.application_class() {
            let call = SuperCall { data: ptr::from_ref(&base).cast(), invoke: invoke_nested_super };
            if let Some(result) = unsafe {
                class.nested_scroll_parent(&self.view, target, action, consumed.as_deref_mut(), &call)
            } {
                return result;
            }
        }
        unsafe { base.invoke(consumed) }
    }

    pub(crate) fn nested_scroll_axes(&self) -> i32 {
        self.fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .nested_scroll_axes
    }

    pub(crate) fn set_nested_scroll_axes(&self, axes: i32) {
        self.fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .nested_scroll_axes = axes;
    }
}

struct ParentCall<'a> {
    receiver: &'a dyn ViewObject,
    target: &'a ViewReference,
    action: Action<&'a ViewReference>,
}

impl ParentCall<'_> {
    unsafe fn invoke(&self, consumed: Option<&mut [i32; 2]>) -> Result<bool, CallbackFailure> {
        let receiver = self.receiver;
        let target = self.target;
        unsafe {
            match self.action {
                Action::Start { child, axes } => return receiver.on_start_nested_scroll(child, target, axes),
                Action::Accepted { child, axes } => receiver.on_nested_scroll_accepted(child, target, axes)?,
                Action::Stop => receiver.on_stop_nested_scroll(target)?,
                Action::Scroll { consumed, unconsumed } => receiver.on_nested_scroll(target, consumed, unconsumed)?,
                Action::PreScroll { delta } => receiver.on_nested_pre_scroll(target, delta,
                    consumed.ok_or_else(native_throwable_sdk::null_pointer_failure)?)?,
                Action::Fling { velocity, consumed } => return receiver.on_nested_fling(target, velocity, consumed),
                Action::PreFling { velocity } => return receiver.on_nested_pre_fling(target, velocity),
            }
        }
        Ok(false)
    }
}

// API: M:android.view.ViewGroup#onNestedScrollAccepted(android.view.View,android.view.View,int)
unsafe extern "C" fn invoke_nested_super(data: *const c_void, consumed: *mut [i32; 2], output: *mut bool)
    -> *mut c_void {
    // The declaring APP receives this stack loan and its actual owner only for the callback.
    let base = unsafe { &*data.cast::<ParentCall<'_>>() };
    match unsafe { base.invoke(consumed.as_mut()) } {
        Ok(value) => { unsafe { output.write(value) }; ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}
