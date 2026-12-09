// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Parcel's typed Parcelable object/array/list/map/sparse-array protocol.
//!
//! Holding table: Parcel is borrowed for the synchronous operation. The original creator,
//! source descriptor and destination descriptor cover every callback through RETURN. Source
//! getters return an owned same-member hold; no element or storage guard spans its writer.
//! Destination operations perform their own short field loan and retire replaced values only
//! after that loan ends. A descriptor can be an owned Vec, or the original owner's shared
//! capability for a live container; it is not a second collection or a Class/creator registry.
//!
//! The two readTypedArray overloads fold into read_typed_array and create_typed_array;
//! the deprecated allocating overload adds no state or wire. The no-flags list writer
//! delegates with zero flags. Thus all fourteen original typed entrypoints use the bodies
//! below. Untyped value tags, Bundle, class-name headers and creator lookup are separate.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_parcel_owner::parcel::Parcel;
use native_handler_runtime::CallbackFailure;
use native_java_lang_string_sdk::Utf16String;
use crate::native_parcel_value_io::{parcelable::Creator, Read, Write};

type Result<T> = std::result::Result<T, CallbackFailure>;

fn npe(message: &str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}

/// Original readTypedObject: every nonzero presence invokes the same declaring creator.
/// A creator's nullable result is flattened, rather than making presence imply nonnull data.
pub fn read_typed_object<P: Read + ?Sized, T, C, U, AR>(
    parcel: &mut P,
    creator: Option<&C>,
) -> Result<Option<T>>
where
    C: Creator<P, Value = U, Array = AR, Error = CallbackFailure> + ?Sized,
    U: Into<Option<T>>,
{
    if parcel.read_int() == 0 {
        return Ok(None);
    }
    let creator = creator.ok_or_else(|| npe(
        "Attempt to invoke interface method 'java.lang.Object android.os.Parcelable$Creator.createFromParcel(android.os.Parcel)' on a null object reference"))?;
    creator.create_from_parcel(parcel).map(Into::into)
}

/// Original writeTypedObject: commit presence before calling the actual writer, with all flags.
pub fn write_typed_object<P: Write + ?Sized, T>(
    parcel: &mut P,
    value: Option<&T>,
    flags: i32,
    write: &impl Fn(&T, &mut P, i32) -> Result<()>,
) -> Result<()> {
    parcel
        .write_int(i32::from(value.is_some()))
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    match value {
        Some(value) => write(value, parcel, flags),
        None => Ok(()),
    }
}

/// Original createTypedArrayList. Allocate before any presence/creator read; unlike the array
/// operation, this never calls Creator.newArray, including an empty result and null creator.
pub fn create_typed_array_list<P: Read + ?Sized, T, C, U, AR>(
    parcel: &mut P,
    creator: Option<&C>,
) -> Result<Option<Vec<Option<T>>>>
where
    C: Creator<P, Value = U, Array = AR, Error = CallbackFailure> + ?Sized,
    U: Into<Option<T>>,
{
    let count = parcel.read_int();
    if count < 0 {
        return Ok(None);
    }
    let mut values = Vec::new();
    values
        .try_reserve_exact(count as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count {
        values.push(read_typed_object(parcel, creator)?);
    }
    Ok(Some(values))
}

/// Original createTypedArray, also the body of deprecated readTypedArray(Creator).
/// The declaring creator's real newArray runs before any element. Its null result is not
/// dereferenced until AFTER readTypedObject; an empty null array therefore remains null.
/// `store` is the real array owner's checked store (including bounds), not a snapshot copy.
pub fn create_typed_array<P: Read + ?Sized, T, C, U, AR, A>(
    parcel: &mut P,
    creator: Option<&C>,
    store: &impl Fn(&mut A, i32, Option<T>) -> Result<()>,
) -> Result<Option<A>>
where
    C: Creator<P, Value = U, Array = AR, Error = CallbackFailure> + ?Sized,
    U: Into<Option<T>>,
    AR: Into<Option<A>>,
{
    let count = parcel.read_int();
    if count < 0 {
        return Ok(None);
    }
    let creator = creator.ok_or_else(|| npe(
        "Attempt to invoke interface method 'java.lang.Object[] android.os.Parcelable$Creator.newArray(int)' on a null object reference"))?;
    let mut values: Option<A> = <C as Creator<P>>::new_array(creator, count)?.into();
    for index in 0..count {
        let value = read_typed_object(parcel, Some(creator))?;
        let destination = values
            .as_mut()
            .ok_or_else(|| npe("Attempt to write to null array"))?;
        store(destination, index, value)?;
    }
    Ok(values)
}

/// Original readTypedArray(array,Creator): N is consumed before the array-length access;
/// a mismatch throws before any element. Each actual store follows its completed creator.
/// A shared descriptor must keep its backing fixed and perform only short storage loans.
pub fn read_typed_array<P: Read + ?Sized, T, C, U, AR, A: ?Sized>(
    parcel: &mut P,
    destination: Option<&mut A>,
    creator: Option<&C>,
    length: &impl Fn(&A) -> Result<i32>,
    store: &impl Fn(&mut A, i32, Option<T>) -> Result<()>,
) -> Result<()>
where
    C: Creator<P, Value = U, Array = AR, Error = CallbackFailure> + ?Sized,
    U: Into<Option<T>>,
{
    let count = parcel.read_int();
    let destination = destination.ok_or_else(|| npe("Attempt to get length of null array"))?;
    if count != length(destination)? {
        return Err(native_throwable_sdk::runtime_exception_message(Some(
            &"bad array lengths".encode_utf16().collect::<Vec<_>>(),
        )));
    }
    for index in 0..count {
        let value = read_typed_object(parcel, creator)?;
        store(destination, index, value)?;
    }
    Ok(())
}

/// The three original List mutations in readTypedList, carrying the same decoded member.
/// The actual Native list owner applies these operations without a field guard across callbacks.
pub enum ListEdit<T> {
    /// Original List.set(index,value).
    Set(i32, Option<T>),
    /// Original List.add(value).
    Add(Option<T>),
    /// Original List.remove(index), including a negative N on a nonempty destination.
    Remove(i32),
}

/// Original readTypedList: capture M before reading N, then set/add/remove in that order.
/// `list` may be the existing owner's shared descriptor, allowing creator reentry into the
/// same data. No mutex/RefCell guard or exclusive backing-array loan may span its creator.
pub fn read_typed_list<P: Read + ?Sized, T, C, U, AR, L: ?Sized>(
    parcel: &mut P,
    list: Option<&mut L>,
    creator: Option<&C>,
    size: &impl Fn(&L) -> Result<i32>,
    edit: &impl Fn(&mut L, ListEdit<T>) -> Result<()>,
) -> Result<()>
where
    C: Creator<P, Value = U, Array = AR, Error = CallbackFailure> + ?Sized,
    U: Into<Option<T>>,
{
    let list = list.ok_or_else(|| {
        npe(
        "Attempt to invoke interface method 'int java.util.List.size()' on a null object reference")
    })?;
    let old_count = size(list)?;
    let count = parcel.read_int();
    let mut index = 0;
    while index < old_count && index < count {
        let value = read_typed_object(parcel, creator)?;
        edit(list, ListEdit::Set(index, value))?;
        index += 1;
    }
    while index < count {
        let value = read_typed_object(parcel, creator)?;
        edit(list, ListEdit::Add(value))?;
        index += 1;
    }
    while index < old_count {
        edit(list, ListEdit::Remove(count))?;
        index += 1;
    }
    Ok(())
}

/// Shared original writeTypedArray/writeTypedList loop. `size` runs once before the header,
/// while each getter sees the live same source at its original iteration. Use flags=0 for
/// the original no-flags writeTypedList overload. The caller retains that source to RETURN.
pub fn write_typed_list<P: Write + ?Sized, S: ?Sized, T>(
    parcel: &mut P,
    source: Option<&S>,
    flags: i32,
    size: &impl Fn(&S) -> Result<i32>,
    get: &impl Fn(&S, i32) -> Result<Option<T>>,
    write: &impl Fn(&T, &mut P, i32) -> Result<()>,
) -> Result<()> {
    let count = source.map(size).transpose()?.unwrap_or(-1);
    parcel
        .write_int(count)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    if let Some(source) = source {
        for index in 0..count {
            let value = get(source, index)?;
            write_typed_object(parcel, value.as_ref(), flags, write)?;
        }
    }
    Ok(())
}

/// Original writeTypedArray uses the same count/element loop. Its actual Native provider
/// keeps the backing/length fixed and returns the current member, never a whole-array copy.
pub fn write_typed_array<P: Write + ?Sized, S: ?Sized, T>(
    parcel: &mut P,
    source: Option<&S>,
    flags: i32,
    length: &impl Fn(&S) -> Result<i32>,
    get: &impl Fn(&S, i32) -> Result<Option<T>>,
    write: &impl Fn(&T, &mut P, i32) -> Result<()>,
) -> Result<()> {
    write_typed_list(parcel, source, flags, length, get, write)
}

/// Original no-flags writeTypedList overload passes exactly zero to every writer.
pub fn write_typed_list_default<P: Write + ?Sized, S: ?Sized, T>(
    parcel: &mut P,
    source: Option<&S>,
    size: &impl Fn(&S) -> Result<i32>,
    get: &impl Fn(&S, i32) -> Result<Option<T>>,
    write: &impl Fn(&T, &mut P, i32) -> Result<()>,
) -> Result<()> {
    write_typed_list(parcel, source, 0, size, get, write)
}

/// Original writeTypedSparseArray, with current keyAt before valueAt for every captured slot.
pub fn write_typed_sparse_array<P: Write + ?Sized, S: ?Sized, T>(
    parcel: &mut P,
    source: Option<&S>,
    flags: i32,
    size: &impl Fn(&S) -> Result<i32>,
    key_at: &impl Fn(&S, i32) -> Result<i32>,
    value_at: &impl Fn(&S, i32) -> Result<Option<T>>,
    write: &impl Fn(&T, &mut P, i32) -> Result<()>,
) -> Result<()> {
    let count = source.map(size).transpose()?.unwrap_or(-1);
    parcel
        .write_int(count)
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
    if let Some(source) = source {
        for index in 0..count {
            parcel
                .write_int(key_at(source, index)?)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            let value = value_at(source, index)?;
            write_typed_object(parcel, value.as_ref(), flags, write)?;
        }
    }
    Ok(())
}

/// Original createTypedSparseArray, retaining the same nullable members in the real sparse
/// owner. Its append handles duplicate/unsorted keys; this protocol copies no search engine.
/// T follows that existing owner's same-object, count-only Clone contract (Arc/Rc handles),
/// not a payload copy or user callback. No field guard spans its creator or final retirement.
pub fn create_typed_sparse_array<P: Read + ?Sized, T: Clone, C, U, AR>(
    parcel: &mut P,
    creator: Option<&C>,
) -> Result<Option<crate::native_sparse_array::SparseArray<T>>>
where
    C: Creator<P, Value = U, Array = AR, Error = CallbackFailure> + ?Sized,
    U: Into<Option<T>>,
{
    let count = parcel.read_int();
    if count < 0 {
        return Ok(None);
    }
    let mut values = crate::native_sparse_array::SparseArray::try_with_capacity(count)?;
    for _ in 0..count {
        let key = parcel.read_int();
        let value = read_typed_object(parcel, creator)?;
        let retired = values.append_nullable(key, value)?;
        drop(retired);
    }
    Ok(Some(values))
}

/// Original writeTypedArrayMap with nullable UTF16 keys. The map is the same live owner;
/// each key write (including this Parcel's helper callback) finishes before valueAt.
pub fn write_typed_array_map<V: native_array_map_sdk::MapData>(
    parcel: &mut Parcel<'_>,
    source: Option<&crate::native_array_map_sdk_owner::original::ArrayMap<Utf16String, V>>,
    flags: i32,
    write: &impl Fn(&V, &mut Parcel<'_>, i32) -> Result<()>,
) -> Result<()> {
    let count = source.map(|source| source.size()).unwrap_or(-1);
    parcel.write_int(count)?;
    if let Some(source) = source {
        for index in 0..count {
            let key = source.key_at(index)?;
            parcel.write_string(key.as_ref().map(Utf16String::units))?;
            drop(key);
            let value = source.value_at(index)?;
            write_typed_object(parcel, value.as_ref(), flags, write)?;
        }
    }
    Ok(())
}

/// Original createTypedArrayMap allocates the real map before key/element reads. String
/// reads use the same Parcel helper; append remains in the original compact-map owner.
/// V needs the map's actual data capability only because this operation stores it there.
pub fn create_typed_array_map<'p, V, C, U, AR>(
    parcel: &mut Parcel<'p>,
    creator: Option<&C>,
) -> Result<Option<crate::native_array_map_sdk_owner::original::ArrayMap<Utf16String, V>>>
where
    V: native_array_map_sdk::MapData,
    C: Creator<Parcel<'p>, Value = U, Array = AR, Error = CallbackFailure> + ?Sized,
    U: Into<Option<V>>,
{
    let count = parcel.read_int();
    if count < 0 {
        return Ok(None);
    }
    let values = crate::native_array_map_sdk_owner::original::ArrayMap::new_with_capacity(count)?;
    for _ in 0..count {
        let key = parcel.read_string()?.map(|units| {
            native_core_oj::native_java_lang_string::value::into_sdk(std::sync::Arc::new(units))
        });
        let value = read_typed_object(parcel, creator)?;
        values.append(key.as_ref(), value.as_ref())?;
    }
    Ok(Some(values))
}
