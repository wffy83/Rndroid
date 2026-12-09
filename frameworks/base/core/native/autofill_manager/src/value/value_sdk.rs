// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Public SDK references to the immutable AutofillValue object.
use super::{AutofillValue, DATE, LIST, TOGGLE};
use native_application_abi::{DeclaredReferenceClass, Reference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr, sync::Arc};

static CLASS: DeclaredReferenceClass = DeclaredReferenceClass::new();

// API: M:android.view.autofill.AutofillValue#forText(CharSequence)
unsafe extern "C" fn retain(pointer: *const c_void) {
    unsafe { Arc::increment_strong_count(pointer.cast::<AutofillValue>()) };
}

// API: M:android.view.autofill.AutofillValue#forText(CharSequence)
unsafe extern "C" fn release(pointer: *const c_void) {
    drop(unsafe { Arc::from_raw(pointer.cast::<AutofillValue>()) });
}

pub(crate) fn reference(value: AutofillValue) -> Reference {
    unsafe {
        Reference::from_class_parts(
            Arc::into_raw(Arc::new(value)).cast(),
            retain,
            release,
            CLASS.identity(),
        )
    }
}

pub(crate) fn acquire(value: &Reference) -> Result<&AutofillValue, CallbackFailure> {
    if !value.has_class(CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    // The class identity is issued only by reference(), which keeps this Arc live.
    Ok(unsafe { &*value.as_ptr().cast::<AutofillValue>() })
}

fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// Nullable text reference and writable output. Output is initialized when present.
// API: M:android.view.autofill.AutofillValue#forText(CharSequence)
#[no_mangle]
pub unsafe extern "C" fn native_autofill_value_sdk_for_text(
    value: *const Reference,
    present: *mut bool,
    out: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let value = unsafe { value.as_ref() }
            .map(|value| unsafe { crate::native_spannable::sdk::acquire(value) })
            .transpose()?;
        let value = AutofillValue::for_text(value)?;
        unsafe { present.write(value.is_some()) };
        if let Some(value) = value {
            unsafe { out.write(reference(value)) };
        }
        Ok(())
    })())
}

/// # Safety
/// Writable scalar factory result.
// API: M:android.view.autofill.AutofillValue#forToggle(boolean), M:android.view.autofill.AutofillValue#forList(int), M:android.view.autofill.AutofillValue#forDate(long)
#[no_mangle]
pub unsafe extern "C" fn native_autofill_value_sdk_for_scalar(
    kind: i32,
    value: i64,
    out: *mut Reference,
) -> *mut c_void {
    let value = match kind {
        TOGGLE => AutofillValue::Toggle(value != 0),
        LIST => AutofillValue::List(value as i32),
        DATE => AutofillValue::Date(value),
        _ => return finish(Err(native_throwable_sdk::illegal_argument_message(None))),
    };
    unsafe { out.write(reference(value)) };
    ptr::null_mut()
}

/// # Safety
/// Original AutofillValue reference and writable type result.
// API: M:android.view.autofill.AutofillValue#isText(), M:android.view.autofill.AutofillValue#isToggle(), M:android.view.autofill.AutofillValue#isList(), M:android.view.autofill.AutofillValue#isDate()
#[no_mangle]
pub unsafe extern "C" fn native_autofill_value_sdk_kind(
    value: &Reference,
    out: *mut i32,
) -> *mut c_void {
    finish(acquire(value).map(|value| unsafe { out.write(value.kind()) }))
}

/// # Safety
/// Original value and writable output, initialized only for a non-null text.
// API: M:android.view.autofill.AutofillValue#getTextValue()
#[no_mangle]
pub unsafe extern "C" fn native_autofill_value_sdk_text(
    value: &Reference,
    present: *mut bool,
    out: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let value = acquire(value)?.text()?;
        unsafe { present.write(value.is_some()) };
        if let Some(value) = value {
            unsafe { out.write(crate::native_spannable::sdk::reference(value)) };
        }
        Ok(())
    })())
}

/// # Safety
/// Original value borrowed through return and writable scalar result.
// API: M:android.view.autofill.AutofillValue#getToggleValue(), M:android.view.autofill.AutofillValue#getListValue(), M:android.view.autofill.AutofillValue#getDateValue()
#[no_mangle]
pub unsafe extern "C" fn native_autofill_value_sdk_scalar(
    value: &Reference,
    kind: i32,
    out: *mut i64,
) -> *mut c_void {
    finish((|| {
        let value = acquire(value)?;
        let scalar = match kind {
            TOGGLE => i64::from(value.toggle()?),
            LIST => i64::from(value.list()?),
            DATE => value.date()?,
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        unsafe { out.write(scalar) };
        Ok(())
    })())
}

/// # Safety
/// Original value, nullable peer and writable result.
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
pub unsafe extern "C" fn native_autofill_value_sdk_equals(
    value: &Reference,
    other: *const Reference,
    out: *mut bool,
) -> *mut c_void {
    finish((|| {
        let other = unsafe { other.as_ref() }
            .filter(|value| value.has_class(CLASS.identity()))
            .map(acquire)
            .transpose()?;
        let equal = acquire(value)?.equals(other)?;
        unsafe { out.write(equal) };
        Ok(())
    })())
}

/// # Safety
/// Original value and writable hash output.
// API: M:java.lang.Object#hashCode()
#[no_mangle]
pub unsafe extern "C" fn native_autofill_value_sdk_hash_code(
    value: &Reference,
    out: *mut i32,
) -> *mut c_void {
    finish(
        acquire(value)
            .and_then(AutofillValue::hash_code)
            .map(|hash| unsafe { out.write(hash) }),
    )
}

/// # Safety
/// The writable output receives the original formatted Java String as a CharSequence.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_autofill_value_sdk_to_string(
    value: &Reference,
    out: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let string = acquire(value)?.java_string()?;
        let plain = crate::native_spannable::PlainText::from_owned(string.encode_utf16().collect());
        unsafe { out.write(crate::native_spannable::sdk::reference(plain.rooted())) };
        Ok(())
    })())
}
