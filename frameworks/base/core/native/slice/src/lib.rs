// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/slice/Slice.java
// Copyright (C) 2017 The Android Open Source Project

//! Platform Slice and SliceItem values admitted by the lockscreen Slice path.

#[cfg(not(native_framework_libcore))]
extern crate self as native_slice;
#[cfg(not(native_framework_libcore))]
extern crate native_icon_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_slice_spec;
#[cfg(not(native_framework_libcore))]
extern crate native_text_utils;

use binder::binder_impl::BorrowedParcel;
use native_binder_death::{failure::status_to_callback_failure, proxy};
use crate::native_bundle_object::BundleReference;
use native_bundle_object_client::{ParcelResult, Parcelable, ParcelableOps, ParcelableReference, Text};
use native_handler_runtime::CallbackFailure;
use crate::native_icon_owner::Icon;
use crate::native_pending_intent_client::NativePendingIntent;
use crate::native_slice_spec::SliceSpec;
use crate::native_spannable::TextRef;
use crate::native_uri::Uri;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

mod sdk_owner;

/// Original Parcelable declaring class.
pub const CLASS_NAME: &str = "android.app.slice.Slice";
type StringArray = Option<Vec<Option<Vec<u16>>>>;
type Result<T> = std::result::Result<T, CallbackFailure>;

/// A Slice owns its immutable item array and hints, with shared original
/// Uri, Icon, text, action and child Slice allocations. addAction can clear a
/// child Slice's spec through the same object even if another item retains it.
pub struct Slice {
    uri: Option<Arc<Uri>>,
    hints: StringArray,
    items: Vec<SliceItem>,
    spec: Mutex<Option<SliceSpec>>,
}

#[derive(Clone)]
/// Original SliceItem holding the item value and its typed labels.
pub struct SliceItem {
    hints: StringArray,
    format: Vec<u16>,
    subtype: Option<Vec<u16>>,
    value: ItemValue,
}

#[derive(Clone)]
enum ItemValue {
    Slice(Arc<Slice>),
    Text(Option<TextRef>),
    Image(Arc<Icon>),
    Action(Option<NativePendingIntent>, Arc<Slice>),
    Int(i32),
    Long(i64),
    Bundle(BundleReference),
}

impl ItemValue {
    fn format(&self) -> &'static str {
        match self {
            Self::Slice(_) => "slice",
            Self::Text(_) => "text",
            Self::Image(_) => "image",
            Self::Action(..) => "action",
            Self::Int(_) => "int",
            Self::Long(_) => "long",
            Self::Bundle(_) => "bundle",
        }
    }
}

/// Original Slice.Builder fields. Mutated only by its issuing SDK caller.
struct Builder {
    uri: Arc<Uri>,
    spec: Option<SliceSpec>,
    items: Vec<SliceItem>,
}

impl Builder {
    fn push(&mut self, value: ItemValue, subtype: Option<Vec<u16>>, hints: StringArray) {
        let hints = match &value {
            ItemValue::Slice(child) => child.hints.clone(),
            ItemValue::Action(_, child) => {
                let hints = child.hints.clone();
                child.spec().take();
                hints
            }
            _ => hints,
        };
        let format = value.format().encode_utf16().collect();
        self.items.push(SliceItem { hints, format, subtype, value });
    }

    fn build(&self, hints: StringArray) -> Arc<Slice> {
        Arc::new(Slice {
            uri: Some(self.uri.clone()),
            hints,
            items: self.items.clone(),
            spec: Mutex::new(self.spec.clone()),
        })
    }
}

impl Slice {
    fn spec(&self) -> MutexGuard<'_, Option<SliceSpec>> {
        self.spec.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Original Slice.CREATOR body. The enclosing Parcel owns the class header.
    pub fn read_from_parcel(source: &BorrowedParcel<'_>) -> Result<Arc<Self>> {
        read_slice(source, 0)
    }

    /// Original Slice.writeToParcel, including child flags and unflagged Uri.
    pub fn write_to_parcel(&self, destination: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<()> {
        write_slice(self, destination, flags, 0)
    }

    /// Transfer an original Slice via Bundle's existing owner reference.
    pub fn into_parcelable(self: Arc<Self>) -> Parcelable {
        unsafe {
            Parcelable::from_owned(ParcelableReference {
                object: Arc::into_raw(self).cast(),
                operations: &OPERATIONS,
            })
        }
    }

    /// Recover the same Slice locally after checking the declaring owner.
    pub fn retain_parcelable(value: &ParcelableReference) -> Option<Arc<Self>> {
        if !std::ptr::eq(value.operations, &OPERATIONS) || value.object.is_null() {
            return None;
        }
        let value = value.object.cast::<Self>();
        unsafe {
            Arc::increment_strong_count(value);
            Some(Arc::from_raw(value))
        }
    }

    /// Uri for the original Slice diagnostics and for the original Slice.getUri.
    pub fn uri(&self) -> Option<&Arc<Uri>> { self.uri.as_ref() }

    /// Original Slice.getItems view, preserving order and the same child allocations.
    pub fn items(&self) -> &[SliceItem] { &self.items }

    /// Original Slice.toString used by Parcel's mismatched-length diagnostic.
    pub fn diagnostic_text(&self) -> Result<Vec<u16>> {
        let mut output = Vec::new();
        self.write_diagnostic_text(&mut output, 0)?;
        Ok(output)
    }

    fn write_diagnostic_text(&self, output: &mut Vec<u16>, depth: usize) -> Result<()> {
        check_depth(depth)?;
        for item in &self.items {
            output.extend(std::iter::repeat(b' ' as u16).take(depth * 3));
            match &item.value {
                ItemValue::Slice(child) if item.format.iter().copied().eq("slice".encode_utf16()) => {
                    output.extend("slice:\n".encode_utf16());
                    child.write_diagnostic_text(output, depth + 1)?;
                    continue;
                }
                ItemValue::Text(text) if item.format.iter().copied().eq("text".encode_utf16()) => {
                    output.extend("text: ".encode_utf16());
                    if let Some(text) = text {
                        output.extend(text.text().to_utf16()?);
                    } else {
                        output.extend("null".encode_utf16());
                    }
                }
                _ => output.extend_from_slice(&item.format),
            }
            output.push(b'\n' as u16);
        }
        Ok(())
    }
}

impl SliceItem {
    /// Original getHints String membership.
    pub fn has_hint(&self, hint: &[u16]) -> bool {
        self.hints.iter().flatten().any(|value| value.as_deref() == Some(hint))
    }

    /// Child Slice of a slice or action item.
    pub fn child(&self) -> Option<&Slice> {
        match &self.value {
            ItemValue::Slice(child) | ItemValue::Action(_, child) => Some(child),
            _ => None,
        }
    }

    /// Original text of a text item.
    pub fn text(&self) -> Option<&TextRef> {
        match &self.value {
            ItemValue::Text(text) => text.as_ref(),
            _ => None,
        }
    }
}

fn bad_parcel(message: &str) -> CallbackFailure {
    proxy::bad_parcelable_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}

fn check_depth(depth: usize) -> Result<()> {
    // Parcel input must not exhaust the native Binder thread's stack.
    if depth < 128 { Ok(()) } else { Err(bad_parcel("Slice nesting exceeds the Parcel limit")) }
}

fn read_hints(source: &BorrowedParcel<'_>) -> Result<StringArray> {
    let position = source.get_data_position();
    let count = proxy::read_int(source);
    let available = source.get_data_size().saturating_sub(source.get_data_position());
    // Every nullable String uses at least a length word. Keep malformed
    // arrays from driving allocation or repeated reads after the Parcel ends.
    if count > available / 4 {
        return Err(bad_parcel("Invalid Slice hint array size"));
    }
    unsafe { source.set_data_position(position) }
        .map_err(binder::Status::from).map_err(status_to_callback_failure)?;
    crate::native_parcel_owner::value::create_string16_array(source)
}

fn read_slice(source: &BorrowedParcel<'_>, depth: usize) -> Result<Arc<Slice>> {
    check_depth(depth)?;
    let hints = read_hints(source)?;
    let count = proxy::read_int(source);
    let available = source.get_data_size().saturating_sub(source.get_data_position());
    if count < 0 || count > available / 12 {
        return Err(bad_parcel("Invalid SliceItem array size"));
    }
    let mut items = Vec::new();
    items.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count {
        items.push(read_item(source, depth)?);
    }
    let uri = Uri::read_from_parcel(source).map_err(status_to_callback_failure)?.map(Arc::new);
    let spec = if proxy::read_int(source) != 0 {
        Some(SliceSpec::read_from_parcel(source)?)
    } else { None };
    Ok(Arc::new(Slice { uri, hints, items, spec: Mutex::new(spec) }))
}

fn read_item(source: &BorrowedParcel<'_>, depth: usize) -> Result<SliceItem> {
    let hints = read_hints(source)?;
    let format = proxy::read_string16_original(source)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let subtype = proxy::read_string16_original(source)?;
    let base = format.split(|unit| *unit == b'/' as u16).next().unwrap_or_default();
    let value = match String::from_utf16_lossy(base).as_str() {
        "slice" => ItemValue::Slice(read_slice(source, depth + 1)?),
        "text" => ItemValue::Text(crate::native_text_utils::parcel::read_char_sequence(source)?),
        "image" => ItemValue::Image(Icon::read_from_parcel(source)?),
        "action" => {
            let target = proxy::read_strong_binder(source).map(NativePendingIntent::from_parcel_binder)
                .transpose().map_err(CallbackFailure::new)?;
            ItemValue::Action(target, read_slice(source, depth + 1)?)
        }
        "int" => ItemValue::Int(proxy::read_int(source)),
        "long" => ItemValue::Long(proxy::read_long(source)),
        "bundle" => {
            let bundle = BundleReference::new();
            bundle.read_from_parcel(source)?;
            ItemValue::Bundle(bundle)
        }
        "input" => return Err(native_throwable_sdk::unsupported_operation_message(Some(
            &"RemoteInput Parcelable owner is unavailable for Slice".encode_utf16().collect::<Vec<_>>(),
        ))),
        _ => {
            let mut message: Vec<u16> = "Unsupported type ".encode_utf16().collect();
            message.extend(&format);
            return Err(native_throwable_sdk::runtime_exception_message(Some(&message)));
        }
    };
    Ok(SliceItem { hints, format, subtype, value })
}

fn write_string_array(destination: &mut BorrowedParcel<'_>, strings: &StringArray) -> Result<()> {
    let Some(strings) = strings else {
        return proxy::write_int(destination, -1).map_err(status_to_callback_failure);
    };
    let length = i32::try_from(strings.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    proxy::write_int(destination, length).map_err(status_to_callback_failure)?;
    for text in strings {
        proxy::write_string16(destination, text.as_deref()).map_err(status_to_callback_failure)?;
    }
    Ok(())
}

fn write_slice(slice: &Slice, destination: &mut BorrowedParcel<'_>, flags: i32, depth: usize)
    -> Result<()> {
    check_depth(depth)?;
    write_string_array(destination, &slice.hints)?;
    let length = i32::try_from(slice.items.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    proxy::write_int(destination, length).map_err(status_to_callback_failure)?;
    for item in &slice.items {
        write_string_array(destination, &item.hints)?;
        proxy::write_string16(destination, Some(&item.format)).map_err(status_to_callback_failure)?;
        proxy::write_string16(destination, item.subtype.as_deref()).map_err(status_to_callback_failure)?;
        match &item.value {
            ItemValue::Slice(child) => write_slice(child, destination, flags, depth + 1)?,
            ItemValue::Text(text) => crate::native_text_utils::parcel::write_char_sequence(text.as_ref(), destination, flags)?,
            ItemValue::Image(icon) => icon.write_to_parcel(destination, flags)?,
            ItemValue::Action(action, child) => {
                let binder = action.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_binder();
                proxy::write_strong_binder(destination, Some(&binder)).map_err(status_to_callback_failure)?;
                write_slice(child, destination, flags, depth + 1)?;
            }
            ItemValue::Int(value) => proxy::write_int(destination, *value).map_err(status_to_callback_failure)?,
            ItemValue::Long(value) => proxy::write_long(destination, *value).map_err(status_to_callback_failure)?,
            ItemValue::Bundle(bundle) => bundle.write_to_parcel(destination, flags)?,
        }
    }
    slice.uri.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .write_to_parcel(destination).map_err(status_to_callback_failure)?;
    let spec = slice.spec().clone();
    proxy::write_int(destination, i32::from(spec.is_some())).map_err(status_to_callback_failure)?;
    if let Some(spec) = spec { spec.write_to_parcel(destination)?; }
    Ok(())
}

static OPERATIONS: ParcelableOps = ParcelableOps {
    clone_reference,
    release,
    class_name,
    write,
    describe_contents,
};

// API: M:android.os.Bundle#putParcelable(String,android.os.Parcelable)
unsafe extern "C" fn clone_reference(object: *const c_void) -> *const c_void {
    Arc::<Slice>::increment_strong_count(object.cast());
    object
}

// API: M:android.os.Bundle#putParcelable(String,android.os.Parcelable)
unsafe extern "C" fn release(object: *const c_void) {
    Arc::<Slice>::decrement_strong_count(object.cast());
}

// API: M:android.os.Bundle#putParcelable(String,android.os.Parcelable)
unsafe extern "C" fn class_name(_: *const c_void) -> Text {
    Text { data: CLASS_NAME.as_ptr(), length: CLASS_NAME.len() }
}

// API: M:android.app.slice.Slice#describeContents()
unsafe extern "C" fn describe_contents(_: *const c_void) -> i32 { 0 }

// API: M:android.app.slice.Slice#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn write(object: *const c_void, raw: *mut c_void, flags: i32) -> ParcelResult {
    let Some(mut output) = BorrowedParcel::from_raw(raw.cast()) else {
        return ParcelResult { status: binder::StatusCode::BAD_VALUE as i32, failure: std::ptr::null_mut() };
    };
    match (*object.cast::<Slice>()).write_to_parcel(&mut output, flags) {
        Ok(()) => ParcelResult::success(),
        Err(original) => ParcelResult { status: 0, failure: original.into_owned_handle() },
    }
}
