// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable ComponentName allocation across local/remote Binder calls.
use super::ComponentName;
use binder::binder_impl::BorrowedParcel;
use native_application_abi::{Reference, ReferenceClass, SharedReference};
use native_handler_runtime::CallbackFailure;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::{ffi::c_void, sync::Arc};

/// Original lossless ComponentName allocation shared by its public String API
/// and Intent.getComponent, without reparsing or changing object identity.
pub fn utf16_reference(value: Arc<super::Utf16ComponentName>) -> Reference {
    fields_utf16_reference(&value)
}
fn fields_utf16_reference(value: &super::Utf16ComponentName) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value.fields.clone()).cast(),
        retain_utf16, release_utf16, ReferenceClass::COMPONENT_NAME_UTF16) }
}
// API: M:android.content.ComponentName#unflattenFromString(String)
unsafe extern "C" fn retain_utf16(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<super::ComponentNameFields<Vec<u16>>>());
}
// API: M:android.content.ComponentName#unflattenFromString(String)
unsafe extern "C" fn release_utf16(data: *const c_void) {
    drop(Arc::from_raw(
        data.cast::<super::ComponentNameFields<Vec<u16>>>(),
    ));
}

/// Same original immutable object. A remote CREATOR reads and checks its two
/// nullable Parcel strings in original order; it does not normalize spelling.
#[derive(Clone)]
pub struct ComponentReference(SharedReference);
enum Fields<'a> {
    Utf8(&'a super::ComponentNameFields<String>),
    Utf16(&'a super::ComponentNameFields<Vec<u16>>),
}
enum Units<'a> {
    Utf16(std::iter::Copied<std::slice::Iter<'a, u16>>),
    String(std::str::EncodeUtf16<'a>),
}
impl Iterator for Units<'_> {
    type Item = u16;
    fn next(&mut self) -> Option<u16> {
        match self {
            Self::Utf16(value) => value.next(),
            Self::String(value) => value.next(),
        }
    }
}
impl ComponentReference {
    /// Constructor-issued identity of this same retained ComponentName. Value
    /// equality/hash/order remain the original package/class operations.
    pub fn object_token(&self) -> native_handler_runtime::ObjectToken {
        match self.fields() {
            Fields::Utf8(value) => value.object_token,
            Fields::Utf16(value) => value.object_token,
        }
    }
    /// Original package-then-class String.compareTo, borrowing SAME immutable fields.
    pub fn compare_to(&self, other: &Self) -> Result<i32, CallbackFailure> {
        let value = compare_units(self.units(false), other.units(false));
        if value != 0 {
            return Ok(value);
        }
        Ok(compare_units(self.units(true), other.units(true)))
    }
    fn fields(&self) -> Fields<'_> {
        // Both constructors and the erased admission path establish the exact
        // allocation type. The retained reference keeps the fields alive.
        let reference = self.0.as_reference();
        unsafe {
            if reference.has_class(ReferenceClass::COMPONENT_NAME_UTF8) {
                Fields::Utf8(&*reference.as_ptr().cast())
            } else {
                Fields::Utf16(&*reference.as_ptr().cast())
            }
        }
    }
    fn units(&self, class: bool) -> Units<'_> {
        match self.fields() {
            Fields::Utf8(value) => {
                Units::String(
                    if class {
                        &value.class_name
                    } else {
                        &value.package_name
                    }
                    .encode_utf16(),
                )
            }
            Fields::Utf16(value) => {
                Units::Utf16(
                    if class {
                        value.class_utf16()
                    } else {
                        value.package_utf16()
                    }
                    .iter()
                    .copied(),
                )
            }
        }
    }
    /// Original String.hashCode addition, without an APP field projection.
    pub fn hash_code(&self) -> i32 {
        let hash = |value: Units<'_>| {
            value.fold(0i32, |hash, unit| {
                hash.wrapping_mul(31).wrapping_add(i32::from(unit))
            })
        };
        hash(self.units(false)).wrapping_add(hash(self.units(true)))
    }
    /// Original package equality followed, only on success, by class equality.
    pub fn equals(&self, other: &Self) -> bool {
        self.units(false).eq(other.units(false)) && self.units(true).eq(other.units(true))
    }
    /// Java Object.equals accepts either native ComponentName layout.
    pub fn equals_reference(&self, other: Option<&Reference>) -> bool {
        other.and_then(Self::try_from_reference).is_some_and(|other| self.equals(&other))
    }
    /// Retains this same immutable lossless object from its original constructor.
    pub fn from_utf16_component(value: Arc<super::Utf16ComponentName>) -> Self {
        Self::from_utf16_name(&value)
    }
    /// Retain the actual mActivityComponent allocation instead of copying it.
    pub fn from_component(value: Arc<ComponentName>) -> Self {
        Self::from_component_name(&value)
    }
    /// Same immutable original field; field getters create no Arc envelope or
    /// replacement ComponentName allocation before issuing this strong loan.
    pub fn from_component_name(value: &ComponentName) -> Self {
        Self(unsafe { SharedReference::from_owned(Reference::from_class_parts(
            Arc::into_raw(value.fields.clone()).cast(),
            retain_local,
            release_local,
            ReferenceClass::COMPONENT_NAME_UTF8,
        )) })
    }
    /// Same allocating-object loan to the actual callback consumer.
    pub fn as_reference(&self) -> &Reference {
        self.0.as_reference()
    }
    /// Transfers this SAME allocating reference without another retain/envelope.
    pub fn into_reference(self) -> Reference {
        self.0.into_reference()
    }
    /// Retains the same lossless final fields without an outer Arc envelope.
    pub fn from_utf16_name(value: &super::Utf16ComponentName) -> Self {
        Self(unsafe { SharedReference::from_owned(fields_utf16_reference(value)) })
    }
    /// Original Java toString value, formatted from the same immutable fields.
    /// No replacement ComponentName or constructor identity is created here.
    pub fn java_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.formatted(Some("ComponentInfo{"), None, Some("}"))
    }
    /// Original flattenToString over the same fields.
    pub fn flatten_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.formatted(None, None, None)
    }
    /// Original flattenToShortString, applying only the actual package-dot rule.
    pub fn flatten_short_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let package = self.units(false);
        let mut class = self.units(true);
        let mut matching = true;
        let mut count = 0;
        for expected in package {
            if class.next() != Some(expected) {
                matching = false;
                break;
            }
            count += 1;
        }
        let skip = if matching && class.next() == Some(u16::from(b'.')) {
            count
        } else {
            0
        };
        self.formatted(None, Some(skip), None)
    }
    fn formatted(
        &self,
        prefix: Option<&str>,
        skip: Option<usize>,
        suffix: Option<&str>,
    ) -> Result<Vec<u16>, CallbackFailure> {
        let skip = skip.unwrap_or(0);
        let mut output = Vec::new();
        let length = prefix
            .map_or(0, str::len)
            .saturating_add(self.units(false).count())
            .saturating_add(1)
            .saturating_add(self.units(true).count().saturating_sub(skip))
            .saturating_add(suffix.map_or(0, str::len));
        output
            .try_reserve_exact(length)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        if let Some(prefix) = prefix {
            output.extend(prefix.encode_utf16());
        }
        output.extend(self.units(false));
        output.push(u16::from(b'/'));
        output.extend(self.units(true).skip(skip));
        if let Some(suffix) = suffix {
            output.extend(suffix.encode_utf16());
        }
        Ok(output)
    }
    /// Projects the SAME UTF-16 allocating fields, retaining its constructor token.
    /// Other original representations remain explicit native projection boundaries;
    /// they are never cast or copied into a replacement ComponentName.
    pub fn as_utf16_component(&self) -> Result<super::Utf16ComponentName, CallbackFailure> {
        if !self.0.as_reference().has_class(ReferenceClass::COMPONENT_NAME_UTF16) {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "ComponentName has another native text representation",
            )));
        }
        unsafe {
            let data = self.0.as_ptr().cast::<super::ComponentNameFields<Vec<u16>>>();
            Arc::increment_strong_count(data);
            Ok(super::ComponentName {
                fields: Arc::from_raw(data),
            })
        }
    }
    /// Retain a live constructor-issued local or CREATOR object without copying.
    pub fn from_borrowed_reference(value: &Reference) -> Result<Self, CallbackFailure> {
        if value.as_ptr().is_null() {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        Self::try_from_reference(value).ok_or_else(|| native_throwable_sdk::class_cast_message(None))
    }
    fn try_from_reference(value: &Reference) -> Option<Self> {
        if !value.has_class(ReferenceClass::COMPONENT_NAME_UTF8)
            && !value.has_class(ReferenceClass::COMPONENT_NAME_UTF16)
        {
            return None;
        }
        // Both field allocations are immutable and have atomic lifetime operations.
        Some(Self(unsafe { SharedReference::from_owned(value.clone()) }))
    }
    /// Original getPackageName's String value from any original constructor/CREATOR.
    pub fn package_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.text(false)
    }
    /// Original getClassName from that SAME allocation, not another unflatten call.
    pub fn class_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.text(true)
    }
    fn text(&self, class: bool) -> Result<Vec<u16>, CallbackFailure> {
        let text = match (self.fields(), class) {
            (Fields::Utf8(value), true) => value.class_name.to_utf16_vec(),
            (Fields::Utf8(value), false) => value.package_name.to_utf16_vec(),
            (Fields::Utf16(value), true) => value.class_utf16().to_vec(),
            (Fields::Utf16(value), false) => value.package_utf16().to_vec(),
        };
        Ok(text)
    }
    /// Original ComponentName(Parcel): package read/null check, then class read/null check.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let package = native_binder_death::proxy::read_string16(parcel).ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(&"package name is null".to_utf16_vec()))
        })?;
        let class = native_binder_death::proxy::read_string16(parcel).ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(&"class name is null".to_utf16_vec()))
        })?;
        Ok(Self::from_utf16_component(Arc::new(
            super::Utf16ComponentName::from_utf16(package, class),
        )))
    }
    /// Original writeToParcel reads the immutable package then class, without value normalization.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        let (package, class) = match self.fields() {
            Fields::Utf8(value) => (std::borrow::Cow::Owned(value.package_name.to_utf16_vec()),
                std::borrow::Cow::Owned(value.class_name.to_utf16_vec())),
            Fields::Utf16(value) => (std::borrow::Cow::Borrowed(value.package_utf16()),
                std::borrow::Cow::Borrowed(value.class_utf16())),
        };
        native_binder_death::proxy::write_string16(parcel, Some(&package))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        native_binder_death::proxy::write_string16(parcel, Some(&class))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}
fn compare_units(mut left: Units<'_>, mut right: Units<'_>) -> i32 {
    loop {
        match (left.next(), right.next()) {
            (Some(a), Some(b)) if a != b => return i32::from(a) - i32::from(b),
            (Some(_), Some(_)) => {}
            (None, None) => return 0,
            (Some(_), None) => return (left.count() as i32).wrapping_add(1),
            (None, Some(_)) => return (right.count() as i32).wrapping_add(1).wrapping_neg(),
        }
    }
}
// API: M:android.content.ComponentName#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn retain_local(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<super::ComponentNameFields<String>>());
}
// API: M:android.content.ComponentName#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn release_local(data: *const c_void) {
    drop(Arc::from_raw(
        data.cast::<super::ComponentNameFields<String>>(),
    ));
}
