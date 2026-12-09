// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Button.java
// Copyright (C) 2006 The Android Open Source Project

//! Original android.widget.Button: its four-argument constructor is solely
//! TextView super, with buttonStyle selected by the XML overload. One original
//! View/Text/Paint allocation; no APP Button replacement or extra text state.
use native_handler_runtime::CallbackFailure;
use crate::native_text_view::{TextView,TextViewParentMethods};
use crate::native_view::{ConstructorResources,ViewContext};
use native_system_resources_client::XmlResourceParser;
use std::sync::Arc;
mod r{include!(concat!(env!("OUT_DIR"),"/button_resource_ids.rs"));}
mod sdk;
pub(crate) mod checked_state;
pub(crate) mod checked_text_view;
pub mod compound_button;
pub mod radio_button;
pub mod switch;

fn same_drawable(left: &crate::native_view::DrawableReference, right: &crate::native_view::DrawableReference) -> bool {
    use crate::native_view::drawable_handle;
    // Two SDK results can retain the same Drawable through different lease wrappers.
    Arc::ptr_eq(left, right) || drawable_handle(left) == drawable_handle(right)
}

struct ButtonMethods;

static BUTTON_METHODS: std::sync::LazyLock<Arc<ButtonMethods>> =
    std::sync::LazyLock::new(|| Arc::new(ButtonMethods));
impl TextViewParentMethods for ButtonMethods{
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.Button")
    }
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.widget.Button"))
    }
    fn is_button(&self)->bool{true}
}
/// Original Button construction on the same TextView superclass allocation.
pub struct Button;
impl Button{
    /// Same Button super for an actual APP subclass, not a TextView substitute.
    /// # Safety
    /// Use the original serialized View constructor and its live Context,
    /// optional AttributeSet parser and actual class/code. Retain their same
    /// sources through superclass callbacks and failing constructor return.
    pub unsafe fn new_declared(context:Arc<dyn ViewContext>,ids:&ConstructorResources,
        parser:Option<&mut XmlResourceParser>,source:u32,name:&[u16],
        class:Option<Arc<crate::native_view::ApplicationClass>>)->Result<(Arc<TextView>,crate::native_view::ViewReference),CallbackFailure>{
        TextView::new_styled_with_parent(context,ids,parser,source,[r::BUTTONSTYLE,0],
            name,(class,BUTTON_METHODS.clone()))
    }
    /// # Safety
    /// Original live constructor Context/parser, serialized View allocation and
    /// its same image/source retained through the complete TextView prefix.
    pub unsafe fn new_xml(context:Arc<dyn ViewContext>,ids:&ConstructorResources,
        parser:&mut XmlResourceParser,source:u32)->Result<(Arc<TextView>,crate::native_view::ViewReference),CallbackFailure>{
        TextView::new_styled_with_parent(context,ids,Some(parser),source,[r::BUTTONSTYLE,0],
            crate::native_view::declaration_name!("android.widget.Button"),(None,BUTTON_METHODS.clone()))
    }
}
