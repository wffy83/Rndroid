// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/WallpaperManager.java
// Copyright (C) 2009 The Android Open Source Project

//! Process-shared `WallpaperManager.sGlobals` for the reached FallbackHome color path.
//!
//! The Context CachedServiceFetcher still owns each manager instance. This library owns only
//! the one original process static and its `IWallpaperManagerCallback` Binder identity.

mod abi;
mod callback;
pub use callback::{new_callback_binder, send_colors_callback, send_changed_callback, WallpaperCallback};
mod owner;
mod zoom;
pub use owner::{BitmapContext, peek_bitmap, peek_dimensions, forget_loaded_wallpaper, clear_wallpaper};
pub use owner::{desired_minimum_width, desired_minimum_height, suggest_desired_dimensions};
mod wire;
pub use wire::{clear_wallpaper as clear_wallpaper_file, get_wallpaper_file, wallpaper_id,
    set_wallpaper_file, WallpaperColors, WallpaperWriteRequest};
mod default_image;
pub use default_image::{open_default_wallpaper, default_wallpaper_component, DefaultWallpaperStream};

mod resources {
    include!(concat!(env!("OUT_DIR"), "/wallpaper_manager_resource_ids.rs"));
}
