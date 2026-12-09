// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.hardware.display.DeviceProductInfo values, without Java class/Parcel internals.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_device_product_info;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::native_parcel_owner::value::{self,OriginalValue,ParcelableCreatorMatch};
use std::sync::Arc;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManufactureDate { pub week: Option<i32>, pub year: Option<i32> }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceProductInfo {
    pub name: Option<Vec<u16>>,
    pub manufacturer_pnp_id: Option<Vec<u16>>,
    pub product_id: Option<Vec<u16>>,
    pub model_year: Option<i32>,
    pub manufacture_date: Option<ManufactureDate>,
    pub connection_to_sink_type: i32,
}
const DATE_CLASS:&str="android.hardware.display.DeviceProductInfo$ManufactureDate";
fn date_creator(name:&[u16])->ParcelableCreatorMatch<ManufactureDate>{
    if name.iter().copied().eq(DATE_CLASS.encode_utf16()){
        ParcelableCreatorMatch::Creator(ManufactureDate::read_original_fields)
    }else{ParcelableCreatorMatch::Unimplemented}
}
fn read_value(parcel:&BorrowedParcel<'_>)->Result<OriginalValue<ManufactureDate>,CallbackFailure>{
    value::read_original_value(parcel,date_creator,|date|date.to_string().to_utf16_vec())
}
fn cast_failure(value:&OriginalValue<ManufactureDate>,required:&str)->CallbackFailure{
    // These are the actual decoded primitive/CREATOR class facts. The ART
    // cast's message does not choose a decoder or infer Throwable membership.
    let actual=value.class_name(DATE_CLASS).expect("null casts are handled before this error");
    native_throwable_sdk::class_cast_message(Some(
        &format!("{actual} cannot be cast to {required}").to_utf16_vec()))
}
fn read_string_value(parcel:&BorrowedParcel<'_>)->Result<Option<Vec<u16>>,CallbackFailure>{
    match read_value(parcel)?{
        OriginalValue::Null=>Ok(None),OriginalValue::String(value)=>Ok(Some(value)),
        actual=>Err(cast_failure(&actual,"java.lang.String")),
    }
}
fn read_integer_value(parcel:&BorrowedParcel<'_>)->Result<Option<i32>,CallbackFailure>{
    match read_value(parcel)?{
        OriginalValue::Null=>Ok(None),OriginalValue::Integer(value)=>Ok(Some(value)),
        actual=>Err(cast_failure(&actual,"java.lang.Integer")),
    }
}
impl DeviceProductInfo {
    /// Original private Parcel constructor. No public ctor null validation,
    /// outer presence or classname is inserted before these six fields.
    pub fn read_original_from_parcel(parcel:&BorrowedParcel<'_>)->Result<Arc<Self>,CallbackFailure>{
        let name=proxy::read_string16_original(parcel)?;
        let manufacturer_pnp_id=proxy::read_string16_original(parcel)?;
        let product_id=read_string_value(parcel)?;
        let model_year=read_integer_value(parcel)?;
        let manufacture_date=match read_value(parcel)?{
            OriginalValue::Null=>None,OriginalValue::Parcelable(date)=>Some(date),
            actual=>return Err(cast_failure(&actual,DATE_CLASS)),
        };
        let connection_to_sink_type=proxy::read_int(parcel);
        Ok(Arc::new(Self{name,manufacturer_pnp_id,product_id,model_year,
            manufacture_date,connection_to_sink_type}))
    }
    /// Original body only. writeValue uses its own flags=0 for the nested date;
    /// the DisplayInfo outer writeParcelable envelope belongs to that caller.
    pub fn write_original_to_parcel(&self,parcel:&mut BorrowedParcel<'_>,_flags:i32)
        ->Result<(),CallbackFailure>{
        proxy::write_string16(parcel,self.name.as_deref()).map_err(status_to_callback_failure)?;
        proxy::write_string16(parcel,self.manufacturer_pnp_id.as_deref()).map_err(status_to_callback_failure)?;
        value::write_string_value(parcel,self.product_id.as_deref())?;
        value::write_integer_value(parcel,self.model_year)?;
        value::write_typed_parcelable_value(parcel,self.manufacture_date.as_ref(),DATE_CLASS,
            ManufactureDate::write_original_fields)?;
        proxy::write_int(parcel,self.connection_to_sink_type).map_err(status_to_callback_failure)
    }
}
impl ManufactureDate {
    fn read_original_fields(parcel:&BorrowedParcel<'_>)->Result<Self,CallbackFailure>{
        let week=read_integer_value(parcel)?;let year=read_integer_value(parcel)?;
        Ok(Self{week,year})
    }
    fn write_original_fields(&self,parcel:&mut BorrowedParcel<'_>)->Result<(),CallbackFailure>{
        value::write_integer_value(parcel,self.week)?;
        value::write_integer_value(parcel,self.year)
    }
}
fn nullable<T: std::fmt::Display>(value: &Option<T>) -> String {
    value.as_ref().map_or_else(|| "null".to_owned(), ToString::to_string)
}
impl std::fmt::Display for ManufactureDate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ManufactureDate{{week={}, year={}}}", nullable(&self.week), nullable(&self.year))
    }
}
impl std::fmt::Display for DeviceProductInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = |s: &Option<Vec<u16>>| s.as_ref().map_or_else(|| "null".to_owned(), |s| String::from_utf16_lossy(s));
        write!(f, "DeviceProductInfo{{name={}, manufacturerPnpId={}, productId={}, modelYear={}, manufactureDate={}, connectionToSinkType={}}}",
            text(&self.name), text(&self.manufacturer_pnp_id), text(&self.product_id),
            nullable(&self.model_year), nullable(&self.manufacture_date), self.connection_to_sink_type)
    }
}
