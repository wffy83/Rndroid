// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View TintInfo instance and application order. The local TintInfo
//! reference is shared, not a copied field snapshot across Drawable callbacks.
use super::{construction::with_drawable, BackgroundTint, ForegroundInfo, View};
use native_color_state_list_client::ColorStateList;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

impl View {
    pub(super) fn background_tint_info(&self) -> Arc<Mutex<BackgroundTint>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .background_tint.get_or_insert_with(|| Arc::new(Mutex::new(BackgroundTint::default())))
            .clone()
    }

    fn foreground_tint_info(&self) -> Arc<Mutex<BackgroundTint>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .foreground_info.get_or_insert_with(ForegroundInfo::default)
            .tint.get_or_insert_with(|| Arc::new(Mutex::new(BackgroundTint::default())))
            .clone()
    }

    /// Original nullable background list assignment, before applyBackgroundTint.
    /// # Safety
    /// Same serialized View/Drawable/component owner through every callback.
    pub unsafe fn set_background_tint_list(&self, value: Option<ColorStateList>)
        -> Result<(), CallbackFailure> {
        let tint = self.background_tint_info();
        let previous = {
            let mut fields = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = std::mem::replace(&mut fields.tint, value);
            fields.has_tint = true;
            previous
        };
        drop(previous);
        self.apply_background_tint()
    }

    /// Original nullable blend-mode assignment; null still commits has-mode.
    /// # Safety
    /// Same serialized View/Drawable/component owner through every callback.
    pub unsafe fn set_background_tint_blend_mode(&self, value: Option<i32>)
        -> Result<(), CallbackFailure> {
        let tint = self.background_tint_info();
        {
            let mut fields = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.blend_mode = value;
            fields.has_blend_mode = true;
        }
        self.apply_background_tint()
    }

    /// Same original nullable ColorStateList object, not a reconstructed list.
    pub fn background_tint_list(&self) -> Option<ColorStateList> {
        let tint = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .background_tint.clone();
        tint.and_then(|tint| {
            let fields = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.tint.clone()
        })
    }

    /// Original background TintInfo blend-mode field, without allocating it.
    pub fn background_tint_blend_mode(&self) -> Option<i32> {
        let tint = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .background_tint.clone();
        tint.and_then(|tint| {
            let fields = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.blend_mode
        })
    }

    /// Original foreground nullable list field; querying does not create either info.
    pub fn foreground_tint_list(&self) -> Option<ColorStateList> {
        let tint = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .foreground_info.as_ref().and_then(|info| info.tint.clone());
        tint.and_then(|tint| {
            let fields = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.tint.clone()
        })
    }

    /// Original foreground TintInfo blend-mode field, without allocating it.
    pub fn foreground_tint_blend_mode(&self) -> Option<i32> {
        let tint = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .foreground_info.as_ref().and_then(|info| info.tint.clone());
        tint.and_then(|tint| {
            let fields = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.blend_mode
        })
    }

    /// Original setForegroundTintList, including the nullable assignment and
    /// has-list commit before the first virtual mutate/tint/state operation.
    /// # Safety
    /// The same original View, Drawable and component/image are rooted on the
    /// serialized UI owner; no extra field guard spans a Drawable callback.
    pub unsafe fn set_foreground_tint_list(&self, value: Option<ColorStateList>)
        -> Result<(), CallbackFailure> {
        let tint = self.foreground_tint_info();
        let previous = {
            let mut fields = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = std::mem::replace(&mut fields.tint, value);
            fields.has_tint = true;
            previous
        };
        drop(previous);
        self.apply_foreground_tint()
    }

    /// Original setForegroundTintBlendMode; explicit null still sets has-mode.
    /// # Safety
    /// Same actual UI owner and callback/source roots as setForegroundTintList.
    pub unsafe fn set_foreground_tint_blend_mode(&self, value: Option<i32>)
        -> Result<(), CallbackFailure> {
        let tint = self.foreground_tint_info();
        {
            let mut fields = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.blend_mode = value;
            fields.has_blend_mode = true;
        }
        self.apply_foreground_tint()
    }

    pub(super) unsafe fn apply_background_tint(&self) -> Result<(), CallbackFailure> {
        let tint = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.background.is_none() { return Ok(()); }
            fields.background_tint.clone()
        };
        let Some(tint) = tint else { return Ok(()); };
        let apply = {
            let fields = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.has_tint || fields.has_blend_mode
        };
        if !apply { return Ok(()); }
        let drawable = self.background().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        with_drawable(&drawable, |drawable| drawable.mutate().map(|_| ()))?;
        // All current concrete mutable Drawable owners return their same API
        // allocation. Commit this original mutate result even if a callback
        // replaced the View's field meanwhile, then retire the replaced object
        // without a View/TintInfo lock.
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).background, Some(drawable));
        drop(previous);
        let has_list = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_tint;
        if has_list {
            let drawable = self.background().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let value = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tint.clone();
            with_drawable(&drawable, |drawable| drawable.set_tint_list(value))?;
        }
        let has_mode = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_blend_mode;
        if has_mode {
            let drawable = self.background().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mode = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blend_mode;
            with_drawable(&drawable, |drawable| drawable.set_tint_blend_mode(mode))?;
        }
        let drawable = self.background().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if with_drawable(&drawable, |drawable| drawable.is_stateful())? {
            let drawable = self.background().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let state = self.drawable_state()?;
            with_drawable(&drawable, |drawable| drawable.set_state(state))?;
        }
        Ok(())
    }

    pub(super) unsafe fn apply_foreground_tint(&self) -> Result<(), CallbackFailure> {
        let tint = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(foreground) = &fields.foreground_info else { return Ok(()); };
            if foreground.drawable.is_none() { return Ok(()); }
            foreground.tint.clone()
        };
        let Some(tint) = tint else { return Ok(()); };
        let apply = {
            let fields = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.has_tint || fields.has_blend_mode
        };
        if !apply { return Ok(()); }
        let drawable = self.foreground().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        with_drawable(&drawable, |drawable| drawable.mutate().map(|_| ()))?;
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .foreground_info.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .drawable.replace(drawable);
        drop(previous);
        let has_list = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_tint;
        if has_list {
            let drawable = self.foreground().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let value = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).tint.clone();
            with_drawable(&drawable, |drawable| drawable.set_tint_list(value))?;
        }
        let has_mode = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_blend_mode;
        if has_mode {
            let drawable = self.foreground().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mode = tint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blend_mode;
            with_drawable(&drawable, |drawable| drawable.set_tint_blend_mode(mode))?;
        }
        let drawable = self.foreground().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if with_drawable(&drawable, |drawable| drawable.is_stateful())? {
            let drawable = self.foreground().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let state = self.drawable_state()?;
            with_drawable(&drawable, |drawable| drawable.set_state(state))?;
        }
        Ok(())
    }
}
