// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original basic View setters used during styled superclass construction.
//! State remains on that same View/RenderNode; no attribute cache or substitute View.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{construction, View};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{text_object, TextLease};
use std::sync::{Arc, atomic::{AtomicI32, Ordering}};

static NEXT_GENERATED_VIEW_ID: AtomicI32 = AtomicI32::new(1);

pub(super) fn table_value(values: &[i32], index: i32) -> Result<i32, CallbackFailure> {
    values.get(index as usize).copied().ok_or_else(||
        native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length={}; index={index}", values.len()).to_utf16_vec())))
}

#[derive(Clone, Copy)]
pub(super) enum Transform { TranslationX, TranslationY, TranslationZ, Rotation, RotationX,
    RotationY, ScaleX, ScaleY, PivotX, PivotY }

impl View {
    /// Horizontal transforms on the original RenderNode.
    /// # Safety
    /// Read the original RenderNode on its hierarchy owner.
    pub(crate) unsafe fn horizontal_transform(&self) -> Result<(f32, f32), CallbackFailure> {
        let node = self.constructor_render_node()?;
        Ok(unsafe { (node.get_translation_x(), node.get_scale_x()) })
    }

    /// # Safety
    /// The View and its original RenderNode remain live on their hierarchy owner.
    pub(crate) unsafe fn transition_translation(&self) -> Result<[f32; 3], CallbackFailure> {
        let node = self.constructor_render_node()?;
        Ok(unsafe { [node.get_translation_x(), node.get_translation_y(), node.get_translation_z()] })
    }

    /// # Safety
    /// The original View is accessed on its hierarchy owner through invalidation.
    pub(crate) unsafe fn set_translation_z(&self, value: f32) -> Result<(), CallbackFailure> {
        unsafe { self.set_constructor_transform(Transform::TranslationZ, value) }
    }

    /// # Safety
    /// The whole View remains live on the hierarchy owner through invalidation.
    pub(crate) unsafe fn set_translation_x(&self, value: f32) -> Result<(), CallbackFailure> {
        unsafe { self.set_constructor_transform(Transform::TranslationX, value) }
    }

    /// # Safety
    /// The whole View remains live on the hierarchy owner through invalidation.
    pub(crate) unsafe fn set_scale_x(&self, value: f32) -> Result<(), CallbackFailure> {
        unsafe { self.set_constructor_transform(Transform::ScaleX, value) }
    }

    /// # Safety
    /// The whole View remains live on the hierarchy owner through invalidation.
    pub(crate) unsafe fn set_pivot_x(&self, value: f32) -> Result<(), CallbackFailure> {
        unsafe { self.set_constructor_transform(Transform::PivotX, value) }
    }

    /// Original translationY setter for an in-process Framework View owner.
    /// # Safety
    /// The same View and its enclosing source remain live on their serialized owner.
    pub unsafe fn set_translation_y(&self, value: f32) -> Result<(), CallbackFailure> {
        self.set_constructor_transform(Transform::TranslationY, value)
    }

    /// Original explicit/inferred accessibility data sensitivity on this View.
    pub fn set_accessibility_data_sensitive(&self, mode: i32) -> Result<(), CallbackFailure> {
        {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .explicit_accessibility_data_sensitive = mode;
        }
        let inferred = if mode != 0 { mode } else {
            let filtered = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .view_flags & 0x400 != 0;
            if filtered || self.parent()?.and_then(|parent| parent.inherited_group())
                .map_or(false, |group| group.view().is_accessibility_data_sensitive()) { 1 } else { 2 }
        };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .inferred_accessibility_data_sensitive = inferred;
        Ok(())
    }
    /// Original isAccessibilityDataSensitive over the same inferred member.
    pub fn is_accessibility_data_sensitive(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .inferred_accessibility_data_sensitive == 1
    }
    pub(super) fn set_constructor_focused_by_default(&self, enabled: bool) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if (fields.private_flags3 & 0x40000 != 0) == enabled { return Ok(()); }
            if enabled { fields.private_flags3 |= 0x40000; } else { fields.private_flags3 &= !0x40000; }
        }
        if let Some(group) = self.parent()?.and_then(|parent| parent.inherited_group()) {
            if enabled {
                group.set_default_focus(self.reference()?.allocation()?)?;
            } else {
                group.clear_default_focus(self)?;
            }
        }
        Ok(())
    }
    pub(super) unsafe fn set_constructor_layer_type(&self,layer_type:i32)->Result<(),CallbackFailure>{
        self.set_layer_type(layer_type,None)
    }
    /// Original View.setLayerType; this field owns the same Paint, never a values copy.
    /// # Safety
    /// Original graphics/hierarchy serialization for this View and every Paint alias.
    pub unsafe fn set_layer_type(&self,layer_type:i32,paint:Option<crate::native_graphics_paint::SharedPaint>)
        ->Result<(),CallbackFailure>{
        if !(0..=2).contains(&layer_type){return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Layer type can only be one of: LAYER_TYPE_NONE, LAYER_TYPE_SOFTWARE or LAYER_TYPE_HARDWARE".to_utf16_vec())));}
        let node=self.constructor_render_node()?;
        if !node.set_layer_type(layer_type){return self.set_layer_paint(paint);}
        if layer_type!=1{self.destroy_flag_drawing_cache()?;}
        let paint=if layer_type==0{None}else{paint};
        let old={let mut f=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            f.layer_type=layer_type;std::mem::replace(&mut f.layer_paint,paint.clone())};drop(old);
        node.set_layer_paint(paint.as_ref())?;
        self.invalidate_parent_caches()?;self.invalidate_detached(true,true)
    }
    /// Original setLayerPaint ignores a NONE layer; hardware captures values, software invalidates.
    /// # Safety
    /// Same actual serialized View/Paint/RenderNode through error and reference retirement.
    pub unsafe fn set_layer_paint(&self,paint:Option<crate::native_graphics_paint::SharedPaint>)->Result<(),CallbackFailure>{
        let kind=self.layer_type();if kind==0{return Ok(());}
        let old={let mut f=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut f.layer_paint,paint.clone())};drop(old);
        if kind==2{if self.constructor_render_node()?.set_layer_paint(paint.as_ref())?{self.invalidate_view_property(false,false)?;}}
        else{self.invalidate()?;}Ok(())
    }
    /// Original getLayerType field; no native staging value is substituted.
    pub fn layer_type(&self)->i32{self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).layer_type}
    pub(super) unsafe fn scroll_to_during_construction(self: &Arc<Self>, x: i32, y: i32,
        methods: Option<&dyn super::ViewConstructorOverrides>) -> Result<(), CallbackFailure> {
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.scroll == [x, y] { return Ok(()); }
            std::mem::replace(&mut fields.scroll, [x, y])
        };
        self.invalidate_parent_caches()?;
        match methods {
            Some(methods) => methods.on_scroll_changed(self, [x, y], old)?,
            None => self.on_constructor_scroll_changed([x, y], old)?,
        }
        if !self.awaken_scroll_bars()? { self.post_invalidate_on_animation()?; }
        Ok(())
    }
    /// Original constructor-selected View.onScrollChanged on the same pre-published object.
    /// # Safety
    /// Retain its actual View/Context, parent/AttachInfo and component/code on the
    /// original serialized constructor caller through accessibility callbacks and failure release.
    pub unsafe fn on_constructor_scroll_changed(&self, position: [i32; 2], old: [i32; 2])
        -> Result<(), CallbackFailure> {
        self.notify_subtree_accessibility_state_changed()?;
        let context = self.context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if context.accessibility_enabled()? {
            use crate::native_accessibility_manager::event::{AccessibilityEvent, VIEW_SCROLLED};
            let mut event = AccessibilityEvent::new(VIEW_SCROLLED);
            event.record.scroll_delta = [position[0].wrapping_sub(old[0]), position[1].wrapping_sub(old[1])];
            unsafe { self.send_accessibility_event_unchecked(event)?; }
        }
        let attach = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.background_size_changed = true;
            fields.default_focus_highlight_size_changed = true;
            if let Some(foreground) = fields.foreground_info.as_mut() { foreground.bounds_changed = true; }
            fields.attach_info.clone()
        };
        if let Some(attach) = attach {
            attach.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view_scroll_changed = true;
        }
        // View's original constructor has not published an OnScrollChangeListener.
        Ok(())
    }
    pub(super) unsafe fn set_constructor_alpha(self: &Arc<Self>, alpha: f32,
        methods: Option<&dyn super::ViewConstructorOverrides>) -> Result<(), CallbackFailure> {
        self.ensure_transformation_info();
        if self.alpha() == alpha { return Ok(()); }
        self.set_alpha_internal(alpha)?;
        let handled = match methods { Some(methods) => methods.on_set_alpha(self, (alpha * 255.0) as i32)?,
            None => false };
        if handled {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags |= 0x40000;
            self.invalidate_parent_caches()?;
            self.invalidate_detached(true, true)?;
        } else {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags &= !0x40000;
            self.invalidate_view_property(true, false)?;
            self.write_render_node_alpha()?;
        }
        Ok(())
    }
    pub(super) fn constructor_render_node(&self)
        -> Result<crate::native_render_node::RenderNode, CallbackFailure> {
        let node = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).render_node.clone();
        node.ok_or_else(|| construction::unpaired("View constructor RenderNode"))
    }

    pub(super) unsafe fn set_constructor_transform(&self, property: Transform, mut value: f32)
        -> Result<(), CallbackFailure> {
        use Transform::*;
        let node = self.constructor_render_node()?;
        let changed = match property {
            TranslationX => value != node.get_translation_x(),
            TranslationY => value != node.get_translation_y(),
            TranslationZ => value != node.get_translation_z(),
            Rotation => value != node.get_rotation(),
            RotationX => value != node.get_rotation_x(),
            RotationY => value != node.get_rotation_y(),
            ScaleX => value != node.get_scale_x(),
            ScaleY => value != node.get_scale_y(),
            PivotX => !node.is_pivot_explicitly_set() || value != node.get_pivot_x(),
            PivotY => !node.is_pivot_explicitly_set() || value != node.get_pivot_y(),
        };
        if !changed { return Ok(()); }
        value = match property {
            TranslationZ => super::sanitize_float_property(value, "translationZ")?,
            ScaleX => super::sanitize_float_property(value, "scaleX")?,
            ScaleY => super::sanitize_float_property(value, "scaleY")?,
            _ => value,
        };
        self.invalidate_view_property(true, false)?;
        match property {
            TranslationX => node.set_translation_x(value),
            TranslationY => node.set_translation_y(value),
            TranslationZ => node.set_translation_z(value),
            Rotation => node.set_rotation(value),
            RotationX => node.set_rotation_x(value),
            RotationY => node.set_rotation_y(value),
            ScaleX => node.set_scale_x(value),
            ScaleY => node.set_scale_y(value),
            PivotX => node.set_pivot_x(value),
            PivotY => node.set_pivot_y(value),
        };
        self.invalidate_view_property(false, true)?;
        self.invalidate_parent_if_quick_rejected()?;
        if !matches!(property, TranslationZ | PivotX | PivotY) {
            self.notify_subtree_accessibility_state_changed()?;
        }
        Ok(())
    }

    pub(super) fn invalidate_parent_if_quick_rejected(&self) -> Result<(), CallbackFailure> {
        let rejected = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .private_flags2 & 0x1000_0000 != 0;
        if rejected && self.is_hardware_accelerated() {
            if let Some(parent) = self.parent()? {
                if let Some(group) = parent.inherited_group() { group.view().invalidate()?; }
            }
        }
        Ok(())
    }

    // Actual text data owns its buffer. No View support selection is needed.
    fn captured_text_field(&self, pane: bool, _read: Option<&super::ViewReadLoan<'_>>)
        -> Result<Option<crate::native_spannable::TextLease>, CallbackFailure> {
        let value = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if pane { fields.accessibility_pane_title.clone() } else { fields.content_description.clone() }
        };
        Ok(value.map(|value| value.rooted()))
    }
    /// Original setter's equal-value guard and commit precede accessibility callbacks.
    /// # Safety
    /// The actual serialized View/Context remains rooted throughout callbacks.
    pub unsafe fn set_content_description(&self, value: Option<Arc<Vec<u16>>>, read: Option<&super::ViewReadLoan<'_>>)
        -> Result<(), CallbackFailure> {
        let value=value.map(crate::native_spannable::PlainText::from_value).map(|value|value.rooted());
        self.set_content_description_sequence(value, read)
    }
    /// The actual field owns its text data without a separate support publisher.
    /// # Safety
    /// Original serialized View/component and incoming text through RETURN.
    pub unsafe fn set_content_description_sequence(&self,value:Option<crate::native_spannable::TextLease>, read:Option<&super::ViewReadLoan<'_>>)
        ->Result<(),CallbackFailure>{
        let old=self.captured_text_field(false, read)?;
        let equal=match &old{None=>value.is_none(),Some(old)=>
            crate::native_spannable::text_object::equals(old,value.as_ref())?};
        if equal{return Ok(());}
        let resident=value.as_ref().map(crate::native_spannable::TextLease::resident);
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.content_description, resident.clone())
        };
        drop(previous);
        let non_empty=match &value{Some(value)=>value.text().len()?>0,None=>false};
        let result=if non_empty && self.important_for_accessibility() == 0 {
            self.set_important_for_accessibility(1)?;
            self.notify_subtree_accessibility_state_changed()
        } else { self.notify_accessibility_state_changed(4) };
        // Preserve this same text through retirement and accessibility callbacks,
        // including reentrant replacement of the newly published description.
        drop(resident);
        result
    }

    pub(crate) fn state_description(&self) -> Option<TextLease> {
        let value = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .state_description.clone();
        value.map(|value| value.rooted())
    }

    /// # Safety
    /// The View and Context stay rooted on their owner through notification.
    pub(crate) unsafe fn set_state_description_super(&self, value: Option<TextLease>)
        -> Result<(), CallbackFailure> {
        let equal = match self.state_description() {
            Some(old) => text_object::equals(&old, value.as_ref())?,
            None => value.is_none(),
        };
        if equal { return Ok(()); }
        let resident = value.as_ref().map(TextLease::resident);
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.state_description, resident)
        };
        drop(previous);
        if let Some(text) = &value {
            if text.text().len()? != 0 && self.important_for_accessibility() == 0 {
                unsafe { self.set_important_for_accessibility(1)? };
            }
        }
        if self.accessibility_enabled_for_event()? {
            use crate::native_accessibility_manager::event;
            let mut changed = event::AccessibilityEvent::new(event::WINDOW_CONTENT_CHANGED);
            changed.content_change_types = event::STATE_DESCRIPTION_CHANGED;
            unsafe { self.send_accessibility_event_unchecked(changed)?; }
        }
        Ok(())
    }

    /// Original non-null field predicate; an empty String is still a pane.
    pub(super) fn is_accessibility_pane(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .accessibility_pane_title.is_some()
    }

    /// Original getString constructor result, retaining complete UTF-16 units.
    /// # Safety
    /// The original serialized View/Context/component remains rooted to RETURN.
    pub unsafe fn set_accessibility_pane_title(&self,value:Option<Arc<Vec<u16>>>)
        ->Result<(),CallbackFailure>{
        let value=value.map(crate::native_spannable::PlainText::from_value)
            .map(|value|value.rooted());
        self.set_accessibility_pane_title_sequence(value, None)
    }

    /// Original TextUtils.equals, field commit, importance and notification order.
    /// The field directly owns data; callbacks run after unlocking the store.
    /// # Safety
    /// Retain this serialized complete View and incoming CharSequence to RETURN.
    pub unsafe fn set_accessibility_pane_title_sequence(&self,value:Option<crate::native_spannable::TextLease>, read:Option<&super::ViewReadLoan<'_>>)
        ->Result<(),CallbackFailure>{
        let old=self.captured_text_field(true, read)?;
        let resident=value.as_ref().map(crate::native_spannable::TextLease::resident);
        let old_resident=old.as_ref().map(crate::native_spannable::TextLease::resident);
        let result=(||{
            // The incoming argument is the first TextUtils.equals operand. Its
            // virtual text callbacks may replace the field before the next read.
            let equal = crate::native_text_utils::equals(resident.as_ref(), old_resident.as_ref())?;
            if equal { return Ok(()); }
            let current_empty=!self.is_accessibility_pane();
            let new_empty=value.is_none();
            let previous = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                std::mem::replace(&mut fields.accessibility_pane_title, resident.clone())
            };
            drop(previous);
            if self.is_accessibility_pane() && self.important_for_accessibility()==0 {
                self.set_important_for_accessibility(1)?;
            }
            self.notify_accessibility_state_changed(if current_empty{0x10}
                else if new_empty{0x20}else{0x08})
        })();
        // Keep the original operands alive through reentrant field replacement,
        // any error, and final foreign retirement, not just through equality.
        result
    }

    /// Original transition name reference, without starting a Transition.
    pub fn transition_name(&self) -> Option<Arc<Vec<u16>>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).transition_name.clone()
    }
    /// Original field assignment, with the retired value released outside the field loan.
    pub fn set_transition_name(&self, value: Option<Arc<Vec<u16>>>) {
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).transition_name, value);
        drop(previous);
    }

    pub(super) unsafe fn set_constructor_traversal(&self, slot: usize, id: i32)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.accessibility_traversal[slot] == id { return Ok(()); }
            fields.accessibility_traversal[slot] = id;
        }
        self.notify_accessibility_state_changed(0)
    }

    pub(super) unsafe fn set_constructor_label_for(&self, id: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.label_for_id == id { return Ok(()); }
            fields.label_for_id = id;
            if id != -1 && fields.id == -1 { fields.id = Self::generate_view_id(); }
        }
        self.notify_accessibility_state_changed(0)
    }

    /// Original process-shared View.generateViewId, not a per-constructor counter.
    pub fn generate_view_id() -> i32 {
        loop {
            let result = NEXT_GENERATED_VIEW_ID.load(Ordering::SeqCst);
            let next = if result + 1 > 0x00ff_ffff { 1 } else { result + 1 };
            if NEXT_GENERATED_VIEW_ID.compare_exchange(result, next, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                return result;
            }
        }
    }

    pub(super) unsafe fn set_constructor_live_region(&self, mode: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if mode == (fields.private_flags2 & 0x0180_0000) >> 23 { return Ok(()); }
            fields.private_flags2 = (fields.private_flags2 & !0x0180_0000)
                | (mode.wrapping_shl(23) & 0x0180_0000);
        }
        self.notify_accessibility_state_changed(0)
    }

    pub(super) unsafe fn set_constructor_accessibility_flag(&self, mask: i32, enabled: bool)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let next = if enabled { fields.private_flags3 | mask } else { fields.private_flags3 & !mask };
            if next == fields.private_flags3 { return Ok(()); }
            fields.private_flags3 = next;
        }
        self.notify_accessibility_state_changed(0)
    }

    pub(super) fn set_constructor_scroll_capture_hint(&self, mut hint: i32) {
        if hint & 1 != 0 { hint &= !2; }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.private_flags4 = (fields.private_flags4 & !0x1c00) | (hint.wrapping_shl(10) & 0x1c00);
    }

    pub(super) fn set_constructor_flag3(&self, mask: i32, enabled: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if enabled { fields.private_flags3 |= mask; } else { fields.private_flags3 &= !mask; }
    }
    pub(super) fn set_constructor_flag4(&self, mask: i32, enabled: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if enabled { fields.private_flags4 |= mask; } else { fields.private_flags4 &= !mask; }
    }

    /// Original scroll-container registration in the same shared AttachInfo.
    pub fn set_scroll_container(self: &Arc<Self>, enabled: bool) -> Result<(), CallbackFailure> {
        let (attach, flags) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.attach_info.clone(), fields.private_flags)
        };
        if enabled {
            if let Some(attach) = attach.filter(|_| flags & 0x0010_0000 == 0) {
                let binding = super::ViewBinding::from_allocation(&self.reference()?.allocation()?);
                attach.add_scroll_container(binding)?;
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags |= 0x0010_0000;
            }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags |= 0x0008_0000;
        } else {
            if flags & 0x0010_0000 != 0 {
                let attach = attach.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                attach.remove_scroll_container(self)?;
            }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).private_flags &= !0x0018_0000;
        }
        Ok(())
    }
}
