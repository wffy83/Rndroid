// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable PackageManager.Property value and ordered Parcelable.
#![deny(missing_docs)]
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// The five original manifest/Parcel property types, including nullable String.
#[derive(Debug)]
pub enum PropertyValue {
    /// TYPE_BOOLEAN.
    Boolean(bool),
    /// TYPE_FLOAT, retaining the raw IEEE-754 value.
    Float(f32),
    /// TYPE_INTEGER.
    Integer(i32),
    /// TYPE_RESOURCE.
    Resource(i32),
    /// TYPE_STRING; a null value does not mean an absent Property.
    String(Option<Vec<u16>>),
}

impl crate::native_parceled_list_slice::ParcelableElement for Property {
    fn class_name() -> &'static str { "android.content.pm.PackageManager$Property" }
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> { Property::write_to_parcel(self, parcel, flags) }
    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, CallbackFailure> {
        Property::read_from_parcel(parcel)
    }
}
/// Original queryProperty return slice, retaining these same Property objects.
pub fn write_list_to_parcel(properties: Vec<Arc<Property>>, parcel: &mut BorrowedParcel<'_>, flags: i32)
    -> Result<(), CallbackFailure> {
    crate::native_parceled_list_slice::ParceledListSlice::new(properties).write_to_parcel(parcel, flags)
}
/// Original Property list CREATOR with inline and retriever chunks.
pub fn read_list_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Vec<Arc<Property>>, CallbackFailure> {
    crate::native_parceled_list_slice::read_list_from_parcel(parcel)
}
impl PropertyValue {
    fn type_id(&self) -> i32 {
        match self { Self::Boolean(_) => 1, Self::Float(_) => 2,
            Self::Integer(_) => 3, Self::Resource(_) => 4, Self::String(_) => 5 }
    }
}
/// One actual Property object. Local queries clone its Arc, not its fields.
#[derive(Debug)]
pub struct Property {
    name: Vec<u16>,
    package_name: Vec<u16>,
    class_name: Option<Vec<u16>>,
    value: PropertyValue,
}
fn original<T>(result: binder::Result<T>) -> Result<T, CallbackFailure> {
    result.map_err(native_binder_failure_sdk::status_to_callback_failure)
}
impl Property {
    /// Issues a public SDK capability for this same immutable Property allocation.
    pub fn sdk_reference(self: &Arc<Self>) -> native_package_manager_property_sdk::PropertyReference {
        use native_package_manager_property_sdk::PropertyReference;
        use std::ffi::c_void;
        // API: M:android.content.pm.PackageManager#getProperty(String,String)
        unsafe extern "C" fn retain(object: *const c_void) {
            Arc::increment_strong_count(object.cast::<Property>());
        }
        // API: M:android.content.pm.PackageManager#getProperty(String,String)
        unsafe extern "C" fn release(object: *const c_void) {
            drop(Arc::from_raw(object.cast::<Property>()));
        }
        // API: M:android.content.pm.PackageManager.Property#isBoolean()
        unsafe extern "C" fn is_boolean(object: *const c_void) -> bool {
            (*object.cast::<Property>()).type_id() == 1
        }
        // API: M:android.content.pm.PackageManager.Property#getBoolean()
        unsafe extern "C" fn get_boolean(object: *const c_void) -> bool {
            (*object.cast::<Property>()).boolean()
        }
        PropertyReference { object: unsafe { native_application_abi::Reference::from_raw_parts(
            Arc::into_raw(self.clone()).cast(), retain, release ) }, is_boolean, get_boolean }
    }
    /// Parsed-package constructor with already nonnull typed names. This creates the
    /// original immutable object once; collection registration retains its Arc.
    pub fn from_declaration(name: Vec<u16>, value: PropertyValue,
        package_name: Vec<u16>, class_name: Option<Vec<u16>>) -> Self {
        Self { name, package_name, class_name, value }
    }
    /// Original value constructor checks name before packageName; className and
    /// a String value remain nullable. The value enum admits only valid types.
    pub fn new(name: Option<Vec<u16>>, value: PropertyValue,
        package_name: Option<Vec<u16>>, class_name: Option<Vec<u16>>)
        -> Result<Self, CallbackFailure> {
        let name = name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package_name = package_name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Self { name, package_name, class_name, value })
    }
    /// Same immutable declaration name.
    pub fn name(&self) -> &[u16] { &self.name }
    /// Same declaring package, not resolved on read.
    pub fn package_name(&self) -> &[u16] { &self.package_name }
    /// Null for application properties.
    pub fn class_name(&self) -> Option<&[u16]> { self.class_name.as_deref() }
    /// Original type value (1 through 5).
    pub fn type_id(&self) -> i32 { self.value.type_id() }
    /// A present non-Boolean Property reads false, not an absent-value error.
    pub fn boolean(&self) -> bool { matches!(self.value, PropertyValue::Boolean(true)) }
    /// A present non-Float Property reads 0.0.
    pub fn float(&self) -> f32 {
        match &self.value { PropertyValue::Float(value) => *value, _ => 0.0 }
    }
    /// A resource Property does not expose its resource ID through getInteger.
    pub fn integer(&self) -> i32 {
        match &self.value { PropertyValue::Integer(value) => *value, _ => 0 }
    }
    /// An integer Property does not expose its value through getResourceId.
    pub fn resource_id(&self) -> i32 {
        match &self.value { PropertyValue::Resource(value) => *value, _ => 0 }
    }
    /// Non-String and nullable String properties both return null.
    pub fn string(&self) -> Option<&[u16]> {
        match &self.value { PropertyValue::String(value) => value.as_deref(), _ => None }
    }
    /// Original name/type/package/class/value write order; no lossy text conversion.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, _flags: i32)
        -> Result<(), CallbackFailure> {
        original(proxy::write_string16(parcel, Some(&self.name)))?;
        original(proxy::write_int(parcel, self.type_id()))?;
        original(proxy::write_string16(parcel, Some(&self.package_name)))?;
        original(proxy::write_string16(parcel, self.class_name.as_deref()))?;
        match &self.value {
            PropertyValue::Boolean(value) => original(proxy::write_int(parcel, i32::from(*value))),
            PropertyValue::Float(value) => original(proxy::write_float(parcel, *value)),
            PropertyValue::Integer(value) | PropertyValue::Resource(value) =>
                original(proxy::write_int(parcel, *value)),
            PropertyValue::String(value) => original(proxy::write_string16(parcel, value.as_deref())),
        }
    }
    /// Original CREATOR reads all four header fields first. An unknown type returns
    /// null without reading a value or validating the nullable name/package fields.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>)
        -> Result<Option<Self>, CallbackFailure> {
        let name = proxy::read_string16(parcel);
        let kind = proxy::read_int(parcel);
        let package = proxy::read_string16(parcel);
        let class = proxy::read_string16(parcel);
        let value = match kind {
            1 => PropertyValue::Boolean(proxy::read_int(parcel) != 0),
            2 => PropertyValue::Float(proxy::read_float(parcel)),
            3 => PropertyValue::Integer(proxy::read_int(parcel)),
            4 => PropertyValue::Resource(proxy::read_int(parcel)),
            5 => PropertyValue::String(proxy::read_string16(parcel)),
            _ => return Ok(None),
        };
        Self::new(name, value, package, class).map(Some)
    }
}
