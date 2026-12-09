// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Un-themed Resources.obtainAttributes over the one shared Resources/XmlBlock owner.
#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::XmlResourceParser;
use super::resource_theme_client::StyledValue;
use native_handler_runtime::CallbackFailure;
use native_resources_read_abi::{ReadFailure, ResourceReadError};
use std::ffi::c_void;

// Both views pass the same seven STYLE_* words to the original producer.
const _: [(); std::mem::size_of::<[u32; 7]>()] = [(); std::mem::size_of::<StyledValue>()];
const _: [(); std::mem::align_of::<[u32; 7]>()] = [(); std::mem::align_of::<StyledValue>()];

extern "C" {
    #[cfg(target_os = "android")]
    fn native_resources_typed_array_peek_value(
        source: *const native_application_abi::Reference, value: *const StyledValue,
        xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
        xml_string_failed: bool, present: *mut bool, data: *mut u32,
        failure: *const ReadFailure) -> i32;
    #[cfg(target_os = "android")]
    fn native_resources_styled_array_string(
        source: *const native_application_abi::Reference, value: *const StyledValue,
        xml_string: *const u8, xml_string_length: usize, xml_string_present: bool,
        xml_string_failed: bool, emit: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool),
        context: *mut c_void, failure: *const ReadFailure) -> i32;
    fn native_resources_xml_obtain_unthemed_attributes(
        resources: *const c_void, parser: *mut c_void, attributes: *const u32, count: usize,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u32, *const u8, usize),
        source: *mut native_application_abi::Reference, failure: *const ReadFailure,
    ) -> bool;
    fn native_resources_typed_array_integer(source: *const native_application_abi::Reference,
        value: *const StyledValue, string: *const u8, length: usize, present: bool,
        fallback: i32, output: *mut i32, failure: *const ReadFailure) -> i32;
    fn native_resources_typed_array_boolean(source: *const native_application_abi::Reference,
        value: *const StyledValue, string: *const u8, length: usize, present: bool,
        fallback: bool, output: *mut bool, failure: *const ReadFailure) -> i32;
    fn native_resources_typed_array_float(source: *const native_application_abi::Reference,
        value: *const StyledValue, string: *const u8, length: usize, present: bool,
        fallback: f32, output: *mut f32, failure: *const ReadFailure) -> i32;
}

#[derive(Clone)]
struct Value {
    row: [u32; 7],
    string: Option<String>,
}

/// Selected rows from one original un-themed TypedArray until explicit recycle.
pub struct UnthemedTypedArray {
    values: Option<Vec<Value>>,
    source: Option<native_application_abi::Reference>,
}

fn original_failure(mut error: ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

pub(super) fn obtain(resources: *const c_void, parser: &mut XmlResourceParser,
    attributes: &[u32]) -> Result<UnthemedTypedArray, String> {
    obtain_classified(resources, parser, attributes).map_err(|error| error.to_string())
}

pub(super) fn obtain_classified(resources: *const c_void, parser: &mut XmlResourceParser,
    attributes: &[u32]) -> Result<UnthemedTypedArray, CallbackFailure> {
    obtain_nullable(resources, Some(parser), attributes)
}

pub(super) fn obtain_nullable(resources: *const c_void, parser: Option<&mut XmlResourceParser>,
    attributes: &[u32]) -> Result<UnthemedTypedArray, CallbackFailure> {
    // API: M:android.content.res.Resources#obtainAttributes(android.util.AttributeSet,int[])
    unsafe extern "C" fn receive(context: *mut c_void, row: *const u32,
        string: *const u8, length: usize) {
        let mut copied = [0; 7];
        copied.copy_from_slice(std::slice::from_raw_parts(row, 7));
        (*context.cast::<Vec<Value>>()).push(Value { row: copied,
            string: if string.is_null() { None } else {
                Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(string, length)).to_owned())
            },
        });
    }
    let mut values = Vec::with_capacity(attributes.len());
    let mut failure = None;
    let mut source = std::mem::MaybeUninit::uninit();
    // Xml.asAttributeSet(null) remains null. The original Resources/AssetManager
    // producer performs TypedArray.obtain before its requireNonNull("parser"),
    // so neither that order nor its real Throwable is synthesized by this view.
    let parser = parser.map_or(std::ptr::null_mut(), |parser| parser.owner_handle().cast_mut());
    if !unsafe { native_resources_xml_obtain_unthemed_attributes(
        resources, parser, attributes.as_ptr(), attributes.len(),
        (&mut values as *mut Vec<Value>).cast(), receive, source.as_mut_ptr(),
        &ReadFailure::receiver(&mut failure)) } {
        return Err(original_failure(failure.expect("paired unthemed obtain failure callback")));
    }
    let source = unsafe { source.assume_init() };
    if values.len() != attributes.len() {
        return Err(CallbackFailure::new(ResourceReadError { not_found: false, original: None,
            message: "Resources.obtainAttributes returned an incomplete TypedArray".to_owned() }));
    }
    Ok(UnthemedTypedArray { values: Some(values), source: Some(source) })
}

impl UnthemedTypedArray {
    fn value_classified(&self, index: usize) -> Result<&Value, CallbackFailure> {
        self.values.as_ref().ok_or_else(|| native_throwable_sdk::runtime_exception_message(Some(
            &"Cannot make calls to a recycled instance!".to_utf16_vec())))?
            .get(index).ok_or_else(|| CallbackFailure::new(ResourceReadError {
                not_found: false, original: None,
                message: format!("TypedArray's original array-index exception is unpaired: {index}"),
            }))
    }

    /// peekValue(index).data on this array's SAME reusable mValue. TYPE_NULL
    /// leaves that value untouched. A String row still performs the original
    /// pool load and can fail after mValue's writes; it is not a raw row read.
    #[cfg(target_os = "android")]
    pub fn peek_value_data(&self, index: usize) -> Result<Option<i32>, CallbackFailure> {
        let value = self.value_classified(index)?;
        let (text, length, present) = Self::string_view(value);
        let mut output = false;
        let mut data = 0;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_peek_value(
            self.source.as_ref().expect("live array retains obtain-time source"), value.row.as_ptr().cast(),
            text, length, present, value.row[0] == 3 && value.row[2] == u32::MAX && !present,
            &mut output, &mut data, &ReadFailure::receiver(&mut failure)) };
        if status == 0 { Ok(output.then_some(data as i32)) } else {
            Err(original_failure(failure.expect("paired unthemed peek failure callback")))
        }
    }

    /// TypedArray.getString, including TypedValue.coerceToString for non-string values.
    pub fn get_string(&self, index: usize) -> Result<Option<String>, String> {
        #[cfg(target_os = "android")]
        { self.get_string_classified(index).map_err(|error| error.to_string()) }
        #[cfg(not(target_os = "android"))]
        {
            let value = self.value_classified(index).map_err(|error| error.to_string())?;
            match value.row[0] {
                0 => Ok(None),
                3 => value.string.clone().map(Some)
                    .ok_or_else(|| "selected XML string has no pool value".to_owned()),
                kind => native_framework_resources::typed_value::coerce_to_string(
                    kind as u8, value.row[1]).map_err(|error| format!("TypedArray.getString coercion: {error:?}")),
            }
        }
    }

    /// Original getString on the same obtain-time source, including non-string
    /// getValueAt writes to its reusable mValue and the original failure readout.
    #[cfg(target_os = "android")]
    pub fn get_string_classified(&self, index: usize) -> Result<Option<String>, CallbackFailure> {
        self.get_string_units_classified(index)?.map(|units| String::from_utf16(&units)
            .map_err(|_| CallbackFailure::new(ResourceReadError { not_found: false, original: None,
                message: "TypedArray string cannot cross the existing UTF-8 caller boundary".to_owned(),
            }))).transpose()
    }

    /// The same original getString operation with lossless Java String units.
    /// Only the caller's language projection differs; no second value read occurs.
    #[cfg(target_os = "android")]
    pub fn get_string_units_classified(&self, index: usize)
        -> Result<Option<Vec<u16>>, CallbackFailure> {
        // API: M:android.content.res.TypedArray#getString(int)
        unsafe extern "C" fn receive(context: *mut c_void, units: *const u16,
            length: usize, present: bool) {
            let text = if !present { None } else if length == 0 { Some(Vec::new()) }
                else { Some(std::slice::from_raw_parts(units, length).to_vec()) };
            *context.cast::<Option<Option<Vec<u16>>>>() = Some(text);
        }
        let value = self.value_classified(index)?;
        let (text, length, present) = Self::string_view(value);
        let mut output: Option<Option<Vec<u16>>> = None;
        let mut failure = None;
        let status = unsafe { native_resources_styled_array_string(
            self.source.as_ref().expect("live array retains obtain-time source"), value.row.as_ptr().cast(),
            text, length, present, false, receive,
            (&mut output as *mut Option<Option<Vec<u16>>>).cast(),
            &ReadFailure::receiver(&mut failure)) };
        if status != 0 {
            return Err(original_failure(failure.expect("paired unthemed string failure callback")));
        }
        output.ok_or_else(|| CallbackFailure::new(ResourceReadError {
            not_found: false, original: None,
            message: "paired TypedArray string producer omitted its nullable result".to_owned(),
        }))
    }

    fn string_view(value: &Value) -> (*const u8, usize, bool) {
        value.string.as_ref().map_or((std::ptr::null(), 0, false),
            |text| (text.as_ptr(), text.len(), true))
    }

    /// Original getType reads only STYLE_TYPE after the recycled check. It
    /// does not call getValueAt or overwrite this TypedArray's reusable mValue.
    pub fn get_type_classified(&self, index: usize) -> Result<i32, CallbackFailure> {
        Ok(self.value_classified(index)?.row[0] as i32)
    }

    /// Original getNonResourceString: only a String with a negative XML
    /// cookie reads mXml's original pool. No coercion or mValue write occurs.
    #[cfg(target_os = "android")]
    pub fn get_non_resource_string_units(&self, index: usize)
        -> Result<Option<Vec<u16>>, CallbackFailure> {
        let value = self.value_classified(index)?;
        if value.row[0] == 3 && (value.row[2] as i32) < 0 {
            // In this String-only branch getString uses the SAME source.text
            // and original pooled text.toString without its getValueAt path.
            self.get_string_units_classified(index)
        } else { Ok(None) }
    }

    /// Original getBoolean over the selected STYLE7 row and its actual loaded XML/pool text.
    pub fn get_boolean_classified(&self, index: usize, fallback: bool) -> Result<bool, CallbackFailure> {
        let value = self.value_classified(index)?;
        let (text, length, present) = Self::string_view(value);
        let mut output = false;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_boolean(
            self.source.as_ref().expect("live array retains obtain-time source"), value.row.as_ptr().cast(),
            text, length, present, fallback, &mut output, &ReadFailure::receiver(&mut failure)) };
        if status == 0 { Ok(output) } else {
            Err(original_failure(failure.expect("paired unthemed boolean failure callback")))
        }
    }

    /// Existing String-returning consumer boundary; the actual conversion executes in Resources.
    pub fn get_boolean(&self, index: usize, fallback: bool) -> Result<bool, String> {
        self.get_boolean_classified(index, fallback).map_err(|error| error.to_string())
    }

    /// TypedArray.getResourceId returns only a resolved non-null ID.
    pub fn get_resource_id(&self, index: usize, fallback: i32) -> Result<i32, String> {
        self.get_resource_id_classified(index, fallback).map_err(|error| error.to_string())
    }

    /// Same getResourceId scalar branch without losing the original recycled-call failure.
    pub fn get_resource_id_classified(&self, index: usize, fallback: i32)
        -> Result<i32, CallbackFailure> {
        let value = self.value_classified(index)?;
        Ok(if value.row[0] != 0 && value.row[3] != 0 { value.row[3] as i32 } else { fallback })
    }

    /// Original getInt; no XmlUtils/Integer algorithm or StrictMode owner is linked into the client.
    pub fn get_int_classified(&self, index: usize, fallback: i32) -> Result<i32, CallbackFailure> {
        let value = self.value_classified(index)?;
        let (text, length, present) = Self::string_view(value);
        let mut output = 0;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_integer(
            self.source.as_ref().expect("live array retains obtain-time source"), value.row.as_ptr().cast(),
            text, length, present, fallback, &mut output, &ReadFailure::receiver(&mut failure)) };
        if status == 0 { Ok(output) } else {
            Err(original_failure(failure.expect("paired unthemed int failure callback")))
        }
    }

    /// Existing String-returning consumer boundary over the same original getInt operation.
    pub fn get_int(&self, index: usize, fallback: i32) -> Result<i32, String> {
        self.get_int_classified(index, fallback).map_err(|error| error.to_string())
    }

    /// Original TypedArray.getFloat, with complete cookie/config/density/source facts and same CF.
    pub fn get_float_classified(&self, index: usize, fallback: f32) -> Result<f32, CallbackFailure> {
        let value = self.value_classified(index)?;
        let (text, length, present) = Self::string_view(value);
        let mut output = 0.0;
        let mut failure = None;
        let status = unsafe { native_resources_typed_array_float(
            self.source.as_ref().expect("live array retains obtain-time source"), value.row.as_ptr().cast(),
            text, length, present, fallback, &mut output, &ReadFailure::receiver(&mut failure)) };
        if status == 0 { Ok(output) } else {
            Err(original_failure(failure.expect("paired unthemed float failure callback")))
        }
    }

    /// Original BaseInterpolator constructor reads the selected Native-to-Java configuration mask.
    pub fn get_changing_configurations(&self) -> Result<u32, CallbackFailure> {
        let values = self.values.as_ref().ok_or_else(|| native_throwable_sdk::runtime_exception_message(Some(
            &"Cannot make calls to a recycled instance!".to_utf16_vec())))?;
        Ok(values.iter().filter(|value| value.row[0] != 0).fold(0,
            |mask, value| mask | native_activity_info_config::from_native(value.row[4])))
    }

    /// TypedArray.hasValue, including false for undefined and explicit empty.
    pub fn has_value(&self, index: usize) -> Result<bool, CallbackFailure> {
        Ok(self.value_classified(index)?.row[0] != 0)
    }

    /// Original explicit TypedArray.recycle; repeated recycle is a caller error.
    pub fn recycle(&mut self) -> Result<(), String> {
        if self.values.take().is_none() { return Err("TypedArray recycled twice!".to_owned()); }
        self.source.take();
        Ok(())
    }

    /// Explicit recycle on the same array and source. The selected XML constructor
    /// recycles once; the old second-recycle mData diagnostic remains unpaired.
    pub fn recycle_classified(&mut self) -> Result<(), CallbackFailure> {
        if self.values.take().is_none() {
            return Err(CallbackFailure::new(ResourceReadError { not_found: false, original: None,
                message: "TypedArray second-recycle mData diagnostic is unpaired".to_owned() }));
        }
        self.source.take();
        Ok(())
    }
}
