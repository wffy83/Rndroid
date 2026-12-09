// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Button.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Button(Context, AttributeSet) on the canonical View allocation.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// # Safety
/// Live original constructor arguments, same declaring class/code and output.
// API: C:android.widget.Button#<init>(android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_button_sdk_new(
    context:*const crate::native_view::object_abi::ConstructorContext,
    attributes:*const native_system_resources_client::XmlParserSdkView,
    name:*const u16,length:usize,operations:*const crate::native_view::class_abi::ClassOperations,
    output:*mut crate::native_view::object_abi::Object)->*mut c_void{
    let result=(||{
        let arguments=crate::native_view::constructor_context::arguments(&*context)?;
        let constructed=(||{
        let class=crate::native_view::constructor_class(operations, &*arguments.context)?;
        let mut parser=crate::native_view::constructor_attributes(attributes)?;
        let source=parser.as_ref().map_or(0,|value|value.source_resource_id());
        let name=if length==0{&[]}else{std::slice::from_raw_parts(name,length)};
        let (_value,source)=crate::native_button::Button::new_declared(arguments.context,&crate::native_view::ConstructorResources::framework(),
            parser.as_mut(),source,name,class)?;
        Ok::<_,CallbackFailure>(crate::native_view::object_owner::result(source))
        })()?;
        Ok::<_,CallbackFailure>(constructed)
    })();
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}

/// Original CompoundButton.setChecked(boolean) on this canonical Switch/CompoundButton View.
/// # Safety
/// Live View Reference on the UI thread through synchronous completion.
// API: M:android.widget.CompoundButton#setChecked(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_set_checked(
    view: *const native_application_abi::Reference,
    checked: bool,
) -> *mut c_void {
    let result = (|| {
        let reference = view
            .as_ref()
            .and_then(|v| crate::native_view::ViewReference::acquire_from_reference(v).transpose())
            .transpose()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_button::compound_button::with_compound_button(&reference, |tv, _| {
            tv.set_checked_if_checkable(checked).map(|_| ())
        })
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original CompoundButton.isChecked() on this canonical Switch/CompoundButton View.
/// # Safety
/// Live View Reference and writable output pointer through synchronous completion.
// API: M:android.widget.CompoundButton#isChecked()
#[no_mangle]
pub unsafe extern "C" fn native_compound_button_sdk_is_checked(
    view: *const native_application_abi::Reference,
    output: *mut bool,
) -> *mut c_void {
    let result = (|| {
        let reference = view
            .as_ref()
            .and_then(|v| crate::native_view::ViewReference::acquire_from_reference(v).transpose())
            .transpose()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let checked =
            crate::native_button::compound_button::with_compound_button(&reference, |tv, _| {
                tv.checked_state()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
            })?;
        output.write(checked);
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
