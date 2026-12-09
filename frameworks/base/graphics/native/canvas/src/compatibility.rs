// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Canvas process-class fields, shared by raster and RecordingCanvas.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
static VERSION: AtomicI32 = AtomicI32::new(0);
static RESTORE: AtomicBool = AtomicBool::new(false);
static SET_BITMAP: AtomicBool = AtomicBool::new(false);
/// Original sequential Java fields followed by the same mature HWUI class update.
pub fn set_compatibility_version(value: i32) {
    VERSION.store(value, Ordering::Relaxed);
    RESTORE.store(value < 23, Ordering::Relaxed);
    SET_BITMAP.store(value < 26, Ordering::Relaxed);
    unsafe { native_canvas_set_compatibility_version(value); }
}
/// Original hardware-only restore compatibility predicate.
pub fn restore() -> bool { RESTORE.load(Ordering::Relaxed) }
/// Original raster setBitmap matrix-preservation predicate.
pub fn set_bitmap() -> bool { SET_BITMAP.load(Ordering::Relaxed) }
/// Original shared Canvas API-level value, including its pre-initialization zero.
pub fn version() -> i32 { VERSION.load(Ordering::Relaxed) }
/// Original shared Canvas layer-flags validation for all its subclasses.
pub fn check_layer_flags(flags: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
    if VERSION.load(Ordering::Relaxed) >= 28 && flags != 0x1f {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Invalid Layer Save Flag - only ALL_SAVE_FLAGS is allowed".to_utf16_vec())));
    }
    Ok(())
}
/// Original shared clip-op guard, including inherited RecordingCanvas methods.
pub fn check_clip_op(op: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
    if VERSION.load(Ordering::Relaxed) >= 28 && op != 0 && op != 1 {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Invalid Region.Op - only INTERSECT and DIFFERENCE are allowed".to_utf16_vec())));
    }
    Ok(())
}
extern "C" { fn native_canvas_set_compatibility_version(api_level: i32); }

