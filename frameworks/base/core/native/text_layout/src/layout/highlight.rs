// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Layout.drawWithoutText List/Path/Paint parameters. These narrow
//! borrows preserve live size/get calls and SAME object references, without
//! implementing a Java collection, copying a list or owning highlight state.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{LayoutRead, CallbackFailure};
use crate::native_graphics_paint::Paint;
use crate::native_graphics_path::Path;
use crate::native_render_node::canvas::DrawingCanvas;
use crate::native_text_paint::TextPaintReference;
use std::sync::{Arc, Mutex};

/// Same actual Paint or inherited TextPaint allocation in the original list.
/// It is a language projection, not another Paint or a copied graphics state.
#[derive(Clone)]
pub enum HighlightPaint {
    /// Original Paint object.
    Paint(Arc<Mutex<Paint>>),
    /// Same inherited Paint field of an original TextPaint.
    TextPaint(TextPaintReference),
}
impl HighlightPaint {
    /// Short actual-field read. The returned handle is the original API owner
    /// allocation, not the mature peer. Keep this value through Canvas/CF.
    /// # Safety
    /// Original UI owner serializes access; no caller replaces the Paint field.
    pub unsafe fn paint_handle(&self) -> *mut std::ffi::c_void {
        match self {
            Self::Paint(paint) => paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle(),
            Self::TextPaint(paint) => paint.paint_handle(),
        }
    }
}
/// Borrowed original List<Path> behavior. Get returns SAME retained Path,
/// nullable entries and the original virtual read's failures unchanged.
pub trait HighlightPaths {
    /// Original live List.size call, never a cached length snapshot.
    fn size(&self) -> Result<i32, CallbackFailure>;
    /// Original live List.get (including its own range/cast failure).
    fn get(&self, index: i32) -> Result<Option<Arc<Mutex<Path>>>, CallbackFailure>;
}
/// Borrowed original List<Paint> behavior, not a new collection authority.
pub trait HighlightPaints {
    /// Original live List.size.
    fn size(&self) -> Result<i32, CallbackFailure>;
    /// Same nullable original Paint from the actual List.get.
    fn get(&self, index: i32) -> Result<Option<HighlightPaint>, CallbackFailure>;
}
/// Original Layout.draw highlight argument family. The actual caller retains
/// both lists' whole/source leases through this synchronous call and failures.
pub struct Highlights<'a> {
    /// Same nullable highlight-path list.
    pub paths: Option<&'a dyn HighlightPaths>,
    /// Same nullable highlight-Paint list.
    pub paints: Option<&'a dyn HighlightPaints>,
    /// Same nullable selection/cursor Path.
    pub selection: Option<Arc<Mutex<Path>>>,
    /// Same nullable selection Paint, not prevalidated when no Path is drawn.
    pub selection_paint: Option<HighlightPaint>,
    /// Original cursorOffsetVertical.
    pub cursor_offset: i32,
}
impl Highlights<'_> {
    /// Original no-highlight overload's null argument values; no allocation.
    pub fn none() -> Self { Self { paths: None, paints: None, selection: None, selection_paint: None, cursor_offset: 0 } }
}
pub(super) unsafe fn draw_without_text(layout: &LayoutRead<'_>,
    canvas: &DrawingCanvas<'_>, highlights: &Highlights<'_>, range: [i32; 2]) -> Result<(), CallbackFailure> {
    layout.draw_background(canvas, range)?;
    // This early return is the original AOSP body, including when selection is
    // nonnull. Do not silently "correct" the two-null-list branch in Native.
    if highlights.paths.is_none() && highlights.paints.is_none() { return Ok(()); }
    if highlights.cursor_offset != 0 { canvas.translate(0.0, highlights.cursor_offset as f32); }
    let result = (|| {
        if let Some(paths) = highlights.paths {
            let paints = highlights.paints.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
                &"if highlight is specified, highlightPaint must be specified.".to_utf16_vec())))?;
            if paints.size()? != paths.size()? {
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &"The highlight path size is different from the size of highlight paints".to_utf16_vec())));
            }
            let mut index = 0;
            while index < paths.size()? {
                let path = paths.get(index)?;
                // Original retrieves Paint even when this Path is null.
                let paint = paints.get(index)?;
                if let Some(path) = path { draw_path(canvas, path, paint)?; }
                index = index.wrapping_add(1);
            }
        }
        if let Some(path) = &highlights.selection {
            draw_path(canvas, path.clone(), highlights.selection_paint.clone())?;
        }
        Ok(())
    })();
    // Original finally, not normal-only. Translation has the original mature
    // void Native semantics, so it cannot replace the pending callback error.
    if highlights.cursor_offset != 0 { canvas.translate(0.0, highlights.cursor_offset.wrapping_neg() as f32); }
    result
}
unsafe fn draw_path(canvas: &DrawingCanvas<'_>, path: Arc<Mutex<Path>>,
    paint: Option<HighlightPaint>) -> Result<(), CallbackFailure> {
    // mNativePath is an original final field: this inert short read has no
    // Android getter side effect. Its monitor/exclusive Path borrow ends BEFORE
    // Shader and Paint code, which may reenter this same actual Path object.
    let handle = path.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
    let paint_handle = match &paint { Some(paint) => paint.paint_handle(), None => std::ptr::null_mut() };
    canvas.draw_path_with_native_path(handle, paint_handle)
}
