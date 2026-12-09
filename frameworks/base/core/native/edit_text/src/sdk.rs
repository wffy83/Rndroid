// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/EditText.java
// Copyright (C) 2006 The Android Open Source Project

//! EditText API construction on the same canonical View/TextView allocation.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// # Safety
/// Original borrowed Context/parser/class/code and writable owned View result.
// API: C:android.widget.EditText#<init>(android.content.Context,android.util.AttributeSet), C:android.widget.EditText#<init>(android.content.Context,android.util.AttributeSet,int)
#[no_mangle]
pub unsafe extern "C" fn native_edit_text_sdk_new(context: *const crate::native_view::object_abi::ConstructorContext,
    attributes: *const native_system_resources_client::XmlParserSdkView, style: i32, has_style: bool,
    name: *const u16, length: usize, operations: *const crate::native_view::class_abi::ClassOperations,
     output: *mut crate::native_view::object_abi::Object) -> *mut c_void {
    let result = (|| {
        let arguments = crate::native_view::constructor_context::arguments(&*context)?;
        let constructed=(||{
        let class = crate::native_view::constructor_class(operations, &*arguments.context)?;
        let mut parser = crate::native_view::constructor_attributes(attributes)?;
        let source = parser.as_ref().map_or(0, |parser| parser.source_resource_id());
        let name = if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
        let (_widget, source) = crate::native_edit_text::EditText::new_styled_with_class(arguments.context,
            &crate::native_view::ConstructorResources::framework(), parser.as_mut(), source,
            has_style.then_some(style), name, class)?;
        Ok::<_, CallbackFailure>(crate::native_view::object_owner::result(source))
        })()?;
        Ok::<_,CallbackFailure>(constructed)
    })();
    match result { Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle() }
}
