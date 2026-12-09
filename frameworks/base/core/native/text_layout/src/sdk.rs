// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless original StaticLayout.Builder / Layout API projections.
//! Breaking, Builder pool, TextPaint and text/span identities stay in their
//! existing owners. No APP line table or layout algorithm is linked.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_text_layout::{static_layout::Builder, Alignment, Highlights, LayoutLease};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::TextRange;
use std::{ffi::c_void, sync::Arc};
// API: M:android.text.StaticLayout.Builder#obtain(CharSequence,int,int,android.text.TextPaint,int)
unsafe extern "C" fn retain_builder(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Builder>());
}
// API: M:android.text.StaticLayout.Builder#obtain(CharSequence,int,int,android.text.TextPaint,int)
unsafe extern "C" fn release_builder(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Builder>()));
}
// API: M:android.text.StaticLayout.Builder#build()
unsafe extern "C" fn retain_layout(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<LayoutLease>());
}
// API: M:android.text.StaticLayout.Builder#build()
unsafe extern "C" fn release_layout(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<LayoutLease>()));
}
unsafe fn builder(input: *const Reference) -> Result<Arc<Builder>, CallbackFailure> {
    let input = input
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !input.has_class(BUILDER_REFERENCE_CLASS.identity())
    {
        return Err(native_throwable_sdk::class_cast_message(Some(
            &"Object cannot be cast to android.text.StaticLayout.Builder"
                .to_utf16_vec(),
        )));
    }
    Arc::increment_strong_count(input.as_ptr().cast::<Builder>());
    Ok(Arc::from_raw(input.as_ptr().cast::<Builder>()))
}
unsafe fn layout(input: *const Reference) -> Result<LayoutLease, CallbackFailure> {
    let input = input
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !input.has_class(LAYOUT_REFERENCE_CLASS.identity())
    {
        return Err(native_throwable_sdk::class_cast_message(Some(
            &"Object cannot be cast to android.text.Layout"
                .to_utf16_vec(),
        )));
    }
    Ok((*input.as_ptr().cast::<LayoutLease>()).clone())
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Obtains the original pooled Builder with the supplied nullable text and Paint.
/// # Safety
/// Non-null text/Paint pointers must borrow live canonical references for this
/// call. The original caller serializes text/Paint use and roots source/span
/// callbacks through failure transfer. `output` is exclusive writable storage
/// for one Reference, adopted only on success; its owner code must remain
/// resident through the resulting reference's final release return.
// API: M:android.text.StaticLayout.Builder#obtain(CharSequence,int,int,android.text.TextPaint,int)
#[no_mangle]
pub unsafe extern "C" fn native_static_layout_builder_sdk_obtain(
    text: *const Reference,
    start: i32,
    end: i32,
    paint: *const Reference,
    width: i32,
    output: *mut Reference,
) -> *mut c_void {
    let original_text = text.as_ref();
    let result = (|| {
        let text = original_text
            .map(|text| crate::native_spannable::sdk::acquire(text))
            .transpose()?;
        let paint = paint
            .as_ref()
            .map(|paint| crate::native_text_paint::sdk::acquire(paint))
            .transpose()?;
        let builder = Builder::obtain(text.as_ref().map(|text| text.resident()), TextRange { start, end }, paint, width)?;
        output.write(unsafe { Reference::from_class_parts(
            Arc::into_raw(builder).cast(),
            retain_builder,
            release_builder, BUILDER_REFERENCE_CLASS.identity()) });
        Ok(())
    })();
    // The incoming canonical TextLease is also the source for acquire-time
    // callbacks/failures, before Builder.mText has acquired its own root.
    finish(result)
}
/// Stores the original nullable alignment on the same Builder.
/// # Safety
/// A non-null `input` must borrow a live Reference with its object and owner code
/// retained through the call. The original caller serializes
/// Builder use; null input, other issuers and invalid ordinals keep their errors.
// API: M:android.text.StaticLayout.Builder#setAlignment(android.text.Layout.Alignment)
#[no_mangle]
pub unsafe extern "C" fn native_static_layout_builder_sdk_set_alignment(
    input: *const Reference,
    ordinal: i32,
    present: bool,
) -> *mut c_void {
    finish((|| {
        let alignment = if !present {
            None
        } else {
            Some(match ordinal {
                0 => Alignment::Normal,
                1 => Alignment::Opposite,
                2 => Alignment::Center,
                3 => Alignment::Left,
                4 => Alignment::Right,
                _ => {
                    return Err(native_throwable_sdk::illegal_argument_message(Some(
                        &"Invalid Layout.Alignment transport"
                            .to_utf16_vec(),
                    )))
                }
            })
        };
        builder(input)?.set_alignment(alignment);
        Ok(())
    })())
}
/// Builds the original StaticLayout lease and recycles its Builder on success.
/// # Safety
/// A non-null `input` must borrow a live Reference for the call. The original
/// caller serializes Builder/text/Paint use and roots actual source/span targets
/// through callbacks and failures. `output` is exclusive writable storage for
/// one Reference, adopted only on success; retain its owner code through the
/// resulting layout reference's final release return.
// API: M:android.text.StaticLayout.Builder#build()
#[no_mangle]
pub unsafe extern "C" fn native_static_layout_builder_sdk_build(
    input: *const Reference,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let value = builder(input)?.build()?;
        output.write(unsafe { Reference::from_class_parts(
            Arc::into_raw(Arc::new(value)).cast(),
            retain_layout,
            release_layout, LAYOUT_REFERENCE_CLASS.identity()) });
        Ok(())
    })())
}
/// Reads the same Layout's original line-table height under its full source lease.
/// # Safety
/// A non-null `input` must borrow a live Reference with its object and owner code
/// retained through the query. `output` must be aligned,
/// exclusively writable i32 storage. The original caller serializes layout and
/// source access; null input and other issuers keep their original failures.
// API: M:android.text.Layout#getHeight()
#[no_mangle]
pub unsafe extern "C" fn native_text_layout_sdk_height(
    input: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    finish((|| {
        let layout = layout(input)?;
        output.write(
            layout
                .layout()
                .height()?,
        );
        Ok(())
    })())
}
/// Draws the same Layout on the supplied canonical Canvas with its source lease.
/// # Safety
/// Non-null pointers must borrow live references through this call and failure
/// transfer. The caller preserves the Canvas's original drawing interval and
/// serializes layout/text/Paint use, keeping source/span callback targets and
/// owner code live. Null inputs and wrong issuers retain their original errors.
// API: M:android.text.Layout#draw(android.graphics.Canvas)
#[no_mangle]
pub unsafe extern "C" fn native_text_layout_sdk_draw(
    input: *const Reference,
    canvas: *const Reference,
) -> *mut c_void {
    finish((|| {
        let layout = layout(input)?;
        let canvas = canvas
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let canvas = crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(canvas)?;
        layout
            .read()
            .draw(&canvas.borrowed(), &Highlights::none())
    })())
}

static BUILDER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static LAYOUT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
