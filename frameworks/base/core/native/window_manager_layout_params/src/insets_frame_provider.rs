// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InsetsFrameProvider.java
// Copyright (C) 2022 The Android Open Source Project

//! Original InsetsFrameProvider state retained by LayoutParams.providedInsets.
//! This is the same view-class owner, not a WMS provider or a second source registry.
//! System bars construct these descriptions; WMS supplies the actual source
//! provider and computes frames from these same per-rotation attributes.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_rect::Rect;
use std::sync::{Arc, Mutex};
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use super::parcel::original;

/// Original immutable InsetsFrameProvider.InsetsSizeOverride object. Java does
/// not override equals: array equality compares the identities of these objects.
pub struct InsetsSizeOverride {
    /// Original final window type.
    pub window_type: i32,
    /// Original nullable immutable Insets value.
    pub insets_size: Option<[i32; 4]>,
}

/// Same nullable typed-array allocation and nullable elements as providedInsets.
/// Cloning LayoutParams preserves this array, not just the provider values.
pub type InsetsFrameProviders = Arc<Mutex<Vec<Option<Arc<InsetsFrameProvider>>>>>;

#[derive(Clone)]
struct Fields {
    source: i32,
    flags: i32,
    insets_size: Option<[i32; 4]>,
    insets_size_overrides: Option<Arc<Mutex<Vec<Option<Arc<InsetsSizeOverride>>>>>>,
    arbitrary_rectangle: Option<Arc<Mutex<Rect>>>,
    minimal_insets_size_in_display_cutout_safe: Option<[i32; 4]>,
}

/// One original provider allocation. Its final encoded ID is not reconstructed
/// from a Native pointer, a WindowState token or a different owner identity.
pub struct InsetsFrameProvider {
    id: i32,
    fields: Mutex<Fields>,
}

impl InsetsFrameProvider {
    /// Original constructor for the actual Binder owners used by SystemUI.
    /// The hash comes from the same Binder allocation, including its local peer;
    /// no provider registry, token substitution or address-based ID is created.
    pub fn new(owner: Option<&binder::SpIBinder>, index: i32, kind: i32)
        -> Result<Arc<Self>, CallbackFailure> {
        let id = crate::native_insets_source::create_id(index, kind, ||
            owner.map_or(0, native_binder_death::object_identity_hash_code))?;
        Ok(Arc::new(Self { id, fields: Mutex::new(Fields {
            source: 2, flags: 0, insets_size: None, insets_size_overrides: None,
            arbitrary_rectangle: None, minimal_insets_size_in_display_cutout_safe: None,
        }) }))
    }
    /// Original getSource, including unrecognized integer values.
    pub fn source(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source
    }
    /// Original setSource on this same mutable description.
    pub fn set_source(&self, source: i32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source = source;
    }
    /// Original getFlags.
    pub fn flags(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags
    }
    /// Original setFlags changes only bits selected by mask.
    pub fn set_flags(&self, flags: i32, mask: i32) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.flags = (fields.flags & !mask) | (flags & mask);
    }
    /// Original nullable immutable Insets size.
    pub fn insets_size(&self) -> Option<[i32; 4]> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insets_size
    }
    /// Original setInsetsSize; null leaves the full source frame in use.
    pub fn set_insets_size(&self, size: Option<[i32; 4]>) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insets_size = size;
    }
    /// Setter copies the Rect; getter returns the same mutable field object.
    pub fn set_arbitrary_rectangle(&self, rectangle: Rect) {
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .arbitrary_rectangle.replace(Arc::new(Mutex::new(rectangle)));
        drop(retired);
    }
    /// Original getArbitraryRectangle returns its actual nullable mutable Rect.
    pub fn arbitrary_rectangle(&self) -> Option<Arc<Mutex<Rect>>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).arbitrary_rectangle.clone()
    }
    /// Original setInsetsSizeOverrides retains this same nullable mutable array.
    pub fn set_insets_size_overrides(&self,
        overrides: Option<Arc<Mutex<Vec<Option<Arc<InsetsSizeOverride>>>>>>) {
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).insets_size_overrides, overrides);
        drop(retired);
    }
    /// Original nullable minimum size within the display cutout safe region.
    pub fn minimal_insets_size_in_display_cutout_safe(&self) -> Option<[i32; 4]> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .minimal_insets_size_in_display_cutout_safe
    }
    /// Original setter for the immutable cutout-safe minimum Insets value.
    pub fn set_minimal_insets_size_in_display_cutout_safe(&self, size: Option<[i32; 4]>) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .minimal_insets_size_in_display_cutout_safe = size;
    }
    /// Original getId.
    pub fn id(&self) -> i32 { self.id }
    /// Original idEquals; it compares the encoded owner/index/type identity only.
    pub fn id_equals(&self, other: &Self) -> bool { self.id == other.id }
    /// Original getInsetsSizeOverrides returns the same nullable mutable array.
    pub fn insets_size_overrides(&self)
        -> Option<Arc<Mutex<Vec<Option<Arc<InsetsSizeOverride>>>>>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insets_size_overrides.clone()
    }
    /// Original getType uses the low five ID bits, including Java's shift mask.
    pub fn source_type(&self) -> i32 { crate::native_insets_source::get_type(self.id) }

    /// Original class equality used by LayoutParams.copyFrom.
    pub fn equals(&self, other: &Self) -> bool {
        if std::ptr::eq(self, other) { return true; }
        if self.id != other.id { return false; }
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let other = other.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if fields.source != other.source || fields.flags != other.flags
            || fields.insets_size != other.insets_size { return false; }
        let overrides = fields.insets_size_overrides.as_ref().map(|values|
            values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
        let other_overrides = other.insets_size_overrides.as_ref().map(|values|
            values.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone());
        let equal_overrides = match (&overrides, &other_overrides) {
            (None, None) => true,
            (Some(values), Some(other)) => values.len() == other.len()
                && values.iter().zip(other).all(|(value, other)| match (value, other) {
                    (None, None) => true,
                    (Some(value), Some(other)) => Arc::ptr_eq(value, other),
                    _ => false,
                }),
            _ => false,
        };
        if !equal_overrides { return false; }
        let rectangle = fields.arbitrary_rectangle.as_ref().map(|rectangle|
            *rectangle.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        let other_rectangle = other.arbitrary_rectangle.as_ref().map(|rectangle|
            *rectangle.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        rectangle == other_rectangle && fields.minimal_insets_size_in_display_cutout_safe
            == other.minimal_insets_size_in_display_cutout_safe
    }
}

/// Original Arrays.equals on the nullable providedInsets arrays. Their field
/// borrow ends before reading a provider's independently mutable fields.
pub fn providers_equal(first: &Option<InsetsFrameProviders>, second: &Option<InsetsFrameProviders>) -> bool {
    match (first, second) {
        (None, None) => true,
        (Some(first), Some(second)) if Arc::ptr_eq(first, second) => true,
        (Some(first), Some(second)) => {
            let first = first.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let second = second.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            first.len() == second.len() && first.iter().zip(&second).all(|(first, second)| {
                match (first, second) {
                    (None, None) => true,
                    (Some(first), Some(second)) => first.equals(second),
                    _ => false,
                }
            })
        }
        _ => false,
    }
}

fn read_insets(parcel: &BorrowedParcel<'_>) -> Option<[i32; 4]> {
    if proxy::read_int(parcel) == 0 { None } else {
        Some([proxy::read_int(parcel), proxy::read_int(parcel), proxy::read_int(parcel), proxy::read_int(parcel)])
    }
}
fn write_insets(parcel: &mut BorrowedParcel<'_>, value: Option<[i32; 4]>) -> Result<(), CallbackFailure> {
    original(proxy::write_int(parcel, i32::from(value.is_some())))?;
    if let Some(value) = value { for value in value { original(proxy::write_int(parcel, value))?; } }
    Ok(())
}
impl InsetsFrameProvider {
    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let id = proxy::read_int(parcel);
        let source = proxy::read_int(parcel);
        let flags = proxy::read_int(parcel);
        let insets_size = read_insets(parcel);
        let count = proxy::read_int(parcel);
        let insets_size_overrides = if count < 0 { None } else {
            let mut values = Vec::new();
            values.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            for _ in 0..count {
                values.push(if proxy::read_int(parcel) == 0 { None } else {
                    Some(Arc::new(InsetsSizeOverride {
                        window_type: proxy::read_int(parcel), insets_size: read_insets(parcel),
                    }))
                });
            }
            Some(Arc::new(Mutex::new(values)))
        };
        let arbitrary_rectangle = if proxy::read_int(parcel) == 0 { None } else {
            Some(Arc::new(Mutex::new(Rect { left: proxy::read_int(parcel), top: proxy::read_int(parcel),
                right: proxy::read_int(parcel), bottom: proxy::read_int(parcel) })))
        };
        let minimal_insets_size_in_display_cutout_safe = read_insets(parcel);
        Ok(Arc::new(Self { id, fields: Mutex::new(Fields { source, flags, insets_size,
            insets_size_overrides, arbitrary_rectangle, minimal_insets_size_in_display_cutout_safe }) }))
    }
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, _flags: i32) -> Result<(), CallbackFailure> {
        original(proxy::write_int(parcel, self.id))?;
        let source = self.fields.lock().unwrap().source;
        original(proxy::write_int(parcel, source))?;
        let flags = self.fields.lock().unwrap().flags;
        original(proxy::write_int(parcel, flags))?;
        let size = self.fields.lock().unwrap().insets_size;
        write_insets(parcel, size)?;
        let overrides = self.fields.lock().unwrap().insets_size_overrides.clone();
        let count = overrides.as_ref().map_or(-1, |values| values.lock().unwrap().len() as i32);
        original(proxy::write_int(parcel, count))?;
        if let Some(values) = overrides {
            for index in 0..count as usize {
                let value = values.lock().unwrap()[index].clone();
                original(proxy::write_int(parcel, i32::from(value.is_some())))?;
                if let Some(value) = value {
                    original(proxy::write_int(parcel, value.window_type))?;
                    write_insets(parcel, value.insets_size)?;
                }
            }
        }
        let rectangle = self.fields.lock().unwrap().arbitrary_rectangle.clone();
        original(proxy::write_int(parcel, i32::from(rectangle.is_some())))?;
        if let Some(rectangle) = rectangle {
            let rectangle = *rectangle.lock().unwrap();
            for value in [rectangle.left, rectangle.top, rectangle.right, rectangle.bottom] {
                original(proxy::write_int(parcel, value))?;
            }
        }
        let size = self.fields.lock().unwrap().minimal_insets_size_in_display_cutout_safe;
        write_insets(parcel, size)
    }
}
pub(super) fn read_array(parcel: &BorrowedParcel<'_>) -> Result<Option<InsetsFrameProviders>, CallbackFailure> {
    let count = proxy::read_int(parcel);
    if count < 0 { return Ok(None); }
    let mut values = Vec::new();
    values.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count {
        values.push(if proxy::read_int(parcel) == 0 { None } else { Some(InsetsFrameProvider::read_from_parcel(parcel)?) });
    }
    Ok(Some(Arc::new(Mutex::new(values))))
}
pub(super) fn write_array(parcel: &mut BorrowedParcel<'_>, values: Option<&InsetsFrameProviders>, flags: i32)
    -> Result<(), CallbackFailure> {
    let values = values.map(|values| values.lock().unwrap().clone());
    original(proxy::write_int(parcel, values.as_ref().map_or(-1, |values| values.len() as i32)))?;
    if let Some(values) = values {
        for value in values {
            original(proxy::write_int(parcel, i32::from(value.is_some())))?;
            if let Some(value) = value { value.write_to_parcel(parcel, flags)?; }
        }
    }
    Ok(())
}

fn insets_text(value:Option<[i32;4]>)->String{
    match value{None=>"null".to_owned(),Some([left,top,right,bottom])=>{
        // This owner's existing immutable Insets representation is four
        // scalars; use that same original Insets formatter, not Rust Debug
        // or a newly allocated Android Insets object/identity.
        crate::native_graphics_insets::Insets{left,top,right,bottom}.to_string()
    }}
}
impl InsetsSizeOverride {
    /// Original InsetsSizeOverride.toString, retaining its actual type/Insets.
    pub fn diagnostic_text(&self)->String{
        format!("TypedInsetsSize: {{windowType={}, insetsSize={}}}",
            crate::native_view_debug::window_type_to_string(self.window_type),insets_text(self.insets_size))
    }
}
impl InsetsFrameProvider {
    /// Original provider.toString; null arrays/elements and same mutable Rect
    /// references stay distinct, without holding storage across child calls.
    pub fn diagnostic_text(&self)->Vec<u16>{
        let mut text=format!("InsetsFrameProvider: {{id=#{:x}, index={}, type={}",self.id,
            crate::native_insets_source::get_index(self.id),crate::native_window_insets::types_to_string(self.source_type()));
        let source=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source;
        text.push_str(", source=");text.push_str(match source{0=>"DISPLAY",1=>"CONTAINER_BOUNDS",2=>"FRAME",3=>"ARBITRARY_RECTANGLE",_=>"UNDEFINED"});
        let flags=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags;
        text.push_str(&format!(", flags=[{}]",crate::native_insets_source::flags_to_string(flags)));
        let size=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insets_size;
        if size.is_some(){text.push_str(&format!(", insetsSize={}",insets_text(size)));}
        let overrides=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insets_size_overrides.clone();
        if let Some(overrides)=overrides{
            text.push_str(", insetsSizeOverrides=[");
            let count=overrides.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in 0..count{
                if index!=0{text.push_str(", ");}
                let value=overrides.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index].clone();
                text.push_str(&value.map_or_else(||"null".to_owned(),|value|value.diagnostic_text()));
            }
            text.push(']');
        }
        let rectangle=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).arbitrary_rectangle.clone();
        if let Some(rectangle)=rectangle{
            let rectangle=*rectangle.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            text.push_str(&format!(", mArbitraryRectangle={}",rectangle.to_short_string_native()));
        }
        let min=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).minimal_insets_size_in_display_cutout_safe;
        if min.is_some(){text.push_str(&format!(", mMinimalInsetsSizeInDisplayCutoutSafe={}",insets_text(min)));}
        text.push('}');text.to_utf16_vec()
    }
}
