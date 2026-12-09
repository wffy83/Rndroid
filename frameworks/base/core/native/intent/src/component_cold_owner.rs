// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ComponentName(Context,Class) original constructor argument evaluation.
use native_handler_runtime::CallbackFailure;
use native_application_abi::Reference;
use std::ffi::c_void;
type Receive = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void;
/// # Safety
/// Same synchronous Context getter and finite original Class definition name.
// API: C:android.content.ComponentName#<init>(android.content.Context,Class<?>)
#[no_mangle]
pub unsafe extern "C" fn native_component_name_sdk_context_class(
    context: *mut c_void,
    package: unsafe extern "C" fn(*mut c_void, *mut c_void, Receive) -> *mut c_void,
    class: *const u16,
    length: usize,
    present: bool,
    output: *mut Reference,
) -> *mut c_void {
    // API: C:android.content.ComponentName#<init>(android.content.Context,Class<?>)
    unsafe extern "C" fn received(
        context: *mut c_void,
        text: *const u16,
        length: usize,
        present: bool,
    ) -> *mut c_void {
        let out = &mut *context.cast::<Option<Vec<u16>>>();
        if !present {
            *out = None;
            return std::ptr::null_mut();
        }
        let mut value = Vec::new();
        if value.try_reserve_exact(length).is_err() {
            return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
        }
        if length > 0 {
            value.extend_from_slice(std::slice::from_raw_parts(text, length));
        }
        *out = Some(value);
        std::ptr::null_mut()
    }
    let result = (|| {
        let mut name = None;
        let failure = package(
            context,
            (&mut name as *mut Option<Vec<u16>>).cast(),
            received,
        );
        if !failure.is_null() {
            return Err(CallbackFailure::from_owned_handle(failure));
        }
        // ctx.getPackageName executes before cls.getName, including Class null.
        if !present {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        let name = name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let class = if length == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(class, length)
        };
        let mut units = Vec::new();
        units
            .try_reserve_exact(class.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        units.extend_from_slice(class);
        let value = crate::native_intent::Utf16ComponentName::from_utf16(name, units);
        output.write(super::reference(
            crate::native_intent::component_reference::ComponentReference::from_utf16_name(&value),
        ));
        Ok(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
