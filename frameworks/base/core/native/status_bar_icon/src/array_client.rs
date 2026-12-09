// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK views of the actual Framework arrays and their elements.
//! Cloning retains each original allocation, including the mutable Rect bounds.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_rect_client::Rect;
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
use std::{ffi::c_void, mem::MaybeUninit};
#[path = "array_abi.rs"] mod abi;

/// Original AppearanceRegion allocation.
#[derive(Clone)]
pub struct AppearanceRegion(SharedReference);
impl AppearanceRegion {
    /// Original constructor, retaining the same mutable bounds and checking null.
    pub fn new(appearance: i32, bounds: Option<&Rect>) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_statusbar_region_new(appearance: i32, bounds: *const Reference, output: *mut Reference) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_statusbar_region_new(appearance, bounds.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
    /// Reads original appearance and retains the same mutable bounds object.
    pub fn fields(&self) -> Result<(i32, Rect), CallbackFailure> {
        extern "C" { fn native_statusbar_region_fields(value: *const Reference, output: *mut abi::RegionFields) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_statusbar_region_fields(self.0.as_reference(), output.as_mut_ptr()) })?;
        let output = unsafe { output.assume_init() };
        Ok((output.appearance, unsafe { Rect::from_owned_reference(output.bounds) }))
    }
}
/// Original LetterboxDetails allocation.
#[derive(Clone)]
pub struct LetterboxDetails(SharedReference);
impl LetterboxDetails {
    /// Original constructor, checking inner then full bounds and retaining aliases.
    pub fn new(inner: Option<&Rect>, full: Option<&Rect>, appearance: i32) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_statusbar_letterbox_new(inner: *const Reference, full: *const Reference,
            appearance: i32, output: *mut Reference) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_statusbar_letterbox_new(inner.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference),
            full.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), appearance, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
    /// Reads appearance and retains the actual inner/full Rects.
    pub fn fields(&self) -> Result<(i32, Rect, Rect), CallbackFailure> {
        extern "C" { fn native_statusbar_letterbox_fields(value: *const Reference, output: *mut abi::LetterboxFields) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_statusbar_letterbox_fields(self.0.as_reference(), output.as_mut_ptr()) })?;
        let output = unsafe { output.assume_init() };
        Ok((output.appearance, unsafe { Rect::from_owned_reference(output.inner) },
            unsafe { Rect::from_owned_reference(output.full) }))
    }
}

macro_rules! array_client {
    ($name:ident, $element:ident, $new:ident, $read:ident, $write:ident, $length:ident, $access:ident) => {
        /// Same original fixed-length array; SDK access never caches its members.
        #[derive(Clone)]
        pub struct $name(SharedReference);
        impl $name {
            /// Original declaring CREATOR.newArray, initially all null elements.
            pub fn new(size: i32) -> Result<Self, CallbackFailure> {
                extern "C" { fn $new(size: i32, output: *mut Reference) -> *mut c_void; }
                let mut output = MaybeUninit::uninit();
                check(unsafe { $new(size, output.as_mut_ptr()) })?;
                Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
            }
            /// Borrows the original array for another Android API argument.
            pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
            /// Original createTypedArray on the caller's same Parcel cursor.
            pub fn from_parcel(source: &BorrowedParcel<'_>) -> Result<Option<Self>, CallbackFailure> {
                extern "C" { fn $read(source: *mut c_void, output: *mut Reference, present: *mut bool) -> *mut c_void; }
                let mut output = MaybeUninit::uninit(); let mut present = false;
                check(unsafe { $read(source.as_native().cast_mut().cast(), output.as_mut_ptr(), &mut present) })?;
                Ok(if present { Some(Self(unsafe { SharedReference::from_owned(output.assume_init()) })) } else { None })
            }
            /// Original nullable writeTypedArray body and caller flags.
            pub fn write_optional_to_parcel(value: Option<&Self>, destination: &mut BorrowedParcel<'_>, flags: i32)
                -> Result<(), CallbackFailure> {
                extern "C" { fn $write(value: *const Reference, destination: *mut c_void, flags: i32) -> *mut c_void; }
                check(unsafe { $write(value.map_or(std::ptr::null(), |value| value.0.as_reference()),
                    destination.as_native_mut().cast(), flags) })
            }
            /// Same allocation's fixed length.
            pub fn len(&self) -> Result<usize, CallbackFailure> {
                extern "C" { fn $length(value: *const Reference, output: *mut usize) -> *mut c_void; }
                let mut output = 0; check(unsafe { $length(self.0.as_reference(), &mut output) })?; Ok(output)
            }
            /// Tests this original array's length.
            pub fn is_empty(&self) -> Result<bool, CallbackFailure> { Ok(self.len()? == 0) }
            /// Retains the current nullable member at this index.
            pub fn get(&self, index: i32) -> Result<Option<$element>, CallbackFailure> {
                extern "C" { fn $access(value: *const Reference, index: i32, write: bool,
                    replacement: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void; }
                let mut output = MaybeUninit::uninit(); let mut present = false;
                check(unsafe { $access(self.0.as_reference(), index, false, std::ptr::null(), output.as_mut_ptr(), &mut present) })?;
                Ok(if present { Some($element(unsafe { SharedReference::from_owned(output.assume_init()) })) } else { None })
            }
            /// Replaces the actual member, preserving aliases of this array.
            pub fn set(&self, index: i32, value: Option<&$element>) -> Result<(), CallbackFailure> {
                extern "C" { fn $access(value: *const Reference, index: i32, write: bool,
                    replacement: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void; }
                check(unsafe { $access(self.0.as_reference(), index, true, value.map_or(std::ptr::null(), |value| value.0.as_reference()),
                    std::ptr::null_mut(), std::ptr::null_mut()) })
            }
            pub(crate) unsafe fn from_owned_reference(value: Reference) -> Self { Self(SharedReference::from_owned(value)) }
            pub(crate) fn reference(&self) -> &Reference { self.0.as_reference() }
        }
    };
}
array_client!(AppearanceRegions, AppearanceRegion, native_statusbar_regions_new, native_statusbar_regions_read,
    native_statusbar_regions_write, native_statusbar_regions_length, native_statusbar_regions_access);
array_client!(Letterboxes, LetterboxDetails, native_statusbar_letterboxes_new, native_statusbar_letterboxes_read,
    native_statusbar_letterboxes_write, native_statusbar_letterboxes_length, native_statusbar_letterboxes_access);

fn check(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
