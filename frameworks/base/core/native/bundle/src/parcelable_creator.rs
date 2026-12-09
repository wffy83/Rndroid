// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Bundle.java
//   Copyright (C) 2007 The Android Open Source Project

//! Original deprecated Bundle.getParcelable on the same lazy ArrayMap value.
//! The actual reader supplies finite declaring CREATOR facts, never an expected
//! class masquerading as proof of the class name read from the Parcel.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{BundleReference,Contents,Parcelable,Value};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
type Result<T>=std::result::Result<T,CallbackFailure>;

/// Finite original Parcel.readParcelable(null) declaration lookup. Implementors
/// decode their own known classes and reject an unimplemented wire declaration;
/// no cast is authorized solely by the class-name spelling.
pub type Creator=fn(&[u16],&BorrowedParcel<'_>)->Result<Parcelable>;
/// The declaring object's real toString, invoked only by the original length
/// mismatch WTF diagnostic after a successful CREATOR. It may itself throw.
pub type ObjectText=fn(&Parcelable)->Result<Arc<Vec<u16>>>;

/// Parcel.readArrayList for the Content carrier's Parcelable elements. Resolve
/// their actual declaring names with the receiving framework caller's creators.
/// A successful result holds the same list owner used for locally delivered Bundles.
pub fn read_parcelable_list(input: &BorrowedParcel<'_>, creator: Creator, text: ObjectText)
    -> Result<Option<native_bundle_object_client::ParcelableList>> {
    let count = input.read::<i32>().map_err(super::object_map::status_failure)?;
    if count < 0 {
        return Ok(None);
    }
    let available = input.get_data_size().saturating_sub(input.get_data_position());
    if count > available / 4 {
        return Err(super::object_map::status_failure(binder::StatusCode::NOT_ENOUGH_DATA));
    }
    let mut values = super::ParcelableList::new();
    values.try_reserve_exact(count as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count {
        match read_value(input, creator, text)? {
            Value::Null => values.push(None),
            Value::Parcelable(value) => values.push(Some(value)),
            _ => unreachable!("Parcelable list reader returned another Value kind"),
        }
    }
    let owner = Arc::new(values);
    // The wrapper acquires its own lease before this function releases the local Arc.
    Ok(Some(unsafe { native_bundle_object_client::ParcelableList::from_borrowed(
        Arc::as_ptr(&owner).cast()) }))
}

fn read_value(input:&BorrowedParcel<'_>,creator:Creator,text:ObjectText)->Result<Value>{
    let tag=proxy::read_int(input);
    if tag==-1{return Ok(Value::Null);}
    if tag!=4{return Err(CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,"Bundle lazy non-Parcelable value reader is not paired")));}
    let length=proxy::read_int(input);let start=input.get_data_position();
    let value=match proxy::read_string16_original(input)?{
        None=>Value::Null,
        Some(name)=>Value::Parcelable(Arc::new(creator(&name,input)?)),
    };
    // Parcel.readValue reads the object first; the length is an AFTER-read
    // diagnostic, never a seek/preflight bound or an early rejection.
    let actual=input.get_data_position().wrapping_sub(start);
    if actual!=length{
        let mut message="Unparcelling of ".to_utf16_vec();
        match &value{Value::Null=>message.extend("null".encode_utf16()),
            Value::Parcelable(value)=>message.extend_from_slice(&text(value)?),_=>unreachable!()}
        message.extend(format!(" of type VAL_PARCELABLE  consumed {actual} bytes, but {length} expected.").encode_utf16());
        crate::native_log_wtf::wtf_stack_units(crate::native_log_wtf::SYSTEM,"Parcel",&message)
            .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
    }
    Ok(value)
}

impl BundleReference{
    /// Same original untyped getter with this caller's real declaring CREATOR
    /// supply. The original Bundle/source monitors and captured map index govern
    /// resolution/commit; neither payload nor supplier state is copied here.
    #[cfg(target_os="android")]
    pub fn get_parcelable_with_creator(&self,name:&str,creator:Creator,text:ObjectText)
        ->Result<Option<Parcelable>>{
        let Some(value) = self.value_with_creator(name, None, |input| read_value(input, creator, text))?
            else { return Ok(None); };
        match value{
            Value::Null|Value::String(None)=>Ok(None),Value::Parcelable(value)=>Ok(Some(value.as_ref().clone())),
            // Bundle itself really implements Parcelable. Until that original
            // declaring object view is issued here, do NOT pretend its cast
            // failed and turn an unavailable view into typeWarning/default null.
            Value::Bundle(_)=>Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Bundle same-object Parcelable view for nested-Bundle payload is not paired"))),
            other=>{crate::native_bundle::reference_type_warning(Some(name),other.class_name()?,
                "Parcelable","android.os.Parcelable")?;Ok(None)},
        }
    }

    #[cfg(target_os="android")]
    pub(super) fn value_with_creator(&self, name: &str, tag: Option<i32>,
        decode: impl FnOnce(&BorrowedParcel<'_>) -> Result<Value>) -> Result<Option<Value>> {
        self.unparcel()?;
        let units=name.to_utf16_vec();
        let selected={let contents=self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let map=match &*contents{Contents::Map(map)|Contents::Parcelled(_,Some(map))=>map,
                _=>return Err(native_throwable_sdk::null_pointer_failure())};
            map.index_of(Some(&units)).map(|index|map.entry(index).map(|(_,value)|(index,value)))
                .transpose().map_err(|_|native_throwable_sdk::array_index_out_of_bounds(0))?
        };
        let Some((index,mut value))=selected else{return Ok(None);};
        if matches!(&value,Value::Lazy(_)){
            let _monitor=self.0.monitor.enter();
            // Re-read the SAME captured index after entering Bundle's original
            // monitor. A reentrant creator may mutate the map; do not relookup key.
            value=self.creator_entry(index)?.1;
            if let Value::Lazy(lazy)=&value{
                if tag.is_some_and(|expected| expected != lazy.tag()) { return Ok(Some(value)); }
                let _parcel=lazy.source_loan();
                let result=lazy.resolve(decode);
                let resolved=match result{
                    Ok(resolved)=>resolved,
                    Err(failure) if crate::native_bundle::is_bad_parcelable(&failure)&&crate::native_bundle::should_defuse()=>{
                        let key=self.creator_entry(index)?.0;
                        let mut message="Failed to parse item ".to_utf16_vec();
                        message.extend(key.unwrap_or_else(||"null".to_utf16_vec()));
                        message.extend(", returning null.".encode_utf16());
                        let readout=native_throwable_sdk::borrowed_readout(&failure).ok_or_else(||failure.clone())?;
                        unsafe{crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN,5,
                            &"Bundle".to_utf16_vec(),&message,readout)}
                            .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                        // Original catch returns without setValueAt, decrement,
                        // or source-null publication. Preserve failed supplier.
                        return Ok(None);
                    },
                    Err(failure)=>return Err(failure),
                };
                self.commit_lazy_value(index,resolved.clone())?;
                value=resolved;
            }
        }
        Ok(Some(value))
    }
    #[cfg(target_os="android")]
    fn creator_entry(&self,index:usize)->Result<(Option<Vec<u16>>,Value)>{
        let contents=self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*contents{
            Contents::Map(map)|Contents::Parcelled(_,Some(map))=>map.entry(index)
                .map_err(|_|native_throwable_sdk::array_index_out_of_bounds(index as i32)),
            _=>Err(native_throwable_sdk::null_pointer_failure()),
        }
    }
}

/// A chooser that already opened its Bundle can still have an unresolved array supplier.
#[cfg(native_framework_libcore)]
pub(super) fn read_intent_parcelable_array(parcel: &BorrowedParcel<'_>) -> Result<Value> {
    use super::object_map::status_failure;
    let _: i32 = parcel.read().map_err(status_failure)?; // VAL_PARCELABLEARRAY
    let expected: i32 = parcel.read().map_err(status_failure)?;
    let start = parcel.get_data_position();
    let count: i32 = parcel.read().map_err(status_failure)?;
    let value = if count < 0 {
        Value::Null
    } else {
        let available = parcel.get_data_size().saturating_sub(parcel.get_data_position());
        if count > available / 4 { return Err(status_failure(binder::StatusCode::NOT_ENOUGH_DATA)); }
        let mut items = Vec::new();
        items.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for _ in 0..count { items.push(read_chooser_parcelable(parcel)?); }
        Value::ParcelableArray(items.into())
    };
    let actual = parcel.get_data_position().wrapping_sub(start);
    if actual != expected {
        BundleReference::parcel_length_warning(&value.class_name()?.to_utf16_vec(), "VAL_PARCELABLEARRAY", actual, expected)?;
    }
    Ok(value)
}

#[cfg(native_framework_libcore)]
pub(super) fn read_intent_parcelable(parcel: &BorrowedParcel<'_>) -> Result<Value> {
    use super::{object_map::status_failure, ParcelableArrayItem};
    let _: i32 = parcel.read().map_err(status_failure)?; // VAL_PARCELABLE
    let expected: i32 = parcel.read().map_err(status_failure)?;
    let start = parcel.get_data_position();
    let value = match read_chooser_parcelable(parcel)? {
        None => Value::Null,
        Some(ParcelableArrayItem::Intent(intent)) => Value::Intent(intent),
        Some(ParcelableArrayItem::Other(value)) => Value::Parcelable(Arc::new(value)),
    };
    let actual = parcel.get_data_position().wrapping_sub(start);
    if actual != expected {
        BundleReference::parcel_length_warning(&value.class_name()?.to_utf16_vec(), "VAL_PARCELABLE", actual, expected)?;
    }
    Ok(value)
}

#[cfg(native_framework_libcore)]
fn read_chooser_parcelable(parcel: &BorrowedParcel<'_>) -> Result<Option<super::ParcelableArrayItem>> {
    use binder::Parcelable as _;
    use super::{object_map::status_failure, ParcelableArrayItem};
    use crate::native_view::declaration_name;
    let Some(name) = proxy::read_string16_original(parcel)? else { return Ok(None); };
    if name == declaration_name!("android.content.Intent") {
        let mut transport = crate::native_intent::ParcelledIntent::default();
        transport.read_from_parcel(parcel).map_err(status_failure)?;
        let intent = crate::native_intent_sdk_owner::copy_delivered_value(&transport)?;
        return Ok(Some(ParcelableArrayItem::Intent(Arc::new(std::sync::Mutex::new(intent)))));
    }
    if name == declaration_name!("android.net.Uri$StringUri") || name == declaration_name!("android.net.Uri$OpaqueUri")
        || name == declaration_name!("android.net.Uri$HierarchicalUri") {
        let uri = crate::native_uri::Uri::read_from_parcel(parcel)
            .map_err(crate::native_binder_death::failure::status_to_callback_failure)?;
        return Ok(uri.map(|uri| ParcelableArrayItem::Other(unsafe {
            Parcelable::from_owned(crate::native_uri::parcelable_reference(Arc::new(uri)))
        })));
    }
    Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("Parcelable array CREATOR for {}", String::from_utf16_lossy(&name)))))
}
