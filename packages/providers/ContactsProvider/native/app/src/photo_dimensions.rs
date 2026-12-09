// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original MemoryUtils cache and PhotoProcessor's two process-static dimensions.
//! No Bitmap processing is initialized by reading these constructor arguments.
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::sync::atomic::{AtomicI64, Ordering};

static TOTAL_MEMORY_SIZE: AtomicI64 = AtomicI64::new(-1);
fn total_memory_size() -> Result<i64, CallbackFailure> {
    if TOTAL_MEMORY_SIZE.load(Ordering::SeqCst) < 0 {
        let reader = native_mem_info_reader_client::MemInfoReader::new()?;
        reader.read_mem_info()?;
        TOTAL_MEMORY_SIZE.store(reader.total_size(), Ordering::SeqCst);
    }
    Ok(TOTAL_MEMORY_SIZE.load(Ordering::SeqCst))
}
struct Dimensions {
    thumbnail: i32,
    display: i32,
}
fn dimensions() -> Result<&'static Dimensions, CallbackFailure> {
    static DIMENSIONS: OnceCell<Result<Dimensions, CallbackFailure>> = OnceCell::new();
    DIMENSIONS
        .get_or_init(|| {
            let expensive = total_memory_size()? >= 640 * 1024 * 1024;
            let thumbnail = super::contacts_properties::thumbnail_size()?.unwrap_or(96);
            let display = super::contacts_properties::display_photo_size()?
                .unwrap_or(if expensive { 720 } else { 480 });
            Ok(Dimensions { thumbnail, display })
        })
        .as_ref()
        .map_err(Clone::clone)
}
pub(crate) fn max_display() -> Result<i32, CallbackFailure> {
    Ok(dimensions()?.display)
}
pub(crate) fn max_thumbnail() -> Result<i32, CallbackFailure> {
    Ok(dimensions()?.thumbnail)
}
