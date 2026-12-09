// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Activity.mTitle field and setTitle(int)'s getText→virtual title
//! callback prefix. The original resource CharSequence remains the same field
//! object; the existing selected callback's UTF16 view is only a call loan.
use crate::native_activity::{ActivityBaseReference,ActivityCallbackReference};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::TextLease;
use std::sync::atomic::Ordering;
impl ActivityBaseReference{
    /// # Safety
    /// Original same MAIN Activity/callback/source through normal/CF RETURN.
    pub unsafe fn set_title_resource(&self,callback:&ActivityCallbackReference,id:u32)
        ->Result<(),CallbackFailure>{
        let resources=callback.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let title=crate::native_system_resources::resources_text(&resources,id)?;
        self.set_title_text(callback,Some(&title))
    }
    pub(super) unsafe fn set_title_text(&self,callback:&ActivityCallbackReference,title:Option<&TextLease>)
        ->Result<(),CallbackFailure>{
        let incoming=title.map(TextLease::resident);
        let old = {
            let mut fields = self.0.attachment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.title, incoming)
        };
        drop(old);
        // The actual field assignment precedes onTitleChanged. This paired
        // callback cohort consumes only these exact units; mTitle above stays
        // the canonical getText object, not this transient lowering.
        let units=title.map(|title|title.text().to_utf16()).transpose()?;
        callback.on_title_changed(units.as_deref(),self.0.title_color.load(Ordering::Relaxed))?;
        if self.0.attachment.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parent.is_some(){
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "NativeBoundary: embedded Activity.onChildTitleChanged is outside this selected owner")));
        }Ok(())
    }
}
