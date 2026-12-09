// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Icon.java
// Copyright (C) 2015 The Android Open Source Project

//! Original Icon and its Bitmap and resource payloads.

#[cfg(not(native_framework_libcore))]
extern crate self as native_icon_owner;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{Context, Reference};
use crate::native_bitmap::Bitmap;
use crate::native_byte_array_storage::ByteArray;
use native_handler_runtime::CallbackFailure;
use crate::native_color_state_list::ColorStateList;
use crate::native_graphics_paint::BlendMode;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use std::{ffi::c_void, sync::{Arc, Mutex}};
mod resources;
pub use resources::ResourceContext;
/// The original Icon, retaining the same Bitmap, byte array, resource specification or URI.
///
/// Holding table:
/// * specification / owned immutable UTF-16 package or URI / original mString1 / allocation drop.
/// * resources / original resource-kind mObj1 / last successful assignment or Icon drop.
/// * data / original fixed byte[] member / aliases observe the stored payload / Icon drop.
/// * tint / original nullable ColorStateList reference / original mTintList /
///   replacement or drop. No state lives in the SDK facade.
pub struct Icon {
    kind: i32,
    resource_id: i32,
    specification: Option<Vec<u16>>,
    resources: std::sync::Mutex<Option<native_system_resources_client::Resources>>,
    tint: Option<Arc<ColorStateList>>,
    blend_mode: Option<BlendMode>,
    bitmap: Option<Mutex<BitmapPayload>>,
    data: Option<DataPayload>,
}

struct DataPayload { bytes: ByteArray, offset: i32, length: i32 }

struct BitmapPayload {
    contents: Option<Arc<Bitmap>>,
    cached_ashmem: bool,
}

impl Icon {
    /// Original String overload; empty and arbitrary UTF-16 packages are legal.
    pub fn create_with_resource(package: Option<&[u16]>, id: i32)
        -> Result<Arc<Self>, CallbackFailure> {
        let package = package.ok_or_else(|| argument("Resource package name must not be null."))?;
        Ok(Arc::new(Self { kind: 2, resource_id: id, specification: Some(package.to_vec()),
            resources: Default::default(), tint: None, blend_mode: Some(BlendMode::SrcIn),
            bitmap: None, data: None }))
    }

    /// Original Icon.createWithBitmap with an immutable copy of mutable input.
    pub fn create_with_bitmap(bitmap: Option<Arc<Bitmap>>) -> Result<Arc<Self>, CallbackFailure> {
        let bitmap = bitmap.ok_or_else(|| argument("Bitmap must not be null."))?;
        let contents = if bitmap.is_mutable() { bitmap.copy(bitmap.config()?, false)? }
            else { Some(bitmap) };
        Ok(Arc::new(Self { kind: 1, resource_id: 0, specification: None, resources: Default::default(),
            tint: None, blend_mode: Some(BlendMode::SrcIn), bitmap: Some(Mutex::new(BitmapPayload {
                contents, cached_ashmem: false,
            })), data: None }))
    }

    fn create_with_data(data: Option<ByteArray>, offset: i32, length: i32)
        -> Result<Arc<Self>, CallbackFailure> {
        let data = data.ok_or_else(|| argument("Data must not be null."))?;
        Ok(Arc::new(Self { kind: 3, resource_id: 0, specification: None, resources: Default::default(),
            tint: None, blend_mode: Some(BlendMode::SrcIn), bitmap: None,
            data: Some(DataPayload { bytes: data, offset, length }) }))
    }

    fn create_with_uri(uri: Option<&[u16]>, adaptive: bool) -> Result<Arc<Self>, CallbackFailure> {
        let uri = uri.ok_or_else(|| argument("Uri must not be null."))?;
        Ok(Arc::new(Self { kind: if adaptive { 6 } else { 4 }, resource_id: 0,
            specification: Some(uri.to_vec()), resources: Default::default(), tint: None,
            blend_mode: Some(BlendMode::SrcIn), bitmap: None, data: None }))
    }

    fn uri_string(&self) -> Result<Option<&[u16]>, CallbackFailure> {
        if !matches!(self.kind, 4 | 6) { return Err(self.wrong_type("getUriString")?); }
        Ok(self.specification.as_deref())
    }

    fn data_bitmap(&self) -> Result<Option<Arc<Bitmap>>, CallbackFailure> {
        let data = self.data.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Bitmap::decode_shared_byte_array(&data.bytes, data.offset, data.length)
    }

    /// Original getBitmap, valid for both bitmap payload types.
    pub fn bitmap(&self) -> Result<Option<Arc<Bitmap>>, CallbackFailure> {
        let Some(payload) = self.bitmap.as_ref() else { return Err(self.wrong_type("getBitmap")?); };
        Ok(payload.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contents.clone())
    }

    fn bitmap_for_parcel(&self) -> Result<Arc<Bitmap>, CallbackFailure> {
        let payload = self.bitmap.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bitmap = {
            let original = payload.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let bitmap = original.contents.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if original.cached_ashmem { return Ok(bitmap); }
            bitmap
        };
        let shared = bitmap.as_shared()?;
        let mut current = payload.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let replaced = if current.cached_ashmem { None }
            else {
                current.cached_ashmem = true;
                current.contents.replace(shared)
            };
        let result = current.contents.clone();
        drop(current);
        drop(replaced);
        result.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Original mType field; a facade never guesses this from its constructor.
    pub fn kind(&self) -> i32 { self.kind }

    /// Original resource package, including a null String read directly from Parcel.
    pub fn resource_package(&self) -> Result<Option<&[u16]>, CallbackFailure> {
        if self.kind != 2 { return Err(self.wrong_type("getResPackage")?); }
        Ok(self.specification.as_deref())
    }
    /// Original resource ID after the original resource-kind check.
    pub fn resource_id(&self) -> Result<i32, CallbackFailure> {
        if self.kind != 2 { return Err(self.wrong_type("getResId")?); }
        Ok(self.resource_id)
    }
    /// Same original resource facts. Tint is deliberately not part of sameAs.
    pub fn same_as(&self, other: &Self) -> Result<bool, CallbackFailure> {
        if std::ptr::eq(self, other) { return Ok(true); }
        if self.kind != other.kind { return Ok(false); }
        if self.bitmap.is_some() {
            return Ok(match (self.bitmap()?, other.bitmap()?) {
                (Some(left), Some(right)) => Arc::ptr_eq(&left, &right),
                (None, None) => true,
                _ => false,
            });
        }
        if let Some(data) = self.data.as_ref() {
            return Ok(other.data.as_ref().is_some_and(|other| data.length == other.length
                && data.offset == other.offset && data.bytes.content_equals(&other.bytes)));
        }
        if matches!(self.kind, 4 | 6) {
            let uri = self.uri_string()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            return Ok(other.uri_string()? == Some(uri));
        }
        Ok(self.resource_id()? == other.resource_id()?
            && self.resource_package()? == other.resource_package()?)
    }
    /// Original Icon.toString including tint colours and enum mode name.
    pub fn description(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut text = if self.bitmap.is_some() {
            let bitmap = self.bitmap()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let kind = if self.kind == 1 { "BITMAP" } else { "BITMAP_MASKABLE" };
            format!("Icon(typ={kind} size={}x{}", bitmap.width(), bitmap.height()).to_utf16_vec()
        } else if let Some(data) = self.data.as_ref() {
            let mut text = format!("Icon(typ=DATA len={}", data.length).to_utf16_vec();
            if data.offset != 0 { text.extend(format!(" off={}", data.offset).encode_utf16()); }
            text
        } else if matches!(self.kind, 4 | 6) {
            let mut text = if self.kind == 4 { "Icon(typ=URI uri=" } else { "Icon(typ=URI_MASKABLE uri=" }.to_utf16_vec();
            match self.specification.as_deref() { Some(uri) => text.extend_from_slice(uri),
                None => text.extend("null".encode_utf16()) }
            text
        } else {
            let mut text = "Icon(typ=RESOURCE pkg=".to_utf16_vec();
            match self.specification.as_deref() { Some(package) => text.extend_from_slice(package),
                None => text.extend("null".encode_utf16()) }
            text.extend(format!(" id=0x{:08x}", self.resource_id as u32).encode_utf16());
            text
        };
        if let Some(tint) = &self.tint {
            text.extend(" tint=".encode_utf16());
            let colors = tint.colors().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for (index, color) in colors.iter().enumerate() {
                if index != 0 { text.push('|' as u16); }
                text.extend(format!("0x{color:08x}").encode_utf16());
            }
        }
        if self.blend_mode.map(BlendMode::value) != Some(5) {
            text.extend(" mode=".encode_utf16());
            text.extend(self.blend_mode.map_or("null", BlendMode::name).encode_utf16());
        }
        text.push(')' as u16);
        Ok(text)
    }
    /// Original Icon(Parcel), retaining the original Bitmap, resource or encoded bytes.
    pub fn read_from_parcel(source: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let kind = proxy::read_int(source);
        let (specification, resource_id, bitmap, data) = match kind {
            1 | 5 => (None, 0, Some(Mutex::new(BitmapPayload {
                contents: Some(Bitmap::read_from_parcel(source)?), cached_ashmem: false,
            })), None),
            2 => (proxy::read_string16_original(source)?, proxy::read_int(source), None, None),
            3 => {
                let length = proxy::read_int(source);
                let blob = crate::native_parcel_owner::parcel::read_blob_from(source)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if blob.len() as i64 != i64::from(length) {
                    return Err(native_throwable_sdk::runtime_exception_message(Some(&format!(
                        "internal unparceling error: blob length ({}) != expected length ({length})", blob.len()
                    ).to_utf16_vec())));
                }
                let data = ByteArray::from_vec(blob).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                (None, 0, None, Some(DataPayload { bytes: data, offset: 0, length }))
            }
            4 | 6 => (proxy::read_string16_original(source)?, 0, None, None),
            _ => return Err(native_throwable_sdk::runtime_exception_message(Some(
                &format!("invalid Icon type in parcel: {kind}").to_utf16_vec()))),
        };
        let tint = if proxy::read_int(source) == 1 {
            Some(crate::native_color_state_list::read_fields_from_parcel(Some(source))?)
        } else { None };
        let blend_mode = BlendMode::from_value(proxy::read_int(source));
        Ok(Arc::new(Self { kind, specification, resource_id, tint, blend_mode,
            resources: Default::default(), bitmap, data }))
    }
    /// Original Bitmap or resource body and tint/blend tail on the same Parcel.
    /// A failed write or null unparceled blend mode preserves the committed prefix.
    pub fn write_to_parcel(&self, destination: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        let original = native_binder_failure_sdk::status_to_callback_failure;
        proxy::write_int(destination, self.kind).map_err(original)?;
        if self.bitmap.is_some() {
            self.bitmap_for_parcel()?.write_to_parcel(destination)?;
        } else if let Some(data) = self.data.as_ref() {
            proxy::write_int(destination, data.length).map_err(original)?;
            crate::native_parcel_owner::parcel::write_blob_from_array(destination, &data.bytes, data.offset, data.length)?;
        } else if matches!(self.kind, 4 | 6) {
            proxy::write_string16(destination, self.uri_string()?).map_err(original)?;
        } else {
            proxy::write_string16(destination, self.resource_package()?).map_err(original)?;
            proxy::write_int(destination, self.resource_id()?).map_err(original)?;
        }
        proxy::write_int(destination, i32::from(self.tint.is_some())).map_err(original)?;
        if let Some(tint) = &self.tint {
            crate::native_color_state_list::write_fields_to_parcel(tint, Some(destination), flags)?;
        }
        let mode = self.blend_mode.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        proxy::write_int(destination, mode.value()).map_err(original)
    }
    fn wrong_type(&self, method: &str) -> Result<CallbackFailure, CallbackFailure> {
        let mut text = format!("called {method}() on ").to_utf16_vec();
        text.extend(self.description()?);
        Ok(native_throwable_sdk::illegal_state_message(Some(&text)))
    }
    /// Constructor-issued original reference; retain/release preserve this object.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) }
    }
    /// Resolves a known Icon API reference without guessing a foreign layout.
    pub fn from_reference(reference: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !reference.has_class(REFERENCE_CLASS.identity()) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Reference is not the allocating Icon owner".to_utf16_vec())));
        }
        unsafe { Arc::increment_strong_count(reference.as_ptr().cast::<Self>());
            Ok(Arc::from_raw(reference.as_ptr().cast::<Self>())) }
    }
}

/// Creates the original Icon from a byte-array value passed from the SDK.
/// # Safety
/// A nonnull `bytes` borrows `size` readable bytes. `output` accepts one owned Icon reference.
// API: M:android.graphics.drawable.Icon#createWithData(byte[],int,int)
#[no_mangle]
pub unsafe extern "C" fn native_icon_sdk_create_data(bytes: *const u8, size: usize,
    offset: i32, length: i32, output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let bytes = if bytes.is_null() { None } else {
            if size > i32::MAX as usize { return Err(native_throwable_sdk::out_of_memory_failure()); }
            let mut owned = Vec::new();
            owned.try_reserve_exact(size).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            owned.extend_from_slice(unsafe { std::slice::from_raw_parts(bytes, size) });
            Some(ByteArray::from_vec(owned).map_err(|_| native_throwable_sdk::out_of_memory_failure())?)
        };
        let icon = Icon::create_with_data(bytes, offset, length)?;
        unsafe { output.write(icon.as_reference()); }
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Creates the original URI-kind Icon, deferring opens until Drawable loading.
/// # Safety
/// A nonnull URI borrows `size` UTF-16 units and `output` accepts one owned Icon.
// API: M:android.graphics.drawable.Icon#createWithContentUri(String), M:android.graphics.drawable.Icon#createWithAdaptiveBitmapContentUri(String)
#[no_mangle]
pub unsafe extern "C" fn native_icon_sdk_create_uri(uri: *const u16, size: usize,
    adaptive: bool, output: *mut Reference) -> *mut c_void {
    let uri = if uri.is_null() { None } else { Some(unsafe { std::slice::from_raw_parts(uri, size) }) };
    match Icon::create_with_uri(uri, adaptive) {
        Ok(icon) => { unsafe { output.write(icon.as_reference()); } std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

fn argument(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
// API: M:android.graphics.drawable.Icon#createWithResource(android.content.Context,int)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Icon>());
}
// API: M:android.graphics.drawable.Icon#createWithResource(android.content.Context,int)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Icon>()));
}
/// Original resource Icon; context null is IllegalArgument, not NullPointer.
/// # Safety
/// Context is nullable/live; output is aligned writable for one transferred original reference.
// API: M:android.graphics.drawable.Icon#createWithResource(android.content.Context,int)
#[no_mangle]
pub unsafe extern "C" fn native_icon_sdk_create_resource(
    context: *const Context,
    id: i32,
    output: *mut Reference,
) -> *mut c_void {
    let result: Result<Reference, CallbackFailure> = (|| {
        let context = context.as_ref().ok_or_else(|| argument("Context must not be null."))?;
        // Icon(TYPE_RESOURCE) field initializers precede its mInt1/mString1 assignments.
        let package = context.package_name().to_utf16_vec();
        Ok(Icon::create_with_resource(Some(&package), id)?.as_reference())
    })();
    match result {
        Ok(reference) => {
            output.write(reference);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original Icon.createWithResource(String,int), with null distinct from empty.
/// # Safety
/// package is borrowed UTF-16 when present, output is exclusive writable storage.
// API: M:android.graphics.drawable.Icon#createWithResource(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_icon_sdk_create_resource_package(package: *const u16,
    length: usize, present: bool, id: i32, output: *mut Reference) -> *mut c_void {
    let package = if present {
        Some(if length == 0 { &[][..] } else { std::slice::from_raw_parts(package, length) })
    } else { None };
    match Icon::create_with_resource(package, id) {
        Ok(icon) => { output.write(icon.as_reference()); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original Icon.getType on the same allocating object.
/// # Safety
/// value is an Icon reference and output is aligned writable storage.
// API: M:android.graphics.drawable.Icon#getType()
#[no_mangle]
pub unsafe extern "C" fn native_icon_sdk_type(value: *const Reference, output: *mut i32) -> *mut c_void {
    let result = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(Icon::from_reference);
    match result {
        Ok(icon) => { output.write(icon.kind()); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original Icon.getResId, including its wrong-type failure.
/// # Safety
/// value is an Icon reference and output is aligned writable storage.
// API: M:android.graphics.drawable.Icon#getResId()
#[no_mangle]
pub unsafe extern "C" fn native_icon_sdk_resource_id(value: *const Reference,
    output: *mut i32) -> *mut c_void {
    let result = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(Icon::from_reference).and_then(|icon| icon.resource_id());
    match result {
        Ok(id) => { output.write(id); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original Icon.getResPackage. The callback only borrows immutable field data.
/// # Safety
/// value/output callback remain live and the callback does not retain its text pointer.
// API: M:android.graphics.drawable.Icon#getResPackage()
#[no_mangle]
pub unsafe extern "C" fn native_icon_sdk_resource_package(value: *const Reference,
    present: *mut bool, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void)
    -> *mut c_void {
    let result = (|| {
        let icon = Icon::from_reference(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let package = icon.resource_package()?;
        present.write(package.is_some());
        let Some(package) = package else { return Ok(()); };
        let failure = receive(context, package.as_ptr(), package.len());
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original resource Icon.toString. Strings remain lossless UTF-16.
/// # Safety
/// value/output callback remain live; text is borrowed during receive only.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_icon_sdk_description(value: *const Reference,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void)
    -> *mut c_void {
    let result = (|| {
        let icon = Icon::from_reference(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let text = icon.description()?;
        let failure = receive(context, text.as_ptr(), text.len());
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
