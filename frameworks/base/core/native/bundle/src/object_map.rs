// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Bundle.java
//   Copyright (C) 2007 The Android Open Source Project

//! Original ArrayMap's admitted Parcelable/null entries, retaining actual class-owner values.
use super::parcelable_reference::Parcelable;
#[cfg(native_framework_libcore)]
use crate::native_array_map;
use native_bundle_object_abi::ParcelResult;
use binder::{binder_impl::BorrowedParcel, StatusCode};
use std::sync::Arc;

#[cfg(native_framework_libcore)]
pub(crate) type ResidentIntent = Arc<std::sync::Mutex<crate::native_intent_sdk_owner::Utf16Intent>>;

#[cfg(native_framework_libcore)]
pub(crate) enum ParcelableArrayItem {
    Intent(ResidentIntent),
    Other(Parcelable),
}

#[derive(Clone)]
pub(crate) enum Value {
    Null, Integer(i32), IntArray(Arc<Vec<i32>>), Short(i16), Byte(i8), Character(u16), String(Option<Vec<u16>>), Long(i64), Float(f32),
    Double(f64), Boolean(bool), Parcelable(Arc<Parcelable>),
    #[cfg(native_framework_libcore)]
    Intent(ResidentIntent),
    #[cfg(native_framework_libcore)]
    ParcelableArray(Arc<[Option<ParcelableArrayItem>]>),
    #[cfg(native_framework_libcore)]
    CharSequence(crate::native_spannable::TextRef),
    Binder(binder::SpIBinder),
    ParcelableList(Arc<Vec<Option<Arc<Parcelable>>>>),
    StringList(Arc<Vec<Option<Vec<u16>>>>),
    Bundle(super::BundleReference),
    #[cfg(target_os = "android")]
    SparseSavedStates(super::SparseSavedStates),
    Lazy(Arc<LazyValue>),
}
/// Original Parcel.LazyValue supplier identity is shared by shallow ArrayMap copies.
/// All suppliers from one Parcel use that SAME Parcel monitor. The fields lock
/// is only the volatile/source publication projection, never a CREATOR lock.
pub(crate) struct LazyValue {
    tag: i32,
    fields: std::sync::Mutex<(Option<crate::native_bundle::OriginalLazyValue>, Option<Value>)>,
}
impl LazyValue {
    pub(crate) fn new(source: crate::native_bundle::OriginalLazyValue) -> Arc<Self> {
        Arc::new(Self { tag: source.tag(),
            fields: std::sync::Mutex::new((Some(source), None)) })
    }
    pub(crate) fn tag(&self) -> i32 { self.tag }
    // The same actual source, including for a non-owning shallow Bundle copy.
    // The getter keeps this loan through map/count/recycle, CF and release RETURN.
    #[cfg(target_os = "android")]
    pub(crate) fn source_loan(&self) -> Option<crate::native_bundle::OriginalLazyValue> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0.clone()
    }
    #[cfg(target_os = "android")]
    pub(crate) fn resolve(&self, create: impl FnOnce(&BorrowedParcel<'_>)
        -> Result<Value, native_handler_runtime::CallbackFailure>)
        -> Result<Value, native_handler_runtime::CallbackFailure> {
        let source = self.snapshot().0;
        if let Some(source) = source {
            let guard = source.enter();
            // Another apply may have completed while this thread waited for
            // the SAME source, including a different value's CREATOR.
            if self.snapshot().0.is_some() {
                let value = guard.apply(|parcel| {
                    let value = create(parcel)?;
                    // Java assigns mObject BEFORE the finally restores cursor.
                    // If restore itself fails, the source remains nonnull and
                    // the assigned object stays retained for the next attempt.
                    let previous = {
                        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        std::mem::replace(&mut fields.1, Some(value.clone()))
                    };
                    drop(previous);
                    Ok(value)
                })?;
                // Only successful finally permits original mSource=null, still
                // under source. Source publication therefore exposes mObject.
                let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0.take();
                drop(retired);
                return Ok(value);
            }
        }
        Ok(self.snapshot().1.expect("published original object after source-null"))
    }
    fn snapshot(&self) -> (Option<crate::native_bundle::OriginalLazyValue>, Option<Value>) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub(crate) fn has_file_descriptors(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let source = self.snapshot().0;
        if let Some(source) = source {
            let guard = source.enter();
            if self.snapshot().0.is_some() { return guard.has_file_descriptors(); }
        }
        // Original object query is outside the source monitor once resolved.
        value_has_file_descriptors(self.snapshot().1.expect("published original object"))
    }
    fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), native_handler_runtime::CallbackFailure> {
        let source = self.snapshot().0;
        if let Some(source) = source {
            let guard = source.enter();
            if self.snapshot().0.is_some() { return guard.write_value(parcel); }
        }
        write_value(parcel, &self.snapshot().1.expect("published original object"))
    }
}
/// Original Parcel.getValueType for SparseArray.DELETED: it is an ordinary
/// non-Parcelable, non-Serializable Object. Both hasFileDescriptors and writeValue
/// call getValueType, which throws BEFORE a value type tag can be written.
#[cfg(target_os = "android")]
pub(crate) fn deleted_sparse_value_failure() -> native_handler_runtime::CallbackFailure {
    let text=match crate::native_sparse_array::deleted_object_to_string(){Ok(text)=>text,Err(error)=>return error};
    let prefix="Parcel: unknown type for value ";
    let mut message=Vec::new();
    if message.try_reserve_exact(prefix.len()+text.len()).is_err(){return native_throwable_sdk::out_of_memory_failure();}
    message.extend(prefix.encode_utf16());message.extend(text);
    native_throwable_sdk::illegal_argument_message(Some(&message))
}
pub(crate) fn value_has_file_descriptors(value: Value)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    match value {
        Value::Bundle(bundle) => bundle.has_file_descriptors(),
        Value::Lazy(value) => value.has_file_descriptors(),
        #[cfg(native_framework_libcore)]
        Value::Intent(intent) => intent_has_file_descriptors(&intent),
        #[cfg(native_framework_libcore)]
        Value::ParcelableArray(items) => {
            for item in items.iter().flatten() {
                let has_fds = match item {
                    ParcelableArrayItem::Intent(intent) => intent_has_file_descriptors(intent)?,
                    ParcelableArrayItem::Other(value) => {
                        let reference = value.as_reference();
                        unsafe { ((*reference.operations).describe_contents)(reference.object) & 1 != 0 }
                    },
                };
                if has_fds { return Ok(true); }
            }
            Ok(false)
        },
        #[cfg(target_os = "android")]
        Value::SparseSavedStates(array) => {
            let count = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner).api_size();
            for index in 0..count {
                let slot = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .value_at_compacted(index)?;
                let state=match slot{crate::native_sparse_array::SparseValue::Null=>None,
                    crate::native_sparse_array::SparseValue::Value(state)=>Some(state),
                    crate::native_sparse_array::SparseValue::Deleted=>return Err(deleted_sparse_value_failure())};
                if let Some(state) = state {
                    let state = state.rooted()?;
                    if state.object().describe_contents()? & 1 != 0 { return Ok(true); }
                }
            }
            Ok(false)
        },
        Value::Parcelable(_) => Err(native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "existing arbitrary Parcelable describeContents projection is not paired"))),
        Value::ParcelableList(values) => {
            for value in values.iter().flatten() {
                let reference = value.as_borrowed();
                if unsafe { ((*reference.operations).describe_contents)(reference.object) } & 1 != 0 {
                    return Ok(true);
                }
            }
            Ok(false)
        },
        _ => Ok(false),
    }
}

#[cfg(native_framework_libcore)]
fn intent_has_file_descriptors(intent: &ResidentIntent)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    let extras = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extras.clone();
    extras.as_ref().map_or(Ok(false), super::BundleReference::has_file_descriptors)
}

impl Value {
    pub(crate) fn class_name(&self) -> Result<&str, native_handler_runtime::CallbackFailure> {
        Ok(match self {
            Self::Null => "null", Self::Integer(_) => "java.lang.Integer", Self::IntArray(_) => "[I",
            Self::Short(_) => "java.lang.Short", Self::Byte(_) => "java.lang.Byte",
            Self::Character(_) => "java.lang.Character",
            Self::String(_) => "java.lang.String", Self::Long(_) => "java.lang.Long",
            Self::Float(_) => "java.lang.Float", Self::Double(_) => "java.lang.Double",
            Self::Boolean(_) => "java.lang.Boolean", Self::Parcelable(value) => value.class_name(),
            #[cfg(native_framework_libcore)]
            Self::Intent(_) => "android.content.Intent",
            #[cfg(native_framework_libcore)]
            Self::ParcelableArray(_) => "[Landroid.os.Parcelable;",
            #[cfg(native_framework_libcore)]
            Self::CharSequence(value) if value.text().as_any().is::<crate::native_spannable::PlainText>() => "java.lang.String",
            #[cfg(native_framework_libcore)]
            Self::CharSequence(_) => "java.lang.CharSequence",
            Self::Binder(_) => "android.os.IBinder",
            Self::ParcelableList(_) | Self::StringList(_) => "java.util.ArrayList",
            Self::Bundle(_) => "android.os.Bundle",
            #[cfg(target_os = "android")]
            Self::SparseSavedStates(_) => "android.util.SparseArray",
            Self::Lazy(value) if value.tag() == 12 => "android.util.SparseArray",
            Self::Lazy(value) if value.tag() == 11 => "java.util.ArrayList",
            Self::Lazy(value) if value.tag() == 16 => "[Landroid.os.Parcelable;",
            Self::Lazy(_) => return Err(native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "Bundle unresolved Parcelable actual CREATOR/type-warning"))),
        })
    }
}

#[derive(Default)]
pub(crate) struct Map(Vec<(Option<Vec<u16>>, Value)>,Option<native_array_map::ImmutableEmptyMap>);
// This Clone is BaseBundle's original new ArrayMap(source), not another alias
// of ArrayMap.EMPTY. Empty's copy is a new MUTABLE map, as in the Java ctor.
impl Clone for Map{fn clone(&self)->Self{Self(self.0.clone(),None)}}
pub(crate) enum CapacityFailure{
    Allocation,
    Immutable(native_array_map::ImmutableGrowth),
}
impl CapacityFailure{
    pub(crate) fn into_callback_failure(self)->native_handler_runtime::CallbackFailure{match self{
        Self::Allocation=>native_throwable_sdk::out_of_memory_failure(),
        Self::Immutable(failure)=>native_throwable_sdk::unsupported_operation_message(Some(failure.message())),
    }}
}
pub(crate) struct PutFailure{
    failure:native_array_map::ImmutableGrowth,
    // Incoming references retire OUTSIDE Bundle's short native storage loan.
    _key:Option<Vec<u16>>,_value:Value,
}
impl PutFailure{
    pub(crate) fn into_callback_failure(self)->native_handler_runtime::CallbackFailure{
        native_throwable_sdk::unsupported_operation_message(Some(self.failure.message()))
    }
}
fn hash(key: Option<&[u16]>) -> i32 {
    key.map_or(0, |key| key.iter().fold(0_i32,
        |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit))))
}
impl Map {
    #[cfg(native_framework_libcore)]
    pub(crate) fn visit_intents(&self, mut visit: impl FnMut(&ResidentIntent)) {
        for (_, value) in &self.0 {
            match value {
                Value::Intent(intent) => visit(intent),
                Value::ParcelableArray(items) => for item in items.iter().flatten() {
                    if let ParcelableArrayItem::Intent(intent) = item { visit(intent); }
                },
                _ => {},
            }
        }
    }

    pub(crate) fn immutable_empty()->Self{Self(Vec::new(),Some(native_array_map::immutable_empty()))}
    pub(crate) fn clear(&mut self) -> Vec<(Option<Vec<u16>>, Value)> {
        std::mem::take(&mut self.0)
    }
    pub(crate) fn ensure_capacity(&mut self, count: usize) -> Result<(),CapacityFailure> {
        if let Some(empty)=&self.1{empty.ensure_capacity(count).map_err(CapacityFailure::Immutable)?;}
        self.0.try_reserve_exact(count.saturating_sub(self.0.len())).map_err(|_|CapacityFailure::Allocation)
    }
    pub(crate) fn append(&mut self, key: Option<Vec<u16>>, value: Value)
        -> Result<(), (AppendError, Option<Vec<u16>>, Value)> {
        let index = self.0.len();
        let current_hash = hash(key.as_deref());
        if index >= self.0.capacity() { return Err((AppendError::Full, key, value)); }
        if index > 0 {
            let last_hash = hash(self.0[index - 1].0.as_deref());
            if last_hash > current_hash {
                return Err((AppendError::OutOfOrder { hash: current_hash, last_hash, index }, key, value));
            }
        }
        // Sorted readArrayMap uses append, deliberately retaining duplicates
        // until the final validate. Ordinary putInt still calls put below.
        self.0.push((key, value));
        Ok(())
    }
    pub(crate) fn duplicate_key(&self) -> Option<Option<Vec<u16>>> {
        if self.0.len() <= 1 { return None; }
        let mut base_hash = hash(self.0[0].0.as_deref());
        let mut base = 0;
        for index in 1..self.0.len() {
            let current_hash = hash(self.0[index].0.as_deref());
            if current_hash != base_hash { base_hash = current_hash; base = index; continue; }
            for previous in (base..index).rev() {
                if self.0[index].0 == self.0[previous].0 { return Some(self.0[index].0.clone()); }
            }
        }
        None
    }
    pub(crate) fn len(&self) -> usize { self.1.as_ref().map_or_else(||self.0.len(),|empty|empty.len()) }
    pub(crate) fn entry(&self, index: usize)
        -> Result<(Option<Vec<u16>>, Value), StatusCode> {
        self.0.get(index).cloned().ok_or(StatusCode::BAD_INDEX)
    }
    pub(crate) fn get(&self, key: Option<&[u16]>) -> Option<Value> {
        self.0.iter().find(|entry| entry.0.as_deref() == key)
            .map(|entry| entry.1.clone())
    }
    pub(crate) fn remove(&mut self, key: Option<&[u16]>) -> Option<Value> {
        let index = self.0.iter().position(|entry| entry.0.as_deref() == key)?;
        Some(self.0.remove(index).1)
    }
    #[cfg(target_os = "android")]
    pub(crate) fn index_of(&self, key: Option<&[u16]>) -> Option<usize> {
        self.0.iter().position(|entry| entry.0.as_deref() == key)
    }
    #[cfg(target_os = "android")]
    pub(crate) fn replace_at(&mut self, index: usize, value: Value)
        -> Result<Value, native_handler_runtime::CallbackFailure> {
        self.0.get_mut(index).map(|entry| std::mem::replace(&mut entry.1, value))
            .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index as i32))
    }
    // Return the replaced reference so its last release happens outside the field mutex.
    pub(crate) fn put(&mut self, key: Option<Vec<u16>>, value: Value)
        -> Result<Option<Value>,PutFailure> {
        if let Some(empty)=&self.1{return Err(PutFailure{failure:empty.reject_growth(),_key:key,_value:value});}
        if let Some(entry) = self.0.iter_mut().find(|entry| entry.0 == key) {
            return Ok(Some(std::mem::replace(&mut entry.1, value)));
        }
        let key_hash = hash(key.as_deref());
        let at = self.0.iter().position(|entry| hash(entry.0.as_deref()) > key_hash)
            .unwrap_or(self.0.len());
        self.0.insert(at, (key, value));
        Ok(None)
    }
    pub(crate) fn write(parcel: &mut BorrowedParcel<'_>, count: usize,
        mut entry: impl FnMut(usize) -> Result<(Option<Vec<u16>>, Value), StatusCode>) -> ParcelResult {
        let result = (|| -> Result<(), native_handler_runtime::CallbackFailure> {
            if count == 0 { return write_scalar(parcel, &0_i32); }
            let length_position = parcel.get_data_position();
            write_scalar(parcel, &-1_i32)?;
            write_scalar(parcel, &0x4c44_4e42_i32)?;
            let start = parcel.get_data_position();
            write_scalar(parcel, &(i32::try_from(count).map_err(|_| status_failure(StatusCode::BAD_VALUE))?))?;
            for index in 0..count {
                let (key, value) = entry(index).map_err(status_failure)?;
                native_binder_death::proxy::write_string16(parcel, key.as_deref())
                    .map_err(native_binder_death::failure::status_to_callback_failure)?;
                write_value(parcel, &value)?;
            }
            let end = parcel.get_data_position();
            unsafe { parcel.set_data_position(length_position).map_err(status_failure)?; }
            write_scalar(parcel, &(end - start))?;
            unsafe { parcel.set_data_position(end).map_err(status_failure)?; }
            Ok(())
        })();
        match result {
            Ok(()) => ParcelResult { status: 0, failure: std::ptr::null_mut() },
            Err(failure) => ParcelResult { status: StatusCode::UNKNOWN_ERROR as i32,
                failure: failure.into_owned_handle() },
        }
    }
}

pub(crate) enum AppendError { Full, OutOfOrder { hash: i32, last_hash: i32, index: usize } }

pub(crate) fn status_failure(status: StatusCode) -> native_handler_runtime::CallbackFailure {
    native_binder_death::failure::status_to_callback_failure(binder::Status::from(status))
}
// Parcel.writeList's raw status channel is independent from a class-owner Parcelable throw.
// Both standalone Content list transport and this Bundle's writeValue use the same body.
pub(crate) fn write_parcelable_list_body(parcel: &mut BorrowedParcel<'_>,
    values: &[Option<Arc<Parcelable>>]) -> ParcelResult {
    fn failed(status: StatusCode) -> ParcelResult {
        ParcelResult { status: status as i32, failure: std::ptr::null_mut() }
    }
    let result = (|| -> Result<(), ParcelResult> {
        let count = i32::try_from(values.len()).map_err(|_| failed(StatusCode::BAD_VALUE))?;
        parcel.write(&count).map_err(failed)?;
        for value in values {
            let Some(value) = value else { parcel.write(&-1_i32).map_err(failed)?; continue; };
            parcel.write(&4_i32).map_err(failed)?;
            let position = parcel.get_data_position();
            parcel.write(&-1_i32).map_err(failed)?;
            let start = parcel.get_data_position();
            parcel.write(&Some(value.class_name().to_owned())).map_err(failed)?;
            let result = value.write(parcel, 0);
            if result.status != 0 || !result.failure.is_null() { return Err(result); }
            let end = parcel.get_data_position();
            unsafe { parcel.set_data_position(position).map_err(failed)?; }
            parcel.write(&(end - start)).map_err(failed)?;
            unsafe { parcel.set_data_position(end).map_err(failed)?; }
        }
        Ok(())
    })();
    result.err().unwrap_or_else(ParcelResult::success)
}
fn write_scalar<T: binder::binder_impl::Serialize + ?Sized>(parcel: &mut BorrowedParcel<'_>, value: &T)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    parcel.write(value).map_err(|status| native_binder_death::failure::status_to_callback_failure(
        native_binder_death::proxy::parcel_write_failure(status as i32)))
}
fn write_length_prefixed_value(
    parcel: &mut BorrowedParcel<'_>,
    tag: i32,
    write_body: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<(), native_handler_runtime::CallbackFailure>,
) -> Result<(), native_handler_runtime::CallbackFailure> {
    write_scalar(parcel, &tag)?;
    let length_position = parcel.get_data_position();
    write_scalar(parcel, &-1_i32)?;
    let start = parcel.get_data_position();
    write_body(parcel)?;
    let end = parcel.get_data_position();
    unsafe { parcel.set_data_position(length_position).map_err(status_failure)?; }
    write_scalar(parcel, &(end - start))?;
    unsafe { parcel.set_data_position(end).map_err(status_failure)?; }
    Ok(())
}

fn write_parcelable(parcel: &mut BorrowedParcel<'_>, value: &Parcelable)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    write_scalar(parcel, &Some(value.class_name().to_owned()))?;
    let result = value.write(parcel, 0);
    if !result.failure.is_null() {
        return Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(result.failure) });
    }
    binder::binder_impl::status_result(result.status).map_err(status_failure)
}

#[cfg(native_framework_libcore)]
fn write_intent(parcel: &mut BorrowedParcel<'_>, value: &ResidentIntent)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    let snapshot = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    write_scalar(parcel, &Some("android.content.Intent".to_owned()))?;
    crate::native_intent_sdk_owner::write_original_intent(&snapshot, parcel)
}

/// The actual Parcel.writeValue used by BOTH Bundle serialization and dumpStats.
/// No Bundle/header subtraction or estimated byte size is involved.
pub(crate) fn write_value(parcel: &mut BorrowedParcel<'_>, value: &Value)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    match value {
        Value::Null => write_scalar(parcel, &-1_i32),
        Value::Integer(value) => { write_scalar(parcel, &1_i32)?; write_scalar(parcel, value) },
        Value::IntArray(values) => {
            write_scalar(parcel, &18_i32)?;
            native_binder_death::proxy::write_int_array(parcel, Some(values.as_slice()))
        },
        Value::Short(value) => { write_scalar(parcel, &5_i32)?; write_scalar(parcel, &i32::from(*value)) },
        Value::Byte(value) => { write_scalar(parcel, &20_i32)?; write_scalar(parcel, &i32::from(*value)) },
        Value::Character(value) => { write_scalar(parcel, &29_i32)?; write_scalar(parcel, &i32::from(*value)) },
        Value::String(value) => {
            write_scalar(parcel, &0_i32)?;
            native_binder_death::proxy::write_string16(parcel, value.as_deref())
                .map_err(native_binder_death::failure::status_to_callback_failure)
        },
        Value::Long(value) => { write_scalar(parcel, &6_i32)?; write_scalar(parcel, value) },
        Value::Float(value) => { write_scalar(parcel, &7_i32)?; write_scalar(parcel, value) },
        Value::Double(value) => { write_scalar(parcel, &8_i32)?; write_scalar(parcel, value) },
        Value::Boolean(value) => { write_scalar(parcel, &9_i32)?; write_scalar(parcel, &i32::from(*value)) },
        Value::Binder(value) => { write_scalar(parcel, &15_i32)?; write_scalar(parcel, value) },
        Value::Bundle(value) => { write_scalar(parcel, &3_i32)?; value.write_to_parcel(parcel, 0) },
        Value::Lazy(value) => value.write(parcel),
        Value::Parcelable(value) => write_length_prefixed_value(parcel, 4, |parcel| write_parcelable(parcel, value)),
        #[cfg(native_framework_libcore)]
        Value::Intent(value) => write_length_prefixed_value(parcel, 4, |parcel| write_intent(parcel, value)),
        #[cfg(native_framework_libcore)]
        Value::ParcelableArray(items) => write_length_prefixed_value(parcel, 16, |parcel| {
            let count = i32::try_from(items.len()).map_err(|_| status_failure(StatusCode::BAD_VALUE))?;
            write_scalar(parcel, &count)?;
            for item in items.iter() {
                match item {
                    None => write_scalar(parcel, &-1_i32)?,
                    Some(ParcelableArrayItem::Intent(intent)) => write_intent(parcel, intent)?,
                    Some(ParcelableArrayItem::Other(value)) => write_parcelable(parcel, value)?,
                }
            }
            Ok(())
        }),
        #[cfg(native_framework_libcore)]
        Value::CharSequence(text) => {
            if text.text().as_any().is::<crate::native_spannable::PlainText>() {
                write_scalar(parcel, &0_i32)?;
                let units = text.text().string_value()?;
                native_binder_death::proxy::write_string16(parcel, Some(units.as_slice()))
                    .map_err(native_binder_death::failure::status_to_callback_failure)
            } else {
                write_scalar(parcel, &10_i32)?;
                crate::native_text_utils::parcel::write_char_sequence(Some(text), parcel, 0)
            }
        },
        Value::ParcelableList(values) => {
            write_scalar(parcel, &11_i32)?;
            let length_position = parcel.get_data_position();
            write_scalar(parcel, &-1_i32)?;
            let start = parcel.get_data_position();
            let result = write_parcelable_list_body(parcel, values);
            if !result.failure.is_null() { return Err(unsafe {
                native_handler_runtime::CallbackFailure::from_owned_handle(result.failure) }); }
            binder::binder_impl::status_result(result.status).map_err(status_failure)?;
            let end = parcel.get_data_position();
            unsafe { parcel.set_data_position(length_position).map_err(status_failure)?; }
            write_scalar(parcel, &(end - start))?;
            unsafe { parcel.set_data_position(end).map_err(status_failure)?; }
            Ok(())
        },
        Value::StringList(values) => {
            write_scalar(parcel, &11_i32)?;
            let length_position = parcel.get_data_position();
            write_scalar(parcel, &-1_i32)?;
            let start = parcel.get_data_position();
            write_scalar(parcel, &(values.len() as i32))?;
            for value in values.iter() {
                match value {
                    None => write_scalar(parcel, &-1_i32)?,
                    Some(value) => {
                        write_scalar(parcel, &0_i32)?;
                        native_binder_death::proxy::write_string16(parcel, Some(value))
                            .map_err(native_binder_death::failure::status_to_callback_failure)?;
                    }
                }
            }
            let end = parcel.get_data_position();
            unsafe { parcel.set_data_position(length_position).map_err(status_failure)?; }
            write_scalar(parcel, &(end - start))?;
            unsafe { parcel.set_data_position(end).map_err(status_failure)?; }
            Ok(())
        },
        #[cfg(target_os = "android")]
        Value::SparseSavedStates(value) => {
            write_scalar(parcel, &12_i32)?;
            let length_position = parcel.get_data_position();
            write_scalar(parcel, &-1_i32)?;
            let start = parcel.get_data_position();
            let count = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).api_size();
            write_scalar(parcel, &count)?;
            for index in 0..count {
                let key = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .key_at_compacted(index)?;
                write_scalar(parcel, &key)?;
                // Original writeSparseArray writes the key before evaluating valueAt.
                let state=value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .value_at_compacted(index)?;
                match state {
                    crate::native_sparse_array::SparseValue::Deleted=>return Err(deleted_sparse_value_failure()),
                    crate::native_sparse_array::SparseValue::Null => write_scalar(parcel, &-1_i32)?,
                    crate::native_sparse_array::SparseValue::Value(state) => {
                        write_scalar(parcel, &4_i32)?;
                        let value_length = parcel.get_data_position();
                        write_scalar(parcel, &-1_i32)?;
                        let value_start = parcel.get_data_position();
                        let state = state.rooted()?;
                        unsafe { crate::native_abs_saved_state::write_typed(Some(&state), Some(parcel), 0)?; }
                        let end = parcel.get_data_position();
                        unsafe { parcel.set_data_position(value_length).map_err(status_failure)?; }
                        write_scalar(parcel, &(end - value_start))?;
                        unsafe { parcel.set_data_position(end).map_err(status_failure)?; }
                    },
                }
            }
            let end = parcel.get_data_position();
            unsafe { parcel.set_data_position(length_position).map_err(status_failure)?; }
            write_scalar(parcel, &(end - start))?;
            unsafe { parcel.set_data_position(end).map_err(status_failure)?; }
            Ok(())
        },
    }
}
