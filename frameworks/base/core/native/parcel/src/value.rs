// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Parcel.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/jni/android_os_Parcel.cpp
//   Copyright (C) 2012 The Android Open Source Project
// frameworks/base/core/jni/android_os_Parcel.h
//   Copyright (C) 2012 The Android Open Source Project

//! Original selected Parcel.readValue/writeValue/createLongArray control flow.
//! Stateless Parcelable creator/type facts are supplied by each declaring value owner.
//! This is not a ClassLoader/VM implementation or another Parcelable registry.

#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
#[path="ip_metrics_arrays.rs"]mod ip_metrics_arrays;
pub use ip_metrics_arrays::create_string16_array_original;

/// The original creator lookup's selected class/type result. Unknown classes stay
/// explicitly unpaired; no diagnostic string is used to infer an Android exception.
pub enum ParcelableCreatorMatch<T> {
    /// Same actual declaring CREATOR, after the original required-class check.
    Creator(fn(&BorrowedParcel<'_>) -> Result<T, CallbackFailure>),
    /// A known declared Parcelable which is not a subclass of the required class.
    NotSubclass,
    /// ClassLoader/creator behavior for this class is not implemented by this path.
    Unimplemented,
}

/// The same original typed readList's Class/CREATOR facts, not a registry or value state.
/// The declaring owner supplies only its class/field decoder and actual Object.toString.
pub struct TypedParcelableCreator<T> {
    /// Original required Class.getName used by Parcel's type-error messages.
    pub required_class: &'static str,
    /// Original known class/creator/type relationship, before reading Parcelable fields.
    pub lookup: fn(&[u16]) -> ParcelableCreatorMatch<T>,
    /// Actual declaring value's Object.toString, used only after a successful field read.
    pub object_to_string: fn(&T) -> Result<Vec<u16>, CallbackFailure>,
}

/// Original Parcel.readParcelable class-name header, separate from readValue's
/// tag/length and readTypedObject's integer presence. The real declaring owner
/// supplies the same creator/type facts; this adds no registry or ClassLoader.
pub fn read_parcelable<T>(parcel: &BorrowedParcel<'_>, required_class: &str,
    lookup: fn(&[u16]) -> ParcelableCreatorMatch<T>) -> Result<Option<T>, CallbackFailure> {
    let Some(name) = proxy::read_string16_original(parcel)? else { return Ok(None); };
    match lookup(&name) {
        ParcelableCreatorMatch::Creator(create) => create(parcel).map(Some),
        ParcelableCreatorMatch::NotSubclass => {
            let mut message = "Parcelable creator ".to_utf16_vec();
            message.extend_from_slice(&name);
            message.extend(format!(" is not a subclass of required class {required_class} provided in the parameter")
                .encode_utf16());
            Err(proxy::bad_type_parcelable_message(&message))
        },
        ParcelableCreatorMatch::Unimplemented => Err(unsupported(
            "Native Parcel typed Parcelable creator for this class is not implemented")),
    }
}

/// Original writeParcelable: only the nullable class-name header precedes the
/// declaring writer. No value tag, length envelope or typed-object presence is added.
pub fn write_parcelable<T>(parcel: &mut BorrowedParcel<'_>, value: Option<&T>, class_name: &str,
    flags: i32, write_fields: impl FnOnce(&T, &mut BorrowedParcel<'_>, i32) -> Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    let Some(value) = value else {
        return proxy::write_string16(parcel, None).map_err(status_to_callback_failure);
    };
    proxy::write_string16(parcel, Some(&class_name.to_utf16_vec())).map_err(status_to_callback_failure)?;
    write_fields(value, parcel, flags)
}

/// Fixed-length Parcelable reference array used by actual declaring owners.
/// The container retains each selected nullable value; callers share the same
/// element storage, without a VM array object or a second Parcelable registry.
pub type ParcelableArray<T> = Arc<Mutex<Box<[Option<T>]>>>;

/// Original readParcelableArray with a required element class. Negative count
/// returns null before allocation or creator lookup; null elements remain null.
pub fn read_parcelable_array<T>(parcel: &BorrowedParcel<'_>, required_class: &str,
    lookup: fn(&[u16]) -> ParcelableCreatorMatch<T>) -> Result<Option<ParcelableArray<T>>, CallbackFailure> {
    let count = proxy::read_int(parcel);
    if count < 0 { return Ok(None); }
    let mut entries = Vec::new();
    entries.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count { entries.push(read_parcelable(parcel, required_class, lookup)?); }
    Ok(Some(Arc::new(Mutex::new(entries.into_boxed_slice()))))
}

/// Original writeParcelableArray. It reads the fixed length once, but each
/// element at its original iteration point. No array borrow spans a virtual
/// Parcelable writer or an old element's final release.
pub fn write_parcelable_array<T: Clone>(parcel: &mut BorrowedParcel<'_>, array: Option<&ParcelableArray<T>>,
    class_name: &str, flags: i32,
    writer: fn(&T, &mut BorrowedParcel<'_>, i32) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
    let count = match array {
        None => -1,
        Some(array) => {
            let length = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            i32::try_from(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?
        },
    };
    proxy::write_int(parcel, count).map_err(status_to_callback_failure)?;
    if let Some(array) = array {
        for index in 0..count {
            let value = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index as usize].clone();
            write_parcelable(parcel, value.as_ref(), class_name, flags, writer)?;
        }
    }
    Ok(())
}

/// Parcel.createLongArray reads N first. Negative or overlong N returns null without
/// consuming any element; scalar reads keep the original Parcel native read behavior.
/// Managed storage is allocated before elements, returning the original OOME on failure.
pub fn create_long_array(parcel: &BorrowedParcel<'_>)
    -> Result<Option<Vec<i64>>, CallbackFailure> {
    let count = proxy::read_int(parcel);
    let available = parcel.get_data_size().wrapping_sub(parcel.get_data_position());
    if count < 0 || count > (available >> 3) { return Ok(None); }
    let mut values = Vec::new();
    values.try_reserve_exact(count as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count { values.push(proxy::read_long(parcel)); }
    Ok(Some(values))
}
/// Same fallible original array reader used by Result-bearing Parcel consumers.
pub use create_long_array as create_long_array_original;

/// Original Parcel.createIntArray: invalid/overlong N returns null after N,
/// without consuming elements. Scalar values use the same original native reads.
pub fn create_int_array(parcel: &BorrowedParcel<'_>) -> Option<Vec<i32>> {
    let count = proxy::read_int(parcel);
    let available = parcel.get_data_size().wrapping_sub(parcel.get_data_position());
    if count < 0 || count > (available >> 2) { return None; }
    Some((0..count).map(|_| proxy::read_int(parcel)).collect())
}

fn create_primitive_array<T>(parcel:&BorrowedParcel<'_>, read:fn(&BorrowedParcel<'_>)->T)
    -> Result<Option<Vec<T>>,CallbackFailure> {
    let count=proxy::read_int(parcel);
    let available=parcel.get_data_size().wrapping_sub(parcel.get_data_position());
    if count<0||count>(available>>2){return Ok(None);}
    let mut values=Vec::new();values.try_reserve_exact(count as usize)
        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count{values.push(read(parcel));}Ok(Some(values))
}
/// Original createIntArray's nullable result and allocation-before-elements failure.
/// The older infallible native caller profile is unchanged; this Result-bearing
/// projection retains the original OOME rather than converting it to null.
pub fn create_int_array_original(parcel:&BorrowedParcel<'_>)
    ->Result<Option<Vec<i32>>,CallbackFailure>{create_primitive_array(parcel,proxy::read_int)}
/// Original createFloatArray, including the four-byte dataAvail preflight.
pub fn create_float_array_original(parcel:&BorrowedParcel<'_>)
    ->Result<Option<Vec<f32>>,CallbackFailure>{create_primitive_array(parcel,proxy::read_float)}

/// Original writeFloatArray, preserving every float's raw wire bits.
pub fn write_float_array_original(parcel:&mut BorrowedParcel<'_>,values:Option<&[f32]>)
    ->Result<(),CallbackFailure>{
    let length=match values{None=>-1,Some(values)=>i32::try_from(values.len()).map_err(CallbackFailure::new)?};
    proxy::write_int(parcel,length).map_err(status_to_callback_failure)?;
    if let Some(values)=values{for value in values{
        proxy::write_float(parcel,*value).map_err(status_to_callback_failure)?;
    }}Ok(())
}

/// The selected untyped readValue results. A declaring field's cast happens
/// only AFTER its original complete value/creator/length diagnostic was read.
pub enum OriginalValue<T> {
    /// Original null value, including a nullable String/Parcelable read as null.
    Null,
    /// Same decoded UTF-16 String.
    String(Vec<u16>),
    /// Original boxed Integer's value, not a Parcelable tag.
    Integer(i32),
    /// Actual declaring CREATOR's value.
    Parcelable(T),
    /// Original boxed Short.
    Short(i16),
    /// Original boxed Long.
    Long(i64),
    /// Original boxed Float.
    Float(f32),
    /// Original boxed Double.
    Double(f64),
    /// Original boxed Boolean.
    Boolean(bool),
    /// Original boxed Byte.
    Byte(i8),
    /// Original boxed Character.
    Character(u16),
}
impl<T> OriginalValue<T> {
    /// Actual class fact from the decoded tag or the declaring Parcelable
    /// producer. No expected field type, type-name guess or class registry.
    pub fn class_name(&self,parcelable_class:&'static str)->Option<&'static str>{
        Some(match self{Self::Null=>return None,Self::String(_)=>"java.lang.String",
            Self::Integer(_)=>"java.lang.Integer",Self::Parcelable(_)=>parcelable_class,
            Self::Short(_)=>"java.lang.Short",Self::Long(_)=>"java.lang.Long",
            Self::Float(_)=>"java.lang.Float",Self::Double(_)=>"java.lang.Double",
            Self::Boolean(_)=>"java.lang.Boolean",Self::Byte(_)=>"java.lang.Byte",
            Self::Character(_)=>"java.lang.Character"})
    }
}

/// Original selected readValue(null). No required Class is passed to CREATOR
/// lookup; a later declaring field performs its real cast. Unknown Parcelable
/// classes/other value families remain explicit unimplemented paths.
pub fn read_original_value<T>(parcel:&BorrowedParcel<'_>,
    lookup:fn(&[u16])->ParcelableCreatorMatch<T>,object_to_string:fn(&T)->Vec<u16>)
    ->Result<OriginalValue<T>,CallbackFailure>{
    read_value_frame(parcel,|kind|Ok(match kind{
        -1=>OriginalValue::Null,
        0=>match proxy::read_string16_original(parcel)?{None=>OriginalValue::Null,Some(v)=>OriginalValue::String(v)},
        1=>OriginalValue::Integer(proxy::read_int(parcel)),
        4=>match proxy::read_string16_original(parcel)?{
            None=>OriginalValue::Null,
            Some(name)=>match lookup(&name){
                ParcelableCreatorMatch::Creator(create)=>OriginalValue::Parcelable(create(parcel)?),
                ParcelableCreatorMatch::NotSubclass|ParcelableCreatorMatch::Unimplemented=>return Err(unsupported(
                    "Native Parcel untyped Parcelable creator for this class is not implemented")),
            },
        },
        5=>OriginalValue::Short(proxy::read_int(parcel) as i16),
        6=>OriginalValue::Long(proxy::read_long(parcel)),
        7=>OriginalValue::Float(proxy::read_float(parcel)),
        8=>OriginalValue::Double(f64::from_bits(proxy::read_long(parcel) as u64)),
        9=>OriginalValue::Boolean(proxy::read_int(parcel)==1),
        20=>OriginalValue::Byte(proxy::read_int(parcel) as i8),
        29=>OriginalValue::Character(proxy::read_int(parcel) as u16),
        _=>return Err(unsupported("Native Parcel untyped readValue for this value kind is not implemented")),
    }),|value|Ok(match value{
        OriginalValue::Null=>"null".to_utf16_vec(),
        OriginalValue::String(v)=>v.clone(),OriginalValue::Parcelable(v)=>object_to_string(v),
        OriginalValue::Integer(v)=>v.to_string().to_utf16_vec(),
        OriginalValue::Short(v)=>v.to_string().to_utf16_vec(),
        OriginalValue::Long(v)=>v.to_string().to_utf16_vec(),
        OriginalValue::Float(v)=>native_float_client::to_string(*v).to_utf16_vec(),
        OriginalValue::Double(v)=>native_float_client::to_string_double(*v).to_utf16_vec(),
        OriginalValue::Boolean(v)=>v.to_string().to_utf16_vec(),
        OriginalValue::Byte(v)=>v.to_string().to_utf16_vec(),
        OriginalValue::Character(v)=>vec![*v],
    }))
}

/// Original writeValue(String) selected type tags, without a length prefix.
pub fn write_string_value(parcel:&mut BorrowedParcel<'_>,value:Option<&[u16]>)
    ->Result<(),CallbackFailure>{
    let Some(value)=value else{return proxy::write_int(parcel,-1).map_err(status_to_callback_failure);};
    proxy::write_int(parcel,0).map_err(status_to_callback_failure)?;
    proxy::write_string16(parcel,Some(value)).map_err(status_to_callback_failure)
}
/// Original writeValue(Integer) selected type tags, without a length prefix.
pub fn write_integer_value(parcel:&mut BorrowedParcel<'_>,value:Option<i32>)
    ->Result<(),CallbackFailure>{
    let Some(value)=value else{return proxy::write_int(parcel,-1).map_err(status_to_callback_failure);};
    proxy::write_int(parcel,1).map_err(status_to_callback_failure)?;
    proxy::write_int(parcel,value).map_err(status_to_callback_failure)
}

/// Original createString16Array: negative N is null, otherwise allocate before
/// reading each nullable UTF-16 string. There is no primitive-array preflight.
pub fn create_string16_array(parcel: &BorrowedParcel<'_>)
    -> Result<Option<Vec<Option<Vec<u16>>>>, CallbackFailure> {
    let count = proxy::read_int(parcel);
    if count < 0 { return Ok(None); }
    let mut strings = Vec::new();
    strings.try_reserve_exact(count as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count { strings.push(proxy::read_string16(parcel)); }
    Ok(Some(strings))
}

/// Original generated Java AIDL parcelable's start/size field checks. The
/// declaring owner reads fields; this shared primitive owns size/finally only.
pub struct SizedParcelable { start: i32, size: i32 }
impl SizedParcelable {
    /// Same wrapping Java int subtraction before the next field; not a
    /// subparcel sandbox which rejects a field crossing the declared size.
    pub fn has_more(&self, parcel: &BorrowedParcel<'_>) -> bool {
        parcel.get_data_position().wrapping_sub(self.start) < self.size
    }
}

/// Original generated Java readFromParcel try/finally, including its overflow
/// exception replacing an earlier field/too-small exception. No VM metadata is
/// involved. The caller supplies the exact frozen declaring field reader.
pub fn read_sized_parcelable<T>(parcel: &BorrowedParcel<'_>,
    read: impl FnOnce(&SizedParcelable) -> Result<T, CallbackFailure>)
    -> Result<T, CallbackFailure> {
    let scope = SizedParcelable { start: parcel.get_data_position(), size: proxy::read_int(parcel) };
    let result = if scope.size < 4 {
        Err(proxy::bad_parcelable_message(Some(&"Parcelable too small".to_utf16_vec())))
    } else { read(&scope) };
    // Integer.MAX_VALUE - size is itself a Java int operation, including
    // overflow for negative sizes. Preserve finally precedence exactly.
    if scope.start > i32::MAX.wrapping_sub(scope.size) {
        return Err(proxy::bad_parcelable_message(Some(
            &"Overflow in the size of parcelable".to_utf16_vec())));
    }
    let position = scope.start.wrapping_add(scope.size);
    // The original overflow guard guarantees this nonnegative position. JNI
    // and NDK both invoke the same mature Parcel.setDataPosition here; no new
    // position validation/Throwable is inserted in the generated finally.
    unsafe { parcel.set_data_position(position) }.map_err(|status|
        status_to_callback_failure(binder::Status::from(status)))?;
    result
}

fn unsupported(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

fn wrong_value(value: &[u16], required_class: &str) -> CallbackFailure {
    let mut message = "Unparcelled object ".to_utf16_vec();
    message.extend_from_slice(value);
    message.extend(format!(" is not an instance of required class {required_class} provided in the parameter")
        .encode_utf16());
    proxy::bad_type_parcelable_message(&message)
}

/// Original readValue's selected typed Parcelable path. Tag and prefixed length precede
/// creator/type checks; length is a post-read WTF diagnostic, never a preflight bound/seek.
/// Arbitrary ClassLoader/classes/remaining value kinds are explicitly not implemented.
pub fn read_typed_parcelable_value<T>(parcel: &BorrowedParcel<'_>,
    creator: &TypedParcelableCreator<T>) -> Result<Option<T>, CallbackFailure> {
    read_value_frame(parcel,|value_type| {
    let value = match value_type {
        -1 => None,
        4 => read_parcelable(parcel, creator.required_class, creator.lookup)?,
        0 => match proxy::read_string16_original(parcel)? {
            None => None,
            Some(value) => return Err(wrong_value(&value, creator.required_class)),
        },
        1 | 5 | 20 | 29 => {
            let raw = proxy::read_int(parcel);
            let text = match value_type {
                5 => (raw as i16).to_string().to_utf16_vec(),
                20 => (raw as i8).to_string().to_utf16_vec(),
                29 => vec![raw as u16],
                _ => raw.to_string().to_utf16_vec(),
            };
            return Err(wrong_value(&text, creator.required_class));
        },
        6 => return Err(wrong_value(&proxy::read_long(parcel).to_string()
            .to_utf16_vec(), creator.required_class)),
        7 => return Err(wrong_value(&native_float_client::to_string(proxy::read_float(parcel))
            .to_utf16_vec(), creator.required_class)),
        8 => return Err(wrong_value(&native_float_client::to_string_double(
            f64::from_bits(proxy::read_long(parcel) as u64)).to_utf16_vec(),
            creator.required_class)),
        9 => return Err(wrong_value(if proxy::read_int(parcel) == 1 {
            &[116, 114, 117, 101]
        } else { &[102, 97, 108, 115, 101] }, creator.required_class)),
        2 | 11 | 12 => {
            let kind = match value_type { 2 => "java.util.HashMap", 11 => "java.util.ArrayList",
                _ => "android.util.SparseArray" };
            return Err(proxy::bad_type_parcelable_message(&format!(
                "About to unparcel a {kind}, which is not a subtype of type {} required by caller.",
                creator.required_class).to_utf16_vec()));
        },
        16 | 17 => return Err(proxy::bad_type_parcelable_message(&format!(
            "About to unparcel an array but type {} required by caller is not an array.",
            creator.required_class).to_utf16_vec())),
        _ => return Err(unsupported("Native Parcel typed readValue for this value kind is not implemented")),
    };
    Ok(value)
    }, |value| value.as_ref().map_or_else(|| Ok("null".to_utf16_vec()), creator.object_to_string))
}

fn read_value_frame<T>(parcel:&BorrowedParcel<'_>,read:impl FnOnce(i32)->Result<T,CallbackFailure>,
    object_to_string:impl FnOnce(&T)->Result<Vec<u16>, CallbackFailure>)->Result<T,CallbackFailure>{
    let value_type=proxy::read_int(parcel);
    let prefixed=matches!(value_type,2|4|11|12|16|17|21);
    let length=if prefixed{proxy::read_int(parcel)}else{0};
    let start=parcel.get_data_position();
    let value=read(value_type)?;
    if prefixed {
        let actual = parcel.get_data_position().wrapping_sub(start);
        if actual != length {
            let mut message = "Unparcelling of ".to_utf16_vec();
            message.extend(object_to_string(&value)?);
            message.extend(format!(" of type VAL_PARCELABLE  consumed {actual} bytes, but {length} expected.")
                .encode_utf16());
            crate::native_log_wtf::wtf_stack_units(crate::native_log_wtf::SYSTEM, "Parcel", &message)
                .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
        }
    }
    Ok(value)
}

/// Original writeValue's null/Parcelable tag and length prefix. The declaring owner
/// emits only its Parcelable fields; original nativeSetDataPosition's void result is
/// not turned into a new Java failure. Actual write failures keep the original cause.
pub fn write_typed_parcelable_value<T>(parcel: &mut BorrowedParcel<'_>, value: Option<&T>,
    class_name: &str, write_fields: fn(&T, &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    let Some(value) = value else {
        return proxy::write_int(parcel, -1).map_err(status_to_callback_failure);
    };
    proxy::write_int(parcel, 4).map_err(status_to_callback_failure)?;
    let length_offset = parcel.get_data_position();
    proxy::write_int(parcel, -1).map_err(status_to_callback_failure)?;
    let start = parcel.get_data_position();
    proxy::write_string16(parcel, Some(&class_name.to_utf16_vec()))
        .map_err(status_to_callback_failure)?;
    write_fields(value, parcel)?;
    let end = parcel.get_data_position();
    let _ = unsafe { parcel.set_data_position(length_offset) };
    proxy::write_int(parcel, end.wrapping_sub(start)).map_err(status_to_callback_failure)?;
    let _ = unsafe { parcel.set_data_position(end) };
    Ok(())
}
