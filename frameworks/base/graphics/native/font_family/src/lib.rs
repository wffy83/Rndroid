// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same original FontFamily/Builder allocations for SystemFonts' ordered font families.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_font_family;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_font;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_graphics_font::Font;
use native_handler_runtime::CallbackFailure;
use std::{collections::BTreeSet, ffi::{c_char, c_void}, ptr::NonNull, sync::Arc};

#[repr(C)]
struct BuildResult {
    family: *mut c_void,
    failure: *mut c_void,
}
extern "C" {
    // Original Rust/C++ language boundary, using the same HWUI/Minikin family.
    fn native_hwui_font_family_build_system(
        fonts: *const *const c_void,
        count: usize,
        languages: *const u8,
        length: usize,
        variant: i32,
        custom: bool,
        default: bool,
        fail: unsafe extern "C" fn(*const c_char, usize) -> *mut c_void,
    ) -> BuildResult;
    fn native_hwui_font_family_destroy(family: *mut c_void);
}

// ABI-INTEROP: FontFamily_Builder_build
unsafe extern "C" fn invalid_family(message: *const c_char, length: usize) -> *mut c_void {
    let bytes = std::slice::from_raw_parts(message.cast::<u8>(), length);
    let message = std::str::from_utf8(bytes).expect("original FontFamily diagnostic UTF-8");
    native_throwable_sdk::illegal_argument_message(Some(
        &message.to_utf16_vec(),
    )).into_owned_handle()
}
struct NativeFamily(NonNull<c_void>);
// The original native family is immutable; it strongly retains the actual shared fonts.
unsafe impl Send for NativeFamily {}
unsafe impl Sync for NativeFamily {}
impl Drop for NativeFamily {
    fn drop(&mut self) {
        unsafe { native_hwui_font_family_destroy(self.0.as_ptr()) };
    }
}
/// One original FontFamily object and its owned FontFamilyWrapper.
pub struct FontFamily {
    native: NativeFamily,
}
impl FontFamily {
    /// Borrows this actual allocation while a strong family root remains alive.
    pub fn native_ptr(&self) -> *const c_void {
        self.native.0.as_ptr()
    }
}
/// Original ordered mFonts list and same-style rejection set, not a replacement font cache.
pub struct Builder {
    fonts: Vec<Arc<Font>>,
    styles: BTreeSet<i32>,
}
impl Builder {
    /// Original constructor reads the first font's actual lazy style, then stores that font.
    pub fn new(font: Arc<Font>) -> Self {
        let style = font.style();
        Self {
            fonts: vec![font],
            styles: BTreeSet::from([style.weight | (style.slant << 16)]),
        }
    }
    /// Original addFont checks the real style before appending the same Font object.
    pub fn add_font(&mut self, font: Arc<Font>) -> Result<&mut Self, CallbackFailure> {
        let style = font.style();
        let key = style.weight | (style.slant << 16);
        if self.styles.contains(&key) {
            let mut message = font.description()?;
            message.extend(" has already been added".encode_utf16());
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &message,
            )));
        }
        self.styles.insert(key);
        self.fonts.push(font);
        Ok(self)
    }
    /// Public no-argument build delegates with the original public default parameters.
    pub fn build(&self) -> Result<Arc<FontFamily>, CallbackFailure> {
        self.build_system("", 0, true, false)
    }
    /// Original SystemFonts hidden overload, with actual language/variant/custom/default args.
    /// HWUI copies the same native font roots and returns the original checked build outcome.
    pub fn build_system(
        &self,
        languages: &str,
        variant: i32,
        custom: bool,
        default: bool,
    ) -> Result<Arc<FontFamily>, CallbackFailure> {
        let fonts: Vec<*const c_void> = self.fonts.iter().map(|font| font.native_ptr()).collect();
        let result = unsafe {
            native_hwui_font_family_build_system(
                fonts.as_ptr(),
                fonts.len(),
                languages.as_ptr(),
                languages.len(),
                variant,
                custom,
                default,
                invalid_family,
            )
        };
        if !result.failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(result.failure) });
        }
        let native = NonNull::new(result.family).expect("original family build success");
        Ok(Arc::new(FontFamily {
            native: NativeFamily(native),
        }))
    }
}
