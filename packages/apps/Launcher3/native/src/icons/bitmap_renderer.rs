// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original iconloaderlib BitmapRenderer static bitmap-creation paths.
use native_bitmap_client::{Bitmap, Config};
use native_canvas_sdk::Canvas;
use native_handler_runtime::CallbackFailure;
use native_picture_sdk::Picture;

/// The renderer executes synchronously on the graphics caller.
pub fn create_software_bitmap(width: i32, height: i32,
    renderer: impl FnOnce(&Canvas) -> Result<(), CallbackFailure>)
    -> Result<Option<Bitmap>, CallbackFailure> {
    crate::graphics::graphics_utils::note_new_bitmap_created();
    let result = Bitmap::create(width, height, Some(Config::Argb8888))?;
    renderer(&Canvas::with_bitmap(Some(&result))?)?;
    Ok(Some(result))
}
/// Keeps the Picture and its renderer on the synchronous drawing thread.
pub fn create_hardware_bitmap(width: i32, height: i32,
    renderer: impl FnOnce(&Canvas) -> Result<(), CallbackFailure>)
    -> Result<Option<Bitmap>, CallbackFailure> {
    // Original USE_HARDWARE_BITMAP is a value of immutable Build.VERSION.SDK_INT,
    // not a product flag or a decision based on the caller/Bitmap contents.
    if native_build_version::sdk_int()? < 28 {
        return create_software_bitmap(width, height, renderer);
    }
    crate::graphics::graphics_utils::note_new_bitmap_created();
    let picture = Picture::new()?;
    renderer(&picture.begin_recording(width, height)?)?;
    picture.end_recording()?;
    Picture::create_bitmap(Some(&picture))
}
