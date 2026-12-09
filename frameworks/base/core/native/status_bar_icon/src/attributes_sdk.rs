// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SDK projection only; CommandQueue owns message policy and callback/recycle order.
use super::{array_sdk, register_result::ReferenceArray};
use native_application_abi::Reference;
use crate::native_appearance_region::AppearanceRegion;
use native_handler_runtime::CallbackFailure;
use crate::native_letterbox_details::LetterboxDetails;
use crate::native_some_args::{Object, SomeArgs};
use std::{ffi::c_void, sync::{Arc, Mutex}};
#[path = "attributes_abi.rs"] mod abi;

fn array<T: Send + Sync + 'static>(value: Option<Object>) -> Result<Option<ReferenceArray<T>>, CallbackFailure> {
    value.map(|value| value.downcast::<Mutex<Box<[Option<Arc<T>>]>>>().map_err(|_| CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "NativeBoundary: SomeArgs array has another element owner")))).transpose()
}

// API: F:com.android.internal.os.SomeArgs#argi1, F:com.android.internal.os.SomeArgs#argi2, F:com.android.internal.os.SomeArgs#argi3, F:com.android.internal.os.SomeArgs#argi4, F:com.android.internal.os.SomeArgs#argi5, F:com.android.internal.os.SomeArgs#arg1, F:com.android.internal.os.SomeArgs#arg3, F:com.android.internal.os.SomeArgs#arg4
#[no_mangle]
pub unsafe extern "C" fn native_statusbar_attributes_args(value: *const Reference, input: *const abi::FieldsView,
    context: *mut c_void, receive: Option<unsafe extern "C" fn(*mut c_void, *const abi::FieldsView) -> *mut c_void>) -> *mut c_void {
    let result = (|| {
        let args = SomeArgs::from_reference(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        if let Some(input) = input.as_ref() {
            args.with_fields(|fields| fields.integers[..3].copy_from_slice(&[input.display, input.appearance, i32::from(input.ime_color)]));
            let regions: Option<Object> = if input.regions.is_null() { None }
                else { Some(array_sdk::original::<Mutex<Box<[Option<Arc<AppearanceRegion>>]>>>(input.regions)?) };
            let retired = args.with_fields(|fields| std::mem::replace(&mut fields.objects[0], regions)); drop(retired);
            args.with_fields(|fields| fields.integers[3..5].copy_from_slice(&[input.behavior, input.requested]));
            let package: Option<Object> = if input.package_present {
                let mut value = Vec::new(); value.try_reserve_exact(input.package_length)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                if input.package_length != 0 { value.extend_from_slice(std::slice::from_raw_parts(input.package, input.package_length)); }
                Some(Arc::new(value))
            } else { None };
            let retired = args.with_fields(|fields| std::mem::replace(&mut fields.objects[2], package)); drop(retired);
            let letterboxes: Option<Object> = if input.letterboxes.is_null() { None }
                else { Some(array_sdk::original::<Mutex<Box<[Option<Arc<LetterboxDetails>>]>>>(input.letterboxes)?) };
            let retired = args.with_fields(|fields| std::mem::replace(&mut fields.objects[3], letterboxes)); drop(retired);
        }
        if let Some(receive) = receive {
            let (ints, regions, package, letterboxes) = args.with_fields(|fields|
                (fields.integers, fields.objects[0].clone(), fields.objects[2].clone(), fields.objects[3].clone()));
            let regions = array::<AppearanceRegion>(regions)?.map(array_sdk::reference);
            let letterboxes = array::<LetterboxDetails>(letterboxes)?.map(array_sdk::reference);
            let package = package.map(|value| value.downcast::<Vec<u16>>().map_err(|_| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "NativeBoundary: SomeArgs package lost its UTF-16 value")))).transpose()?;
            let package_owner = package.as_ref().map(|value| array_sdk::package_reference(value.clone()));
            let fields = abi::FieldsView { display: ints[0], appearance: ints[1],
                regions: regions.as_ref().map_or(std::ptr::null(), |value| value), ime_color: ints[2] == 1,
                behavior: ints[3], requested: ints[4], package: package.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
                package_length: package.as_ref().map_or(0, |value| value.len()), package_present: package.is_some(),
                package_owner: package_owner.as_ref().map_or(std::ptr::null(), |value| value),
                letterboxes: letterboxes.as_ref().map_or(std::ptr::null(), |value| value) };
            let error = receive(context, &fields);
            if !error.is_null() { return Err(CallbackFailure::from_owned_handle(error)); }
        }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
