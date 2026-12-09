// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View/Group insets animation virtual bodies. Every listener/child is
//! invoked outside the member guard, using the live hierarchy rather than a
//! copied child list. Nullable callback returns remain nullable at descendants.
use super::{View, ViewGroup, ViewObject, ViewReference};
use native_handler_runtime::CallbackFailure;
use crate::native_window_insets::WindowInsets;
use crate::native_window_insets_animation::{Bounds, Callback, WindowInsetsAnimation};
use std::cell::Cell;
use std::sync::Arc;

/// Original View.OnApplyWindowInsetsListener. This is DISTINCT from Window's
/// OnContentApplyWindowInsetsListener (whose result is a Pair, not WindowInsets).
pub trait OnApplyWindowInsetsListener: Send + Sync {
    /// # Safety
    /// Actual View/component/image and listener code are retained on main.
    unsafe fn on_apply_window_insets(&self, view: &ViewReference,
        insets: Option<Arc<WindowInsets>>) -> Result<Option<Arc<WindowInsets>>, CallbackFailure>;
}

impl crate::native_window_content_insets::ContentInsetsView for ViewReference {
    unsafe fn window_system_ui_visibility(&self) -> Result<i32, CallbackFailure> {
        Ok(self.view().window_system_ui_visibility())
    }
}

impl View {
    /// Replaces this View's original listener member and releases the old listener outside its field guard.
    /// # Safety
    /// Use the same View's original hierarchy/main owner; the actual listener's
    /// whole allocation and component/code sources must outlive its retained
    /// member, every virtual invocation and final release.
    pub unsafe fn set_on_apply_window_insets_listener(&self,
        listener: Option<Arc<dyn OnApplyWindowInsetsListener>>) {
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.listener_info_initialized = true;
            std::mem::replace(&mut fields.on_apply_window_insets_listener, listener)
        };
        drop(previous);
    }
    #[inline(always)]
    pub(super) unsafe fn dispatch_apply_window_insets_super<O: ViewObject + ?Sized>(self: &Arc<Self>,
        receiver: &O, insets: Option<Arc<WindowInsets>>) -> Result<Option<Arc<WindowInsets>>, CallbackFailure> {
        self.dispatch_apply_window_insets_super_shared(receiver.as_view_object(), insets)
    }
    #[inline(never)]
    unsafe fn dispatch_apply_window_insets_super_shared(self: &Arc<Self>,
        receiver: &dyn ViewObject, insets: Option<Arc<WindowInsets>>) -> Result<Option<Arc<WindowInsets>>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 |= 0x20;
        let result = (|| {
            let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .on_apply_window_insets_listener.clone();
            match listener {
                Some(listener) => listener.on_apply_window_insets(&self.reference()?, insets),
                None => receiver.on_apply_window_insets(insets),
            }
        })();
        // Original finally, including listener/policy failure and re-entry.
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 &= !0x20;
        result
    }
    #[inline(always)]
    pub(super) unsafe fn on_apply_window_insets_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, insets: Option<Arc<WindowInsets>>) -> Result<Option<Arc<WindowInsets>>, CallbackFailure> {
        self.on_apply_window_insets_super_shared(receiver.as_view_object(), insets)
    }
    #[inline(never)]
    unsafe fn on_apply_window_insets_super_shared(&self,
        receiver: &dyn ViewObject, insets: Option<Arc<WindowInsets>>) -> Result<Option<Arc<WindowInsets>>, CallbackFailure> {
        let (optional, fits) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.private_flags4 & 0x100 != 0, fields.view_flags & 2 != 0)
        };
        if optional && fits {
            return super::construction::THREAD_LOCAL_RECT.with(|local| {
                let result = receiver.compute_system_window_insets(insets, Some(local))?;
                self.apply_insets(local.get())?;
                Ok(result)
            });
        }
        // Both original fallback calls evaluate getSystemWindowInsetsAsRect,
        // even when FITS_SYSTEM_WINDOWS is false. No guessed zero Insets.
        let fitting = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags3 & 0x40 != 0;
        let insets = insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let system = insets.system_window_insets_rect();
        let consumed = if fitting {
            self.fit_system_windows_int(receiver, Some(&system))?
        } else { receiver.fit_system_windows(Some(&system))? };
        if consumed { return Ok(Some(Arc::new(insets.consume_system_window_insets()))); }
        Ok(Some(insets))
    }
    #[inline(always)]
    pub(super) unsafe fn fit_system_windows_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, insets: Option<&std::sync::Mutex<crate::native_rect::Rect>>)
        -> Result<bool, CallbackFailure> {
        self.fit_system_windows_super_shared(receiver.as_view_object(), insets)
    }
    #[inline(never)]
    unsafe fn fit_system_windows_super_shared(&self,
        receiver: &dyn ViewObject, insets: Option<&std::sync::Mutex<crate::native_rect::Rect>>)
        -> Result<bool, CallbackFailure> {
        let applying = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags3 & 0x20 != 0;
        if applying { return self.fit_system_windows_int(receiver, insets); }
        let Some(insets) = insets else { return Ok(false); };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 |= 0x40;
        let result = (|| {
            let rect = *insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let insets = Arc::new(WindowInsets::from_system_window_rect(Some(rect)));
            receiver.dispatch_apply_window_insets(Some(insets), None)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure).map(|insets| insets.is_consumed())
        })();
        // Original finally clears this bit, not a saved outer flag snapshot.
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags3 &= !0x40;
        result
    }
    #[inline(always)]
    unsafe fn fit_system_windows_int<O: ViewObject + ?Sized>(&self, receiver: &O,
        insets: Option<&std::sync::Mutex<crate::native_rect::Rect>>) -> Result<bool, CallbackFailure> {
        self.fit_system_windows_int_shared(receiver.as_view_object(), insets)
    }
    #[inline(never)]
    unsafe fn fit_system_windows_int_shared(&self, receiver: &dyn ViewObject,
        insets: Option<&std::sync::Mutex<crate::native_rect::Rect>>) -> Result<bool, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_flags & 2 == 0 {
            return Ok(false);
        }
        super::construction::THREAD_LOCAL_RECT.with(|local| {
            let consumed = receiver.compute_fit_system_windows(insets, Some(local))?;
            // Original applies the computed local Rect even when the result is false.
            self.apply_insets(local.get())?;
            Ok(consumed)
        })
    }
    #[inline(always)]
    pub(super) unsafe fn compute_fit_system_windows_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, insets: Option<&std::sync::Mutex<crate::native_rect::Rect>>,
        out_local_insets: Option<&Cell<crate::native_rect::Rect>>)
        -> Result<bool, CallbackFailure> {
        self.compute_fit_system_windows_super_shared(receiver.as_view_object(), insets, out_local_insets)
    }
    #[inline(never)]
    unsafe fn compute_fit_system_windows_super_shared(&self,
        receiver: &dyn ViewObject, insets: Option<&std::sync::Mutex<crate::native_rect::Rect>>,
        out_local_insets: Option<&Cell<crate::native_rect::Rect>>)
        -> Result<bool, CallbackFailure> {
        let rect = insets.map(|insets| *insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        let inner = receiver.compute_system_window_insets(
            Some(Arc::new(WindowInsets::from_system_window_rect(rect))), out_local_insets)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let rect = inner.system_window_insets_rect();
        let value = *rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .lock().unwrap_or_else(std::sync::PoisonError::into_inner) = value;
        Ok(inner.is_system_window_insets_consumed())
    }
    unsafe fn apply_insets(&self, insets: crate::native_rect::Rect)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.user_padding_start = i32::MIN;
            fields.user_padding_end = i32::MIN;
            fields.user_padding_left_initial = insets.left;
            fields.user_padding_right_initial = insets.right;
        }
        self.internal_set_padding([insets.left, insets.top, insets.right, insets.bottom])
    }
    pub(super) unsafe fn compute_system_window_insets_super(self: &Arc<Self>,
        insets: Option<Arc<WindowInsets>>, out_local_insets: Option<&Cell<crate::native_rect::Rect>>)
        -> Result<Option<Arc<WindowInsets>>, CallbackFailure> {
        let attached = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.view_flags & 0x800 != 0 || fields.private_flags4 & 0x100 != 0 {
                fields.attach_info.clone()
            } else { None }
        };
        if let Some(attached) = attached {
            let listener = attached.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .content_on_apply_window_insets_listener.clone();
            let Some(listener) = listener else {
                out_local_insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .set(crate::native_rect::Rect::default());
                return Ok(insets);
            };
            // The original callback precedes result/first/out-Rect dereferences.
            // Its escaping View argument keeps the same allocation and image.
            let result = listener.on_content_apply_window_insets(
                Some(Arc::new(self.reference()?)), insets)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let rect = result.first.as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.to_rect();
            out_local_insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?.set(rect);
            return Ok(result.second.clone());
        }
        let insets = insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let rect = insets.system_window_insets_rect();
        let rect = *rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let output = out_local_insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.set(rect);
        // Original consume first, then public inset(outLocalInsets). If the
        // latter fails the output Rect remains committed, not rolled back.
        let consumed = insets.consume_system_window_insets();
        let output = output.get();
        Ok(Some(Arc::new(consumed.inset([output.left, output.top, output.right, output.bottom])?)))
    }

    pub(super) fn window_insets_animation_callback(&self) -> Option<Arc<dyn Callback>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_insets_animation_callback.clone()
    }
    pub(super) fn set_window_insets_animation_callback_super(&self,
        callback: Option<Arc<dyn Callback>>) {
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.listener_info_initialized = true;
            std::mem::replace(&mut fields.window_insets_animation_callback, callback)
        };
        drop(previous);
    }
    pub(super) fn has_window_insets_animation_callback_super(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_insets_animation_callback.is_some()
    }
    pub(super) unsafe fn dispatch_window_insets_animation_prepare_super(&self,
        animation: &Arc<WindowInsetsAnimation>) -> Result<(), CallbackFailure> {
        if let Some(callback) = self.window_insets_animation_callback() {
            callback.on_prepare(animation)?;
        }
        Ok(())
    }
    pub(super) unsafe fn dispatch_window_insets_animation_start_super(&self,
        animation: &Arc<WindowInsetsAnimation>, bounds: Option<Arc<Bounds>>)
        -> Result<Option<Arc<Bounds>>, CallbackFailure> {
        match self.window_insets_animation_callback() {
            Some(callback) => callback.on_start(animation, bounds),
            None => Ok(bounds),
        }
    }
    pub(super) unsafe fn dispatch_window_insets_animation_progress_super(&self,
        insets: Option<Arc<WindowInsets>>, running: &Arc<Vec<Arc<WindowInsetsAnimation>>>)
        -> Result<Option<Arc<WindowInsets>>, CallbackFailure> {
        match self.window_insets_animation_callback() {
            Some(callback) => callback.on_progress(insets, running),
            None => Ok(insets),
        }
    }
    pub(super) unsafe fn dispatch_window_insets_animation_end_super(&self,
        animation: &Arc<WindowInsetsAnimation>) -> Result<(), CallbackFailure> {
        if let Some(callback) = self.window_insets_animation_callback() {
            callback.on_end(animation)?;
        }
        Ok(())
    }
    fn has_optional_content_insets_listener(&self, require_no_animation_callback: bool) -> bool {
        let attached = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.view_flags & 0x800 == 0 && fields.private_flags4 & 0x100 == 0 {
                return false;
            }
            fields.attach_info.clone()
        };
        let Some(attached) = attached else { return false; };
        if require_no_animation_callback && self.has_window_insets_animation_callback_super() {
            return false;
        }
        if attached.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .content_on_apply_window_insets_listener.is_none() { return false; }
        self.window_system_ui_visibility() & 0x600 == 0
    }
}

impl ViewGroup {
    pub(super) unsafe fn make_framework_optional_fits_system_windows_super(&self)
        -> Result<(), CallbackFailure> {
        self.view.make_framework_optional_fits_system_windows();
        // Capture the same original array/count after super, not a child-list
        // copy. Reentrant growth may replace mChildren without replacing this array.
        let (children, count) = self.rooted_child_array()?;
        for index in 0..count {
            children.with_child(index, |child| child.make_framework_optional_fits_system_windows())?;
        }
        Ok(())
    }
    #[inline(always)]
    pub(super) unsafe fn dispatch_apply_window_insets_super<O: ViewObject + ?Sized>(&self,
        receiver: &O, insets: Option<Arc<WindowInsets>>, read: Option<&super::ViewReadLoan<'_>>)
        -> Result<Option<Arc<WindowInsets>>, CallbackFailure> {
        self.dispatch_apply_window_insets_super_shared(receiver.as_view_object(), insets, read)
    }
    #[inline(never)]
    unsafe fn dispatch_apply_window_insets_super_shared(&self,
        receiver: &dyn ViewObject, insets: Option<Arc<WindowInsets>>, read: Option<&super::ViewReadLoan<'_>>)
        -> Result<Option<Arc<WindowInsets>>, CallbackFailure> {
        let mut insets = self.view.dispatch_apply_window_insets_super(receiver, insets)?;
        if insets.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_consumed() {
            return Ok(insets);
        }
        let broken = super::compatibility::broken_insets_dispatch();
        let count = self.child_count();
        for index in 0..count {
            let returned = self.with_measure_child(index, read, |child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                child.receiver.allocation()?.dispatch_apply_window_insets(insets.clone(), Some(child))
            })?;
            if broken {
                insets = returned;
                if insets.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_consumed() { break; }
            }
        }
        Ok(insets)
    }
    pub(super) unsafe fn set_window_insets_animation_callback_super(&self,
        callback: Option<Arc<dyn Callback>>) {
        // Original super.set first, then callback.getDispatchMode. A callback
        // is the same retained object, not a copy of its mode or implementation.
        self.view.set_window_insets_animation_callback_super(callback.clone());
        let mode = callback.map_or(1, |callback| callback.dispatch_mode());
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insets_animation_dispatch_mode = mode;
    }
    pub(super) unsafe fn has_window_insets_animation_callback_super(&self)
        -> Result<bool, CallbackFailure> {
        if self.view.has_window_insets_animation_callback_super() { return Ok(true); }
        if self.view.has_optional_content_insets_listener(false) { return Ok(false); }
        let count = self.child_count();
        for index in 0..count {
            if self.with_child_at(index, |child|
                child.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .has_window_insets_animation_callback())? { return Ok(true); }
        }
        Ok(false)
    }
    pub(super) unsafe fn dispatch_window_insets_animation_prepare_super(&self,
        animation: &Arc<WindowInsetsAnimation>) -> Result<(), CallbackFailure> {
        self.view.dispatch_window_insets_animation_prepare_super(animation)?;
        // The superclass callback can re-enter and replace the callback or
        // attached listener, so each subsequent condition reads the live field.
        if self.view.has_optional_content_insets_listener(true) {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .insets_animation_dispatch_mode = 0;
            return Ok(());
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insets_animation_dispatch_mode == 0 { return Ok(()); }
        let count = self.child_count();
        for index in 0..count {
            self.with_child_at(index, |child|
                child.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .dispatch_window_insets_animation_prepare(animation))?;
        }
        Ok(())
    }
    pub(super) unsafe fn dispatch_window_insets_animation_start_super(&self,
        animation: &Arc<WindowInsetsAnimation>, bounds: Option<Arc<Bounds>>)
        -> Result<Option<Arc<Bounds>>, CallbackFailure> {
        let bounds = self.view.dispatch_window_insets_animation_start_super(animation, bounds)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insets_animation_dispatch_mode == 0 { return Ok(bounds); }
        let count = self.child_count();
        for index in 0..count {
            self.with_child_at(index, |child|
                child.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .dispatch_window_insets_animation_start(animation, bounds.clone()))?;
        }
        Ok(bounds)
    }
    pub(super) unsafe fn dispatch_window_insets_animation_progress_super(&self,
        insets: Option<Arc<WindowInsets>>, running: &Arc<Vec<Arc<WindowInsetsAnimation>>>)
        -> Result<Option<Arc<WindowInsets>>, CallbackFailure> {
        let insets = self.view.dispatch_window_insets_animation_progress_super(insets, running)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insets_animation_dispatch_mode == 0 { return Ok(insets); }
        let count = self.child_count();
        for index in 0..count {
            self.with_child_at(index, |child|
                child.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .dispatch_window_insets_animation_progress(insets.clone(), running))?;
        }
        Ok(insets)
    }
    pub(super) unsafe fn dispatch_window_insets_animation_end_super(&self,
        animation: &Arc<WindowInsetsAnimation>) -> Result<(), CallbackFailure> {
        self.view.dispatch_window_insets_animation_end_super(animation)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insets_animation_dispatch_mode == 0 { return Ok(()); }
        let count = self.child_count();
        for index in 0..count {
            self.with_child_at(index, |child|
                child.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .dispatch_window_insets_animation_end(animation))?;
        }
        Ok(())
    }
}
