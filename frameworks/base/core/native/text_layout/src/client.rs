// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original text layout API client. No paragraph or rendering state is here.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
/// Original Layout alignment values, including paragraph-relative alignment.
#[derive(Clone, Copy)]
#[repr(i32)]
pub enum Alignment {
    /// Aligns to the paragraph's leading edge.
    Normal = 0,
    /// Aligns to the paragraph's trailing edge.
    Opposite = 1,
    /// Centers the paragraph.
    Center = 2,
    /// Aligns to the physical left edge.
    Left = 3,
    /// Aligns to the physical right edge.
    Right = 4,
}
/// SDK reference to the original StaticLayout builder and its retained inputs.
pub struct StaticLayoutBuilder(Reference);
/// SDK reference to the original layout, text and paint leases.
#[derive(Clone)]
pub struct Layout(Reference);
impl StaticLayoutBuilder {
    /// # Safety
    /// Same actual original text/Paint/source and serialized calling owner.
    pub unsafe fn obtain(
        text: Option<&native_spannable_client::CharSequence>,
        start: i32,
        end: i32,
        paint: Option<&native_text_paint_client::TextPaint>,
        width: i32,
    ) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_static_layout_builder_sdk_obtain(
                text: *const Reference,
                start: i32,
                end: i32,
                paint: *const Reference,
                width: i32,
                output: *mut Reference,
            ) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        check(native_static_layout_builder_sdk_obtain(
            text.map_or(std::ptr::null(), |text| text.as_reference()),
            start,
            end,
            paint.map_or(std::ptr::null(), |paint| paint.as_reference()),
            width,
            output.as_mut_ptr(),
        ))?;
        Ok(Self(output.assume_init()))
    }
    /// Sets the original builder's nullable alignment and returns this builder.
    pub fn set_alignment(&self, value: Option<Alignment>) -> Result<&Self, CallbackFailure> {
        extern "C" {
            fn native_static_layout_builder_sdk_set_alignment(
                input: *const Reference,
                value: i32,
                present: bool,
            ) -> *mut c_void;
        }
        unsafe {
            check(native_static_layout_builder_sdk_set_alignment(
                &self.0,
                value.map_or(0, |v| v as i32),
                value.is_some(),
            ))?;
        }
        Ok(self)
    }
    /// # Safety
    /// Same original serialized text/Paint/span consumer through build/RETURN.
    pub unsafe fn build(&self) -> Result<Layout, CallbackFailure> {
        extern "C" {
            fn native_static_layout_builder_sdk_build(
                input: *const Reference,
                output: *mut Reference,
            ) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        check(native_static_layout_builder_sdk_build(
            &self.0,
            output.as_mut_ptr(),
        ))?;
        Ok(Layout(output.assume_init()))
    }
}
impl Layout {
    /// Returns the original layout's measured height.
    pub fn height(&self) -> Result<i32, CallbackFailure> {
        extern "C" {
            fn native_text_layout_sdk_height(
                input: *const Reference,
                output: *mut i32,
            ) -> *mut c_void;
        }
        let mut output = 0;
        unsafe {
            check(native_text_layout_sdk_height(&self.0, &mut output))?;
        }
        Ok(output)
    }
    /// # Safety
    /// Same active Canvas interval, actual layout/text and enclosing owner.
    pub unsafe fn draw(&self, canvas: &native_canvas_sdk::Canvas) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_text_layout_sdk_draw(
                input: *const Reference,
                canvas: *const Reference,
            ) -> *mut c_void;
        }
        check(native_text_layout_sdk_draw(&self.0, canvas.as_reference()))
    }
}
unsafe fn check(value: *mut c_void) -> Result<(), CallbackFailure> {
    if value.is_null() {
        Ok(())
    } else {
        Err(CallbackFailure::from_owned_handle(value))
    }
}
