// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original services.jar WallpaperManagerService authority, Lifecycle and
//! selected wallpaper loading/binding/color callback consumers. This is an
//! internal service crate, never a new daemon or separately installed DSO.
mod binder_service;
mod binding;
mod boot;
mod clear;
mod color_extraction;
mod connection;
mod construct;
mod cropper;
mod data;
mod data_parser;
mod display_helper;
mod gl_helper;
mod lifecycle;
mod loading;
mod local_service;
mod observer;
mod package_monitor;
mod registered_connection;
mod reply;
mod service;
pub(crate) use service::WallpaperManagerService;
mod static_write;

mod resources {
    mod generated { include!(concat!(env!("OUT_DIR"), "/wallpaper_service_resource_ids.rs")); }
    pub(super) use generated::CONFIG_WALLPAPERMANAGERSERVICENAME as WALLPAPER_MANAGER_SERVICE_NAME;
    pub(super) use generated::IMAGE_WALLPAPER_COMPONENT;
    pub(super) use generated::CHOOSER_WALLPAPER;
    pub(super) use generated::WALLPAPER_BINDING_LABEL;
}
pub use lifecycle::Lifecycle;
