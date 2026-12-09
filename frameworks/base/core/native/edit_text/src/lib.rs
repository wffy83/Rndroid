// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/EditText.java
// Copyright (C) 2006 The Android Open Source Project

//! Original EditText's thin TextView subclass. Its protected method payload
//! and style-shortcut field stay here; there is one View/Text/Paint/Editor.
use native_handler_runtime::CallbackFailure;
use crate::native_text_view::{TextView, TextViewParentMethods};
use crate::native_view::{ViewContext, ConstructorResources};
use native_system_resources_client::XmlResourceParser;
use std::sync::{Arc, Mutex};
mod sdk;
mod r { include!(concat!(env!("OUT_DIR"), "/edit_text_resource_ids.rs")); }
/// Original EditText fields and protected-method policy retained by its TextView.
pub struct Fields { style_shortcuts_enabled: Mutex<bool> }
impl TextViewParentMethods for Fields {
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.EditText")
    }
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.widget.EditText"))
    }
    fn default_editable(&self) -> bool { true }
    fn default_movement(&self) -> Option<Arc<dyn crate::native_text_method::MovementMethod>> {
        Some(crate::native_text_method::ArrowKeyMovementMethod::get_instance())
    }
    fn force_editable_buffer(&self) -> bool { true }
    fn is_edit_text(&self) -> bool { true }
    fn supports_auto_size(&self) -> bool { false }
    fn always_freezes_text(&self) -> bool { true }
}
/// Original EditText construction using one TextView and its retained EditText fields.
pub struct EditText;
impl EditText {
    /// # Safety
    /// Same original incoming Context/AttributeSet and actual serialized View
    /// constructor. No class-name decision replaces protected virtual methods.
    pub unsafe fn new_styled_with_class(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        mut attributes: Option<&mut XmlResourceParser>, source: u32, style: Option<i32>,
        name: &[u16], class: Option<Arc<crate::native_view::ApplicationClass>>) -> Result<(Arc<TextView>, crate::native_view::ViewReference), CallbackFailure> {
        let style = style.map_or(r::EDITTEXTSTYLE, |style| style as u32);
        let fields = Arc::new(Fields { style_shortcuts_enabled: Mutex::new(false) });
        let (widget, source) = TextView::new_styled_with_parent(context.clone(), ids, attributes.as_deref_mut(),
            source, [style, 0], name, (class, fields.clone()))?;
        // EditText's own field initializer runs only after its super returns.
        *fields.style_shortcuts_enabled.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = false;
        let result = (|| {
            let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let array = match attributes {
                Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, &r::EDITTEXT, style, 0)?,
                None => theme.obtain_styled_attributes_null_classified(&r::EDITTEXT, style, 0)?,
            };
            let count = array.get_index_count()?;
            for offset in 0..count {
                let index = array.get_index(offset)?;
                if index == r::EDITTEXT_ENABLETEXTSTYLINGSHORTCUTS {
                    let enabled = array.get_boolean_classified(index, false)?;
                    *fields.style_shortcuts_enabled.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = enabled;
                }
            }
            // This original constructor has no recycle() call. Releasing the
            // local TypedArray loan must not invent a return to its object pool.
            Ok(())
        })();
        result?;
        Ok((widget, source))
    }
}
