// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! TextView.setEnabled: original IMM prefix, View body and Editor suffix.
use super::*;
impl TextView{
    pub(super) unsafe fn set_enabled_text(&self,enabled:bool,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        if enabled==self.view.is_enabled(){return Ok(());}
        if !enabled{
            let context=self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(reference)=context.input_method_manager()?{
                let manager=crate::native_input_method_manager::InputMethodManager::from_reference(&reference);
                let view=read.rooted()?;
                if manager.is_active_view(Some(&view))?{manager.hide_soft_input_from_window(self.view.get_window_token()?,0)?;}
            }
        }
        self.view.set_enabled_super(enabled,read)?;
        if enabled{
            let context=self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(reference)=context.input_method_manager()?{
                crate::native_input_method_manager::InputMethodManager::from_reference(&reference).restart_input(Some(&read.rooted()?))?;
            }
        }
        if let Some(editor)=self.editor(){editor.invalidate_text_display_list()?;editor.prepare_cursor_controllers()?;editor.make_blink(read)?;}
        Ok(())
    }
}
