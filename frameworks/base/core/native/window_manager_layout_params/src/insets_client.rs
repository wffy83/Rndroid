// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SDK references to the same Framework provider descriptions and mutable arrays.
use super::{Reference, CallbackFailure, MaybeUninit, SpIBinder, c_void, check};

/// Original InsetsFrameProvider allocation; clones retain its actual mutable fields.
#[derive(Clone)]
pub struct InsetsFrameProvider(Reference);
impl InsetsFrameProvider {
    /// Original constructor for SystemUI's nullable Binder source owner.
    pub fn new(owner: Option<&SpIBinder>, index: i32, kind: i32) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_insets_frame_provider_sdk_new(owner: *mut c_void, index: i32,
            kind: i32, output: *mut Reference) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_insets_frame_provider_sdk_new(owner.map_or(std::ptr::null_mut(),
            |owner| owner.as_raw().cast()), index, kind, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original getType derived from the immutable source ID.
    pub fn source_type(&self) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_insets_frame_provider_sdk_type(value: *const Reference, output: *mut i32) -> *mut c_void; }
        let mut output = 0;
        check(unsafe { native_insets_frame_provider_sdk_type(&self.0, &mut output) })?; Ok(output)
    }
    /// Original setSource; unrecognized source values remain representable.
    pub fn set_source(&self, source: i32) -> Result<(), CallbackFailure> {
        extern "C" { fn native_insets_frame_provider_sdk_source(value: *const Reference, source: i32) -> *mut c_void; }
        check(unsafe { native_insets_frame_provider_sdk_source(&self.0, source) })
    }
    /// Original masked flag update.
    pub fn set_flags(&self, flags: i32, mask: i32) -> Result<(), CallbackFailure> {
        extern "C" { fn native_insets_frame_provider_sdk_flags(value: *const Reference, flags: i32, mask: i32) -> *mut c_void; }
        check(unsafe { native_insets_frame_provider_sdk_flags(&self.0, flags, mask) })
    }
    /// Original nullable immutable Insets size; null uses the source frame itself.
    pub fn set_insets_size(&self, size: Option<[i32; 4]>) -> Result<(), CallbackFailure> { self.set_size(false, size) }
    /// Original nullable minimum size within the display cutout safe region.
    pub fn set_minimal_insets_size_in_display_cutout_safe(&self, size: Option<[i32; 4]>) -> Result<(), CallbackFailure> {
        self.set_size(true, size)
    }
    fn set_size(&self, minimal: bool, size: Option<[i32; 4]>) -> Result<(), CallbackFailure> {
        extern "C" { fn native_insets_frame_provider_sdk_size(value: *const Reference, minimal: bool, input: *const i32) -> *mut c_void; }
        check(unsafe { native_insets_frame_provider_sdk_size(&self.0, minimal,
            size.as_ref().map_or(std::ptr::null(), |value| value.as_ptr())) })
    }
    /// Original array assignment; later array mutations remain visible to WMS.
    pub fn set_insets_size_overrides(&self, value: Option<&InsetsSizeOverrides>) -> Result<(), CallbackFailure> {
        extern "C" { fn native_insets_frame_provider_sdk_overrides(value: *const Reference, write: bool,
            input: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void; }
        check(unsafe { native_insets_frame_provider_sdk_overrides(&self.0, true,
            value.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference), std::ptr::null_mut(), std::ptr::null_mut()) })
    }
}

/// Original immutable InsetsSizeOverride object; its array equality is by identity.
#[derive(Clone)]
pub struct InsetsSizeOverride(Reference);
impl InsetsSizeOverride {
    /// Original constructor, including a nullable Insets size.
    pub fn new(window_type: i32, size: Option<[i32; 4]>) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_insets_size_override_sdk_new(window_type: i32, input: *const i32, output: *mut Reference) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        check(unsafe { native_insets_size_override_sdk_new(window_type,
            size.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
}

macro_rules! array {
    ($name:ident, $element:ident, $overrides:expr) => {
        /// Same original mutable fixed-length, nullable-element array in Framework.
        #[derive(Clone)]
        pub struct $name(pub(super) Reference);
        impl $name {
            /// Original newArray, initially containing null elements.
            pub fn new(size: i32) -> Result<Self, CallbackFailure> {
                let mut output = MaybeUninit::uninit();
                check(unsafe { native_insets_description_array_sdk_new($overrides, size, output.as_mut_ptr()) })?;
                Ok(Self(unsafe { output.assume_init() }))
            }
            /// Same array reference used by the original field/setter.
            pub fn as_reference(&self) -> &Reference { &self.0 }
            /// Current original array length.
            pub fn len(&self) -> Result<usize, CallbackFailure> {
                let mut output = 0;
                check(unsafe { native_insets_description_array_sdk_length(&self.0, $overrides, &mut output) })?; Ok(output)
            }
            /// Retains the actual nullable element, without copying its fields.
            pub fn get(&self, index: i32) -> Result<Option<$element>, CallbackFailure> {
                let mut output = MaybeUninit::uninit(); let mut present = false;
                check(unsafe { native_insets_description_array_sdk_access(&self.0, $overrides, index,
                    false, std::ptr::null(), output.as_mut_ptr(), &mut present) })?;
                Ok(if present { Some($element(unsafe { output.assume_init() })) } else { None })
            }
            /// Assigns the original nullable array slot; aliases see the change.
            pub fn set(&self, index: i32, value: Option<&$element>) -> Result<(), CallbackFailure> {
                check(unsafe { native_insets_description_array_sdk_access(&self.0, $overrides, index,
                    true, value.map_or(std::ptr::null(), |value| &value.0), std::ptr::null_mut(), std::ptr::null_mut()) })
            }
        }
    };
}
array!(InsetsFrameProviders, InsetsFrameProvider, false);
array!(InsetsSizeOverrides, InsetsSizeOverride, true);
extern "C" {
    fn native_insets_description_array_sdk_new(overrides: bool, size: i32, output: *mut Reference) -> *mut c_void;
    fn native_insets_description_array_sdk_length(value: *const Reference, overrides: bool, output: *mut usize) -> *mut c_void;
    fn native_insets_description_array_sdk_access(value: *const Reference, overrides: bool, index: i32, write: bool,
        input: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void;
}
