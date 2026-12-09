// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! TextView's original key override on the SAME Button/TextView allocation.
//! Editing and navigation use this TextView's actual Editor, Layout and focus.
use super::*;
use crate::native_graphics_paint::{sequence_text_run_cursor, SequenceCursor};
use crate::native_input_event::InputEvent as _;
use crate::native_key_event::KeyEvent;
use crate::native_spannable::{Editable, PaintTextBorrow, TextRange};
use crate::native_text_layout::LayoutRead;
use crate::native_text_method::{KeyDeletionTarget, MovementKeyTarget};

impl KeyDeletionTarget for TextView {
    fn deletion_line(&self, selection: i32) -> Result<Option<TextRange>, CallbackFailure> {
        let Some(layout) = self.read_fields(|fields| fields.layout.clone()) else {
            return Ok(None);
        };
        if self.has_key_offset_mapping() {
            return Ok(None);
        }
        LayoutRead::new(&layout).with(|layout| {
            let line = layout.line_for_offset(selection)?;
            Ok(Some(TextRange { start: layout.line_start(line)?, end: layout.line_end(line)? }))
        })
    }

    fn forward_deletion_cursor(&self, content: &dyn Editable, offset: i32, length: i32)
        -> Result<i32, CallbackFailure> {
        let paint_source = self.text_paint();
        let mut paint = paint_source.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .paint.clone();
        let text = PaintTextBorrow::new(content.as_text());
        // The current TextView and its Paint stay alive through the graphics
        // callback. The short field lock is gone before the live text is read.
        unsafe {
            sequence_text_run_cursor(&mut paint, Some(&text), SequenceCursor {
                context: [offset, length], rtl: false, offset, option: 0,
            })
        }
    }
}

impl MovementKeyTarget for TextView {
    fn has_offset_mapping(&self) -> bool {
        self.has_key_offset_mapping()
    }

    fn page_height(&self) -> Result<i32, CallbackFailure> {
        let mut bounds = crate::native_rect::Rect::default();
        // Hardware event dispatch runs on this TextView's hierarchy owner.
        if !unsafe { self.view.global_visible_rect(Some(&mut bounds), None)? } {
            return Ok(0);
        }
        Ok(bounds.height())
    }
}

impl TextView {
    fn has_key_offset_mapping(&self) -> bool {
        self.read_fields(|fields| {
            fields.transformation.as_ref().and(fields.transformed.as_ref()).cloned()
        }).is_some_and(|text| {
            text.rooted().text().offset_mapping().is_some()
        })
    }

    pub(super) fn should_advance_focus_on_enter(&self)->bool {
        if self.key_listener().is_none(){return false;}
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).single_line{return true;}
        self.editor().map_or(false,|editor|{
            let value=editor.input_type();
            value&0xf==1 && matches!(value&0xff0,0x20|0x30)
        })
    }

    unsafe fn dispatch_enter_action(&self, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        let Some(content) = self.editor().and_then(|editor| editor.input_content_type()) else {
            return Ok(false);
        };
        let down = event.action() == 0;
        let single_line = self.read_fields(|fields| fields.single_line);
        let (listener, action) = {
            let mut content = content.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(listener) = content.on_editor_action_listener.clone() else {
                return Ok(false);
            };
            if !down {
                if !content.enter_down {
                    return Ok(false);
                }
                content.enter_down = false;
            }
            let action = if single_line { content.ime_options & 0xff } else { 0 };
            (listener, action)
        };
        let handled = unsafe { self.call_editor_action(&listener, action, Some(event))? };
        if down && handled {
            content.lock().unwrap_or_else(std::sync::PoisonError::into_inner).enter_down = true;
        }
        Ok(handled)
    }

    pub(super) unsafe fn call_editor_action(&self,
        listener: &crate::native_handler_runtime_owner::OwnerLocalValue<super::listener_abi::EditorActionInput>,
        action: i32, event: Option<&KeyEvent>,
    ) -> Result<bool, CallbackFailure> {
        let scope = ();
        let view = crate::native_view::object_abi::View::issue(self.view.reference()?.as_reference(), &scope);
        let mut handled = false;
        let event = event.map_or(std::ptr::null(), |event| std::ptr::from_ref(event).cast());
        let failure = listener.with(|listener| unsafe {
            (listener.invoke)(listener.instance.as_ptr(), &view, action, event, &mut handled)
        }).map_err(CallbackFailure::new)?;
        if failure.is_null() { Ok(handled) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    unsafe fn show_ime_on_confirm(&self) -> Result<(), CallbackFailure> {
        let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(imm) = context.input_method_manager()? {
            let imm = crate::native_input_method_manager::InputMethodManager::from_reference(&imm);
            let view = self.view.reference()?;
            imm.view_clicked(&view)?;
            if self.editor().is_some_and(|editor| editor.show_soft_input_on_focus()) {
                imm.show_soft_input(&view, 0)?;
            }
        }
        Ok(())
    }

    unsafe fn advance_focus_on_enter(&self, from_editor_action: bool)
        -> Result<bool, CallbackFailure> {
        const FOCUS_DOWN: i32 = 130;
        if let Some(target) = self.view.find_vertical_focus(true)? {
            if !target.allocation()?.request_focus(FOCUS_DOWN, None)? {
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &"focus search returned a view that wasn't able to take focus!".encode_utf16()
                        .collect::<Vec<_>>())));
            }
            return Ok(true);
        }
        if from_editor_action {
            let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(imm) = context.input_method_manager()? {
                let imm = crate::native_input_method_manager::InputMethodManager::from_reference(&imm);
                if imm.is_active_view(Some(&self.view.reference()?))? {
                    imm.hide_soft_input_from_window(self.view.get_window_token()?, 0)?;
                }
            }
        }
        Ok(false)
    }

    unsafe fn do_key_down(&self,code:i32,event:&KeyEvent,other:Option<&KeyEvent>)->Result<bool,CallbackFailure>{
        if !self.view.is_enabled(){return Ok(false);}
        if event.repeat_count()==0 && !KeyEvent::is_modifier_key(code){
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).prevent_default_movement=false;
        }
        match code {
            66|160 if event.has_no_modifiers()=>{
                if self.dispatch_enter_action(event)? { return Ok(true); }
                if event.flags()&0x10!=0 || self.should_advance_focus_on_enter(){
                    return Ok(!self.view.has_on_click_listeners());
                }
            }
            23 if event.has_no_modifiers()=>{
                if self.should_advance_focus_on_enter(){return Ok(false);}
            }
            61=>{
                if event.has_no_modifiers() || event.has_modifiers(1)? {return Ok(false);}
            }
            4 if self.editor().map_or(false,|editor|editor.has_action_mode())=>{
                return Err(unpaired("TextView actual stopTextActionMode key consumer"));
            }
            277|278|279 if event.has_no_modifiers()=>{
                return Err(unpaired("TextView actual canCut/canCopy/canPaste selection getter"));
            }
            112 if event.has_modifiers(1)?=>{
                return Err(unpaired("TextView actual shift-delete canCut selection getter"));
            }
            124=>{
                if event.has_modifiers(0x1000)?{return Err(unpaired("TextView actual ctrl-insert canCopy selection getter"));}
                if event.has_modifiers(1)?{return Err(unpaired("TextView actual shift-insert canPaste selection getter"));}
            }
            _=>{}
        }
        if let (Some(editor), Some(listener)) = (self.editor(), self.key_listener()) {
            let text = self.text()?;
            // Original `(Editable) mText` cast.
            let editable = text.text().editable().ok_or_else(|| native_throwable_sdk::class_cast_message(
                Some(&"android.text.Editable".encode_utf16().collect::<Vec<_>>())))?;
            editor.begin_batch_edit()?;
            let handled = if let Some(other) = other {
                let result = listener.on_key_other(editable, other)
                    .and_then(|handled| editor.hide_error_if_unchanged().map(|()| handled));
                let end = editor.end_batch_edit();
                let handled = result?;
                end?;
                handled
            } else {
                let handled = listener.on_key_down(self, editable, code, event)?;
                editor.end_batch_edit()?;
                editor.hide_error_if_unchanged()?;
                handled
            };
            if handled { return Ok(true); }
        }
        let (movement, layout) = self.read_fields(|fields| (fields.movement.clone(), fields.layout.clone()));
        if let (Some(movement), Some(layout)) = (movement, layout) {
            let text = self.text()?;
            let spannable = text.text().spannable().ok_or_else(|| native_throwable_sdk::class_cast_message(
                Some(&"android.text.Spannable".encode_utf16().collect::<Vec<_>>())))?;
            let handled = LayoutRead::new(&layout).with(|layout| {
                if let Some(other) = other {
                    movement.on_key_other(self, spannable, layout, other)
                } else {
                    movement.on_key_down(self, spannable, layout, code, event)
                }
            })?;
            if handled {
                if other.is_none() && event.repeat_count() == 0 && !KeyEvent::is_modifier_key(code) {
                    self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).prevent_default_movement = true;
                }
                return Ok(true);
            }
            // Physical keyboard arrows keep focus in the editor at text
            // boundaries. A DPAD or gamepad may leave via the same key codes.
            if event.source() == 0x101 && matches!(code, 19..=22) {
                return Ok(true);
            }
        }
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).prevent_default_movement
            && !KeyEvent::is_modifier_key(code))
    }
    pub(super) unsafe fn key_down(&self,code:i32,event:&KeyEvent)->Result<bool,CallbackFailure>{
        if self.do_key_down(code,event,None)?{return Ok(true);}
        self.view.on_key_down_super(self,code,event)
    }
    pub(super) unsafe fn key_multiple(&self,code:i32,_count:i32,event:&KeyEvent)->Result<bool,CallbackFailure>{
        // Original changeAction constructs the real new event BEFORE doKeyDown,
        // even when it eventually falls through to View.onKeyMultiple(false).
        let down=event.change_action(0);
        if self.do_key_down(code,&down,Some(event))?{return Ok(true);}
        Ok(false)
    }
    pub(super) unsafe fn key_up(&self,code:i32,event:&KeyEvent)->Result<bool,CallbackFailure>{
        if !self.view.is_enabled(){return self.view.on_key_up_super(self,code,event);}
        if !KeyEvent::is_modifier_key(code){
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).prevent_default_movement=false;
        }
        match code {
            23 if event.has_no_modifiers()=>{
                if !self.view.has_on_click_listeners(){
                    let movement=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).movement.clone();
                    if movement.is_some(){
                        let text=self.text()?;
                        if text.text().editable().is_some()
                            && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).layout.is_some()
                            && self.on_check_is_text_editor()?{
                            self.show_ime_on_confirm()?;
                        }
                    }
                }
                return self.view.on_key_up_super(self,code,event);
            }
            66|160 if event.has_no_modifiers()=>{
                if self.dispatch_enter_action(event)? { return Ok(true); }
                let editor_action = event.flags() & 0x10 != 0;
                if (editor_action || self.should_advance_focus_on_enter()) && !self.view.has_on_click_listeners()
                    && self.advance_focus_on_enter(editor_action)? {
                    self.view.on_key_up_super(self, code, event)?;
                    return Ok(true);
                }
                return self.view.on_key_up_super(self,code,event);
            }
            _=>{}
        }
        if let Some(listener) = self.key_listener() {
            let text = self.text()?;
            let editable = text.text().editable().ok_or_else(|| native_throwable_sdk::class_cast_message(
                Some(&"android.text.Editable".encode_utf16().collect::<Vec<_>>())))?;
            if listener.on_key_up(editable, code, event)? { return Ok(true); }
        }
        let movement=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).movement.clone();
        if let Some(movement) = movement.filter(|_| self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).layout.is_some()) {
            let text = self.text()?;
            let spannable = text.text().spannable().ok_or_else(|| native_throwable_sdk::class_cast_message(
                Some(&"android.text.Spannable".encode_utf16().collect::<Vec<_>>())))?;
            if movement.on_key_up(spannable, code)? { return Ok(true); }
        }
        self.view.on_key_up_super(self,code,event)
    }
}

impl TextView {
    pub(super) unsafe fn key_focus_changed(&self,focused:bool,direction:i32,previous:Option<&Arc<Mutex<crate::native_rect::Rect>>>)->Result<(),CallbackFailure>{
        if self.view.is_temporarily_detached(){return self.view.on_focus_changed_super(self,focused,direction,previous);}
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hide_hint=false;
        if let Some(editor) = self.editor() {
            self.view.reference()?.with_read(|read| editor.on_focus_changed(focused, direction, read))?;
        }
        if focused{
            let text=self.text()?;
            if let Some(buffer) = text.text().spannable() {
                crate::native_text_method::meta_key::reset_meta_state(Some(buffer))?;
            }
        }
        self.start_stop_marquee(focused)?;
        let transformation=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transformation.clone();
        if let Some(transformation)=transformation{
            let text=self.text()?;
            if previous.is_some(){return Err(unpaired("TransformationMethod original non-null mutable focus Rect carrier"));}
            let result=transformation.focus_changed(crate::native_text_method::TransformationFocus{
                view:Some(self),source:Some(text.text()),focused,direction,previous_rect:None,
            });
            result?;
        }
        self.view.on_focus_changed_super(self,focused,direction,previous)
    }
}
