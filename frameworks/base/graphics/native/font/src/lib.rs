// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/fonts/Font.java
// Copyright (C) 2018 The Android Open Source Project

//! Original Font.Builder.build and Font native lifetime, used by SystemFonts.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_font;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(target_os = "android")]
use native_core_oj::native_direct_buffer::MappedByteBuffer;
#[cfg(not(target_os = "android"))]
use native_direct_buffer::MappedByteBuffer;
use native_file_path_client::FilePath;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::{c_char, c_void, CString},
    ptr::NonNull,
    sync::{Arc, Mutex},
};

/// Same immutable FontStyle value created lazily by Font.getStyle.
pub struct FontStyle {
    /// Original minikin weight, in the inclusive range 1..=1000.
    pub weight: i32,
    /// Original FONT_SLANT_UPRIGHT=0 or FONT_SLANT_ITALIC=1.
    pub slant: i32,
}
/// Original four-byte FontVariationAxis and its Float style value.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Axis {
    /// Original OpenType tag in big-endian order.
    pub tag: u32,
    /// Same Float value after variation-settings parsing.
    pub value: f32,
}
#[repr(C)]
struct NativeBuffer {
    address: *const c_void,
    capacity: i64,
    owner: *mut c_void,
    release: unsafe extern "C" fn(*mut c_void),
}
#[repr(C)]
struct BuildResult {
    font: *mut c_void,
    failure: *mut c_void,
}
extern "C" {
    fn native_hwui_font_build(
        buffer: NativeBuffer,
        path: *const c_char,
        lang_tags: *const c_char,
        weight: i32,
        italic: bool,
        index: i32,
        axes: *const Axis,
        count: usize,
        fail: unsafe extern "C" fn(*const c_char, usize) -> *mut c_void,
    ) -> BuildResult;
    fn native_hwui_font_destroy(font: *mut c_void);
    fn native_hwui_font_get_packed_style(font: *const c_void) -> u32;
}
fn unpaired(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        message.to_owned(),
    ))
}
// The SkData callback consumes the actual same ByteBuffer view in its Rust allocator.
// API: M:android.graphics.fonts.Font.Builder#build()
unsafe extern "C" fn release_buffer(root: *mut c_void) {
    drop(Box::from_raw(root.cast::<MappedByteBuffer>()));
}
// Invoked only at the original native Font.Builder.build's IllegalArgument throw site.
// API: M:android.graphics.fonts.Font.Builder#build()
unsafe extern "C" fn invalid_font(message: *const c_char, length: usize) -> *mut c_void {
    let bytes = if length == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(message.cast::<u8>(), length)
    };
    let message = std::str::from_utf8(bytes).expect("Font native diagnostic UTF-8");
    native_throwable_sdk::illegal_argument_message(Some(
        &message.to_utf16_vec(),
    ))
    .into_owned_handle()
}
struct NativeFont(NonNull<c_void>);
// Original immutable FontWrapper/minikin Font retains its synchronized shared font data.
unsafe impl Send for NativeFont {}
unsafe impl Sync for NativeFont {}
impl Drop for NativeFont {
    fn drop(&mut self) {
        unsafe { native_hwui_font_destroy(self.0.as_ptr()) };
    }
}
/// Same Font allocation; constructor leaves the original lazy mFontStyle null.
pub struct Font {
    native: NativeFont,
    style: Mutex<Option<Arc<FontStyle>>>,
}
impl Font {
    /// Same original owned FontWrapper, borrowed while this actual Font remains alive.
    pub fn native_ptr(&self) -> *const c_void {
        self.native.0.as_ptr()
    }
    /// Original synchronized getStyle creates and caches the same immutable FontStyle once.
    pub fn style(&self) -> Arc<FontStyle> {
        let mut cached = self.style.lock().unwrap();
        cached
            .get_or_insert_with(|| {
                let packed = unsafe { native_hwui_font_get_packed_style(self.native_ptr()) };
                Arc::new(FontStyle {
                    weight: (packed & 0xffff) as i32,
                    slant: (packed >> 16) as i32,
                })
            })
            .clone()
    }
    /// The duplicate-style error needs the original lazy file/axes/LocaleList/buffer getters.
    /// They are not substituted by a guessed description of the builder inputs.
    pub fn description(&self) -> Result<Vec<u16>, CallbackFailure> {
        Err(unpaired(
            "Font.toString lazy file/axes/LocaleList/buffer getters are not yet paired",
        ))
    }
}

/// Original Builder instance fields for the actual direct-buffer/SystemFonts constructor.
pub struct Builder {
    buffer: MappedByteBuffer,
    file: Option<FilePath>,
    locale_list: String,
    weight: i32,
    italic: i32,
    index: i32,
    axes: Vec<Axis>,
}
impl Builder {
    /// Public Builder(ByteBuffer), with the actual readonly/direct buffer object retained.
    pub fn from_buffer(buffer: MappedByteBuffer) -> Self {
        Self {
            buffer,
            file: None,
            locale_list: String::new(),
            weight: -1,
            italic: -1,
            index: 0,
            axes: Vec::new(),
        }
    }
    /// Original SystemFonts-only constructor delegates to public Builder(ByteBuffer) first.
    pub fn from_system_buffer(
        buffer: MappedByteBuffer,
        file: FilePath,
        language_tags: String,
    ) -> Self {
        let mut builder = Self::from_buffer(buffer);
        builder.file = Some(file);
        builder.locale_list = language_tags;
        builder
    }
    /// Original setWeight commits only after its inclusive-range argument check succeeds.
    pub fn set_weight(&mut self, weight: i32) -> Result<&mut Self, CallbackFailure> {
        if !(1..=1000).contains(&weight) {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        self.weight = weight;
        Ok(self)
    }
    /// Original setSlant folds every non-upright input to STYLE_ITALIC.
    pub fn set_slant(&mut self, slant: i32) -> &mut Self {
        self.italic = i32::from(slant != 0);
        self
    }
    /// Original setTtcIndex does not introduce a Native-only lower-bound check.
    pub fn set_ttc_index(&mut self, index: i32) -> &mut Self {
        self.index = index;
        self
    }
    /// Original string overload after SystemFonts' Axis.toString/Float.parseFloat round trip.
    pub fn set_variation_settings(
        &mut self,
        axes: &[crate::native_font_config::Axis],
    ) -> Result<&mut Self, CallbackFailure> {
        let mut parsed = Vec::new();
        for axis in axes {
            // FontConfig.getFontVariationSettings joins original Axis.toString; the same
            // shared FloatingDecimal formatter and parser preserve signed zero/NaN here.
            let value = native_float_client::parse(&native_float_client::to_string(axis.value))
                .map_err(|error| {
                    native_throwable_sdk::illegal_argument_message(Some(
                        &format!("Failed to parse float string: {error}")
                            .to_utf16_vec(),
                    ))
                })?;
            parsed.push(Axis {
                tag: axis.tag,
                value,
            });
        }
        self.axes = parsed;
        Ok(self)
    }
    /// Public build() uses this same instance and the mature native FontWrapper allocator.
    /// Unselected font-table style analysis is not replaced by a default typeface or font.
    pub fn build(&mut self) -> Result<Arc<Font>, CallbackFailure> {
        if self.weight == -1 || self.italic == -1 {
            return Err(unpaired(
                "Font.Builder.build unspecified FontFileUtil style analysis is not paired",
            ));
        }
        self.weight = self.weight.clamp(1, 1000);
        let readonly = self
            .buffer
            .as_read_only_buffer()
            .map_err(|code| match code {
                1 => native_throwable_sdk::illegal_state_message(Some(
                    &"buffer has been freed".to_utf16_vec(),
                )),
                _ => unpaired("unknown ByteBuffer.asReadOnlyBuffer outcome"),
            })?;
        let path = match &self.file {
            Some(file) => String::from_utf16(
                file.absolute_file()
                    .map_err(|error| {
                        CallbackFailure::new(native_file_path_client::OperationError::from(error))
                    })?
                    .as_utf16(),
            )
            .map_err(|_| unpaired("Font pathname Modified UTF-8 transport is not paired"))?,
            None => String::new(),
        };
        let path = CString::new(path)
            .map_err(|_| unpaired("Font pathname Modified UTF-8 NUL is not paired"))?;
        let languages = CString::new(self.locale_list.as_bytes())
            .map_err(|_| unpaired("Font language tags Modified UTF-8 NUL is not paired"))?;
        let (address, capacity) = unsafe { readonly.native_memory() };
        let buffer = NativeBuffer {
            address,
            capacity,
            owner: Box::into_raw(Box::new(readonly)).cast(),
            release: release_buffer,
        };
        let result = unsafe {
            native_hwui_font_build(
                buffer,
                path.as_ptr(),
                languages.as_ptr(),
                self.weight,
                self.italic == 1,
                self.index,
                self.axes.as_ptr(),
                self.axes.len(),
                invalid_font,
            )
        };
        if !result.failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(result.failure) });
        }
        let native = NonNull::new(result.font).expect("Font native build success owns its result");
        Ok(Arc::new(Font {
            native: NativeFont(native),
            style: Mutex::new(None),
        }))
    }
}
