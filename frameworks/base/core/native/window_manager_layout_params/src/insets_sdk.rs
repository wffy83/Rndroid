// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK access to the original providedInsets objects and arrays.
use super::{insets_frame_provider::{InsetsFrameProvider, InsetsSizeOverride}, sdk::complete};
use native_application_abi::{Reference, ReferenceClass};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex}};
type Array<T> = Mutex<Vec<Option<Arc<T>>>>;

trait ReferenceType {
    const CLASS: ReferenceClass;
}

impl ReferenceType for InsetsFrameProvider {
    const CLASS: ReferenceClass = ReferenceClass::INSETS_FRAME_PROVIDER;
}
impl ReferenceType for InsetsSizeOverride {
    const CLASS: ReferenceClass = ReferenceClass::INSETS_SIZE_OVERRIDE;
}
impl ReferenceType for Array<InsetsFrameProvider> {
    const CLASS: ReferenceClass = ReferenceClass::INSETS_FRAME_PROVIDER_ARRAY;
}
impl ReferenceType for Array<InsetsSizeOverride> {
    const CLASS: ReferenceClass = ReferenceClass::INSETS_SIZE_OVERRIDE_ARRAY;
}

// API: F:android.view.WindowManager.LayoutParams#providedInsets, M:android.view.InsetsFrameProvider#getInsetsSizeOverrides()
unsafe extern "C" fn retain<T>(value: *const c_void) { Arc::increment_strong_count(value.cast::<T>()); }
// API: F:android.view.WindowManager.LayoutParams#providedInsets, M:android.view.InsetsFrameProvider#getInsetsSizeOverrides()
unsafe extern "C" fn release<T>(value: *const c_void) { drop(Arc::from_raw(value.cast::<T>())); }
fn reference<T: ReferenceType>(value: Arc<T>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain::<T>, release::<T>, T::CLASS) }
}
unsafe fn original<T: ReferenceType>(value: *const Reference) -> Result<Arc<T>, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(T::CLASS) {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Insets description has another owner".encode_utf16().collect::<Vec<_>>())));
    }
    Arc::increment_strong_count(value.as_ptr().cast::<T>());
    Ok(Arc::from_raw(value.as_ptr().cast::<T>()))
}
unsafe fn size(input: *const i32) -> Option<[i32; 4]> {
    if input.is_null() { None } else { Some([*input, *input.add(1), *input.add(2), *input.add(3)]) }
}

// API: C:android.view.InsetsFrameProvider#<init>(Object,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_insets_frame_provider_sdk_new(owner: *mut c_void,
    index: i32, kind: i32, output: *mut Reference) -> *mut c_void {
    complete((|| {
        extern "C" { fn AIBinder_incStrong(value: *mut binder::unstable_api::AIBinder); }
        if !owner.is_null() { AIBinder_incStrong(owner.cast()); }
        let owner = binder::unstable_api::new_spibinder(owner.cast());
        output.write(reference(InsetsFrameProvider::new(owner.as_ref(), index, kind)?));
        Ok(())
    })())
}
// API: M:android.view.InsetsFrameProvider#setInsetsSize(android.graphics.Insets), M:android.view.InsetsFrameProvider#setMinimalInsetsSizeInDisplayCutoutSafe(android.graphics.Insets)
#[no_mangle]
pub unsafe extern "C" fn native_insets_frame_provider_sdk_size(value: *const Reference,
    minimal: bool, input: *const i32) -> *mut c_void {
    complete((|| { let value = original::<InsetsFrameProvider>(value)?;
        if minimal { value.set_minimal_insets_size_in_display_cutout_safe(size(input)); }
        else { value.set_insets_size(size(input)); }
        Ok(()) })())
}
// API: M:android.view.InsetsFrameProvider#setSource(int)
#[no_mangle]
pub unsafe extern "C" fn native_insets_frame_provider_sdk_source(value: *const Reference, source: i32) -> *mut c_void {
    complete(original::<InsetsFrameProvider>(value).map(|value| value.set_source(source)))
}
// API: M:android.view.InsetsFrameProvider#setFlags(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_insets_frame_provider_sdk_flags(value: *const Reference, flags: i32, mask: i32) -> *mut c_void {
    complete(original::<InsetsFrameProvider>(value).map(|value| value.set_flags(flags, mask)))
}
// API: M:android.view.InsetsFrameProvider#getType()
#[no_mangle]
pub unsafe extern "C" fn native_insets_frame_provider_sdk_type(value: *const Reference, output: *mut i32) -> *mut c_void {
    complete(original::<InsetsFrameProvider>(value).map(|value| output.write(value.source_type())))
}
// API: C:android.view.InsetsFrameProvider.InsetsSizeOverride#<init>(int,android.graphics.Insets)
#[no_mangle]
pub unsafe extern "C" fn native_insets_size_override_sdk_new(window_type: i32, input: *const i32,
    output: *mut Reference) -> *mut c_void {
    output.write(reference(Arc::new(InsetsSizeOverride { window_type, insets_size: size(input) })));
    std::ptr::null_mut()
}
// API: M:android.view.InsetsFrameProvider#setInsetsSizeOverrides(android.view.InsetsFrameProvider.InsetsSizeOverride[]), M:android.view.InsetsFrameProvider#getInsetsSizeOverrides()
#[no_mangle]
pub unsafe extern "C" fn native_insets_frame_provider_sdk_overrides(value: *const Reference, write: bool,
    input: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void {
    complete((|| { let value = original::<InsetsFrameProvider>(value)?;
        if write {
            value.set_insets_size_overrides(if input.is_null() { None }
                else { Some(original::<Array<InsetsSizeOverride>>(input)?) });
        } else {
            let array = value.insets_size_overrides(); present.write(array.is_some());
            if let Some(array) = array { output.write(reference(array)); }
        }
        Ok(()) })())
}
// API: F:android.view.WindowManager.LayoutParams#providedInsets
#[no_mangle]
pub unsafe extern "C" fn native_window_attrs_sdk_provided_insets(value: *const Reference, write: bool,
    input: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void {
    complete((|| { let value = super::sdk::original(value)?;
        if write {
            let array = if input.is_null() { None } else { Some(original::<Array<InsetsFrameProvider>>(input)?) };
            let retired = std::mem::replace(&mut *value.attributes().provided_insets.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner), array);
            drop(retired);
        } else {
            let array = value.attributes().provided_insets.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            present.write(array.is_some());
            if let Some(array) = array { output.write(reference(array)); }
        }
        Ok(()) })())
}

unsafe fn new_array<T: ReferenceType>(count: i32, output: *mut Reference) -> Result<(), CallbackFailure>
where Array<T>: ReferenceType
{
    if count < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
        &count.to_string().encode_utf16().collect::<Vec<_>>()))); }
    let mut array = Vec::new(); array.try_reserve_exact(count as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    array.resize_with(count as usize, || None::<Arc<T>>);
    output.write(reference(Arc::new(Mutex::new(array)))); Ok(())
}
// API: M:android.os.Parcelable.Creator#newArray(int)
#[no_mangle]
pub unsafe extern "C" fn native_insets_description_array_sdk_new(overrides: bool, count: i32,
    output: *mut Reference) -> *mut c_void {
    complete(if overrides { new_array::<InsetsSizeOverride>(count, output) }
        else { new_array::<InsetsFrameProvider>(count, output) })
}
// API: F:android.view.WindowManager.LayoutParams#providedInsets, M:android.view.InsetsFrameProvider#getInsetsSizeOverrides()
#[no_mangle]
pub unsafe extern "C" fn native_insets_description_array_sdk_length(value: *const Reference,
    overrides: bool, output: *mut usize) -> *mut c_void {
    complete(if overrides { original::<Array<InsetsSizeOverride>>(value)
        .map(|array| output.write(array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len())) }
        else { original::<Array<InsetsFrameProvider>>(value)
            .map(|array| output.write(array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len())) })
}
unsafe fn access<T: ReferenceType>(value: *const Reference, index: i32, write: bool, input: *const Reference,
    output: *mut Reference, present: *mut bool) -> Result<(), CallbackFailure>
where Array<T>: ReferenceType
{
    let array = original::<Array<T>>(value)?;
    let count = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
    if index < 0 || index as usize >= count {
        return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length={count}; index={index}").encode_utf16().collect::<Vec<_>>())));
    }
    if write {
        let value = if input.is_null() { None } else { Some(original::<T>(input)?) };
        let retired = std::mem::replace(&mut array.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)[index as usize], value);
        drop(retired);
    } else {
        let value = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index as usize].clone();
        present.write(value.is_some());
        if let Some(value) = value { output.write(reference(value)); }
    }
    Ok(())
}
// API: F:android.view.WindowManager.LayoutParams#providedInsets, M:android.view.InsetsFrameProvider#getInsetsSizeOverrides()
#[no_mangle]
pub unsafe extern "C" fn native_insets_description_array_sdk_access(value: *const Reference,
    overrides: bool, index: i32, write: bool, input: *const Reference,
    output: *mut Reference, present: *mut bool) -> *mut c_void {
    complete(if overrides { access::<InsetsSizeOverride>(value, index, write, input, output, present) }
        else { access::<InsetsFrameProvider>(value, index, write, input, output, present) })
}
