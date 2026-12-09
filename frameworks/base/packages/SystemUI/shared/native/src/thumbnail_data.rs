// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/shared/src/com/android/systemui/shared/recents/model/ThumbnailData.java
// Copyright (C) 2016 The Android Open Source Project

//! Original shared ThumbnailData, retaining the Framework Bitmap over the snapshot buffer.
#![deny(missing_docs)]
use native_bitmap_client::{Bitmap, Config};
use native_handler_runtime::CallbackFailure;
use native_task_snapshot_sdk::{get_task_snapshot, TaskSnapshot};
use native_utf16::EncodeUtf16 as _;

/// The decoded, drawable thumbnail with the same geometry as its TaskSnapshot.
pub struct ThumbnailData {
    /// Nullable original Bitmap. The empty result has no buffer.
    pub bitmap: Option<Bitmap>,
    /// Configuration orientation at capture.
    pub orientation: i32,
    /// Display rotation at capture.
    pub rotation: i32,
    /// Unscaled task content insets.
    pub insets: [i32; 4],
    /// Unscaled letterbox insets.
    pub letterbox: [i32; 4],
    /// The snapshot came from the original reduced-resolution disk image.
    pub reduced_resolution: bool,
    /// The original screenshot contains app pixels.
    pub real_snapshot: bool,
    /// Original translucent snapshot flag.
    pub translucent: bool,
    /// Original task windowing mode.
    pub windowing_mode: i32,
    /// Original window appearance.
    pub appearance: i32,
    /// Snapshot width divided by the unscaled task width.
    pub scale: f32,
    /// Original snapshot ID used to identify its contents.
    pub snapshot_id: i64,
}

impl Default for ThumbnailData {
    fn default() -> Self {
        Self { bitmap: None, orientation: 0, rotation: -1, insets: [0; 4], letterbox: [0; 4],
            reduced_resolution: false, real_snapshot: true, translucent: false, windowing_mode: 0,
            appearance: 0, scale: 1.0, snapshot_id: 0 }
    }
}

impl ThumbnailData {
    /// Original ThumbnailData(TaskSnapshot), including the black Bitmap on an unusable buffer.
    pub fn from_snapshot(snapshot: TaskSnapshot) -> Result<Self, CallbackFailure> {
        let bitmap = match snapshot.wrap_hardware_bitmap() {
            Ok(bitmap) => bitmap,
            Err(error) if illegal_argument(&error) => {
                log_exception("ThumbnailData",
                    "Unexpected snapshot without USAGE_GPU_SAMPLED_IMAGE", &error)?;
                None
            }
            Err(error) => return Err(error),
        };
        let attributes = snapshot.attributes();
        // Dropping this consumer's Parcelled snapshot retires its HardwareBuffer.
        // The Bitmap has acquired its own reference to the same gralloc allocation.
        drop(snapshot);
        if !attributes.has_task_size { return Err(native_throwable_sdk::null_pointer_failure()); }
        let [width, height] = attributes.task_size;
        let bitmap = match bitmap {
            Some(bitmap) => bitmap,
            None => {
                let bitmap = Bitmap::create(width, height, Some(Config::Argb8888))?;
                bitmap.erase_color(0xff00_0000u32 as i32)?;
                bitmap
            }
        };
        if !attributes.has_insets || !attributes.has_letterbox {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        let scale = bitmap.width()? as f32 / width as f32;
        Ok(Self { bitmap: Some(bitmap), orientation: attributes.orientation, rotation: attributes.rotation,
            insets: attributes.insets, letterbox: attributes.letterbox,
            reduced_resolution: attributes.reduced_resolution, real_snapshot: attributes.real_snapshot,
            translucent: attributes.translucent, windowing_mode: attributes.windowing_mode,
            appearance: attributes.appearance, scale, snapshot_id: attributes.id })
    }

    /// Original recycleBitmap on the same allocating Bitmap, when no listener used it.
    pub fn recycle_bitmap(&self) -> Result<(), CallbackFailure> {
        if let Some(bitmap) = self.bitmap.as_ref() { bitmap.recycle()?; }
        Ok(())
    }

    /// Whether this thumbnail can satisfy a high- or low-resolution cache request.
    pub fn matches_resolution(&self, low_resolution: bool) -> bool {
        self.bitmap.is_some() && (!self.reduced_resolution || low_resolution)
    }
}

/// Original ActivityManagerWrapper.getTaskThumbnail, including its checked RemoteException catch.
pub fn load(task_id: i32, low_resolution: bool) -> Result<ThumbnailData, CallbackFailure> {
    match get_task_snapshot(task_id, low_resolution, true) {
        Ok(Some(snapshot)) => ThumbnailData::from_snapshot(snapshot),
        Ok(None) => Ok(ThumbnailData::default()),
        Err(error) if error.remote_exception => {
            log_exception("ActivityManagerWrapper", "Failed to retrieve task snapshot", &error.failure)?;
            Ok(ThumbnailData::default())
        }
        Err(error) => Err(error.failure),
    }
}

fn log_exception(tag: &str, message: &str, error: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(error).ok_or_else(|| error.clone())?;
    unsafe { native_log_output::warning_with_exception_utf16(
        &tag.to_utf16_vec(), &message.to_utf16_vec(), readout).map(|_| ()) }
}

fn illegal_argument(error: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(error)
        .and_then(|readout| unsafe { readout.root() })
        .and_then(|root| unsafe { root.description.as_ref() })
        .and_then(|description| description.resolved_class_name())
        .is_some_and(|class| class == "java.lang.IllegalArgumentException")
}
