// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original View RTL resolution for the actual configuration/layout-direction
//! setter. The resolved bits stay in View; no Root-local direction state exists.
use super::View;
use native_handler_runtime::CallbackFailure;

impl View {
    /// Original setLayoutDirection, including reset before the filtered new raw
    /// value and the normal-only resolve/request/invalidate suffix.
    /// # Safety
    /// The actual View/hierarchy/component/image is retained on its main owner.
    pub unsafe fn set_layout_direction(&self, direction: i32) -> Result<(), CallbackFailure> {
        self.set_layout_direction_in_source(direction, None)
    }

    unsafe fn set_layout_direction_in_source(&self, direction: i32, source: Option<&super::ViewReference>)
        -> Result<(), CallbackFailure> {
        if self.raw_layout_direction() == direction { return Ok(()); }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 &= !0x0c;
        self.reset_rtl_properties_in_source(source)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 |= direction.wrapping_shl(2) & 0x0c;
        match source {
            Some(source) => source.with_read(|read|
                self.original_allocation_for_rtl()?.resolve_rtl_properties_if_needed(Some(read)))?,
            None => self.original_allocation_for_rtl()?.resolve_rtl_properties_if_needed(None)?,
        };
        self.request_layout()?;
        self.invalidate_detached(true, true)
    }

    /// Original resolved flag, independent of getLayoutDirection's target-SDK read.
    pub fn is_layout_direction_resolved(&self) -> bool { self.rtl_flags() & 0x20 != 0 }
    /// Original resolved text direction, not a fresh heuristic/default lookup.
    pub fn text_direction(&self) -> i32 { (self.rtl_flags() & 0x1c00) >> 10 }
    /// Original resolved text alignment, not a copy in the parent or Root.
    pub fn text_alignment(&self) -> i32 { (self.rtl_flags() & 0xe_0000) >> 17 }

    /// Original View.setTextDirection on the same hierarchy owner.
    pub(crate) unsafe fn set_text_direction(&self, direction: i32) -> Result<(), CallbackFailure> {
        const RAW: i32 = 0x01c0;
        if (self.rtl_flags() & RAW) >> 6 == direction { return Ok(()); }
        self.update_text_rtl(RAW, 0x0200 | 0x1c00, direction.wrapping_shl(6), Self::resolve_text_direction)?;
        unsafe { self.finish_text_rtl_change() }
    }

    /// Original View.setTextAlignment on the same hierarchy owner.
    pub(crate) unsafe fn set_text_alignment(&self, alignment: i32) -> Result<(), CallbackFailure> {
        const RAW: i32 = 0xe000;
        if (self.rtl_flags() & RAW) >> 13 == alignment { return Ok(()); }
        self.update_text_rtl(RAW, 0x1_0000 | 0xe_0000, alignment.wrapping_shl(13), Self::resolve_text_alignment)?;
        unsafe { self.finish_text_rtl_change() }
    }

    fn update_text_rtl(&self, raw: i32, resolved: i32, bits: i32,
        resolve: fn(&Self) -> Result<bool, CallbackFailure>) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags2 &= !raw;
        self.reset_inherited_text_rtl(raw, resolved)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags2 |= bits & raw;
        self.resolve_inherited_text_rtl(raw, resolve)
    }

    fn reset_inherited_text_rtl(&self, raw: i32, resolved: i32) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags2 &= !resolved;
        self.with_text_inheritors(raw, |child| child.reset_inherited_text_rtl(raw, resolved))
    }

    fn resolve_inherited_text_rtl(&self, raw: i32,
        resolve: fn(&Self) -> Result<bool, CallbackFailure>) -> Result<(), CallbackFailure> {
        if resolve(self)? { self.with_text_inheritors(raw, |child| child.resolve_inherited_text_rtl(raw, resolve))?; }
        Ok(())
    }

    fn with_text_inheritors(&self, raw: i32, mut update: impl FnMut(&Self) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        if let Some(group) = self.original_allocation_for_rtl()?.inherited_group() {
            for index in 0..group.child_count() {
                group.with_child_at(index, |child| {
                    let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?.inherited_view();
                    if child.rtl_flags() & raw == 0 { update(&child)?; }
                    Ok(())
                })?;
            }
        }
        Ok(())
    }

    unsafe fn finish_text_rtl_change(&self) -> Result<(), CallbackFailure> {
        unsafe { self.original_allocation_for_rtl()?.on_rtl_properties_changed(self.layout_direction()?)? };
        self.request_layout()?;
        self.invalidate_detached(true, true)
    }
    /// Original text-direction resolution bit.
    pub fn is_text_direction_resolved(&self) -> bool { self.rtl_flags() & 0x0200 != 0 }
    /// Original text-alignment resolution bit.
    pub fn is_text_alignment_resolved(&self) -> bool { self.rtl_flags() & 0x1_0000 != 0 }
    /// Original canResolveLayoutDirection, recursively querying the real parent.
    pub fn can_resolve_layout_direction(&self) -> Result<bool, CallbackFailure> {
        if self.raw_layout_direction() != 2 { return Ok(true); }
        match self.parent()? { Some(parent) => parent.can_resolve_layout_direction(), None => Ok(false) }
    }
    /// Original canResolveTextDirection uses the raw, not resolved, field.
    pub fn can_resolve_text_direction(&self) -> Result<bool, CallbackFailure> {
        if (self.rtl_flags() & 0x01c0) >> 6 != 0 { return Ok(true); }
        match self.parent()? { Some(parent) => parent.can_resolve_text_direction(), None => Ok(false) }
    }
    /// Original canResolveTextAlignment on this same ViewParent chain.
    pub fn can_resolve_text_alignment(&self) -> Result<bool, CallbackFailure> {
        if (self.rtl_flags() & 0xe000) >> 13 != 0 { return Ok(true); }
        match self.parent()? { Some(parent) => parent.can_resolve_text_alignment(), None => Ok(false) }
    }

    fn rtl_flags(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags2
    }
    fn has_rtl_support(&self) -> Result<bool, CallbackFailure> {
        Ok(self.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .application_flags()? & (1 << 22) != 0)
    }
    fn resolve_layout_direction(&self) -> Result<bool, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 &= !0x30;
        if self.has_rtl_support()? {
            let rtl = match self.raw_layout_direction() {
                2 => {
                    if !self.can_resolve_layout_direction()? { return Ok(false); }
                    let parent = self.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if !parent.is_layout_direction_resolved() { return Ok(false); }
                    let parent = self.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    parent.layout_direction()? == 1
                }
                1 => true,
                3 => {
                    let locale = native_locale_client::LocaleValue::default_value()
                        .map_err(default_locale_failure)?;
                    let tag = locale.language_tag().map_err(|detail| CallbackFailure::new(
                        std::io::Error::new(std::io::ErrorKind::Other, detail)))?;
                    crate::native_text_utils_layout_direction::layout_direction(&tag, locale.is_root())
                        .map_err(|detail| CallbackFailure::new(std::io::Error::new(
                            std::io::ErrorKind::Other, detail)))? == 1
                }
                _ => false,
            };
            if rtl {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .private_flags2 |= 0x10;
            }
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 |= 0x20;
        Ok(true)
    }
    fn resolve_text_direction(&self) -> Result<bool, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 &= !(0x0200 | 0x1c00);
        let direction = if self.has_rtl_support()? {
            let raw = (self.rtl_flags() & 0x01c0) >> 6;
            if raw == 0 {
                if !self.can_resolve_text_direction()? {
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .private_flags2 |= 0x0400;
                    return Ok(false);
                }
                let parent = self.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if !parent.is_text_direction_resolved() {
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .private_flags2 |= 0x0400;
                    return Ok(false);
                }
                // The getter is a separately re-read original mParent receiver.
                let parent = self.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let value = parent.text_direction();
                if (1..=7).contains(&value) { value } else { 1 }
            } else if (1..=7).contains(&raw) { raw } else { 1 }
        } else { 1 };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 |= (direction << 10) | 0x0200;
        Ok(true)
    }
    fn resolve_text_alignment(&self) -> Result<bool, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 &= !(0x1_0000 | 0xe_0000);
        let alignment = if self.has_rtl_support()? {
            let raw = (self.rtl_flags() & 0xe000) >> 13;
            if raw == 0 {
                if !self.can_resolve_text_alignment()? {
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .private_flags2 |= 0x2_0000;
                    return Ok(false);
                }
                let parent = self.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if !parent.is_text_alignment_resolved() {
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .private_flags2 |= 0x2_0000;
                    return Ok(false);
                }
                let parent = self.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let value = parent.text_alignment();
                if (1..=6).contains(&value) { value } else { 1 }
            } else if (1..=6).contains(&raw) { raw } else { 1 }
        } else { 1 };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 |= (alignment << 17) | 0x1_0000;
        Ok(true)
    }

    pub(super) unsafe fn resolve_rtl_properties_if_needed_super(&self, read: Option<&super::ViewReadLoan<'_>>) -> Result<bool, CallbackFailure> {
        const RESOLVED: i32 = 0x20 | 0x0200 | 0x1_0000 | 0x2000_0000 | 0x4000_0000;
        if self.rtl_flags() & RESOLVED == RESOLVED { return Ok(false); }
        if !self.is_layout_direction_resolved() {
            self.resolve_layout_direction()?;
            self.resolve_layout_params_in_read(read)?;
        }
        if !self.is_text_direction_resolved() { self.resolve_text_direction()?; }
        if !self.is_text_alignment_resolved() { self.resolve_text_alignment()?; }
        if self.rtl_flags() & 0x4000_0000 == 0 {
            let allocation = self.original_allocation_for_rtl()?;
            self.resolve_drawables(|direction| allocation.on_resolve_drawables(direction))?;
        }
        if self.rtl_flags() & 0x2000_0000 == 0 { self.resolve_padding()?; }
        self.original_allocation_for_rtl()?.on_rtl_properties_changed(self.layout_direction()?)?;
        Ok(true)
    }

    pub(super) fn original_allocation_for_rtl(&self)
        -> Result<std::sync::Arc<dyn super::ViewObject>, CallbackFailure> {
        // None is the original never-bound superclass constructor epoch.
        // Some(Weak) is a published concrete facet, even when it has retired;
        // its failure must never be relabelled as an initial base receiver.
        let published = self.allocation.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match published {
            Some(allocation) => allocation.upgrade().ok_or_else(|| CallbackFailure::new(super::ReleasedViewAllocation)),
            None => self.self_reference.upgrade().map(|view| view as std::sync::Arc<dyn super::ViewObject>)
                .ok_or_else(|| CallbackFailure::new(super::ReleasedViewAllocation)),
        }
    }
}

fn default_locale_failure(mut error: native_locale_client::DefaultError) -> CallbackFailure {
    if let Some(readout) = error.exception_readout() {
        if let Some(original) = error.take_original_failure() {
            // The default owner already captured this Throwable. Transfer its
            // same payload/print/readout/destructor, without constructing a new
            // exception or losing it inside an opaque Native diagnostic.
            return unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure { payload: original.payload,
                    destroy: original.destroy, describe: original.describe },
                thread_death: readout.operations.thread_death,
                print_stack: readout.operations.print_stack, readout,
            }) };
        }
    }
    CallbackFailure::new(error)
}

impl super::ViewReference {
    /// Original setter on this already-complete receiver. Only its synchronous
    /// RTL subtree reads borrow the existing paired child bodies; no API result
    /// or registered callback receives this private loan.
    /// # Safety
    /// Invoke on the actual hierarchy's original MAIN owner.
    pub unsafe fn set_layout_direction(&self, direction: i32) -> Result<(), CallbackFailure> {
        self.view().set_layout_direction_in_source(direction, Some(self))
    }
}
