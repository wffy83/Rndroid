// Copyright (C) 2009 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WallpaperManager default image selection, not service-side policy.
#[cfg(native_framework_libcore)]
use crate::native_environment_root;
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(native_framework_libcore))]
use native_file_input_stream_client as file_stream;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_file_path_client::{FilePath, OperationError};
use file_stream::FileInputStream;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use crate::native_intent::Utf16ComponentName;
use once_cell::sync::OnceCell;

static CMF_COLOR:OnceCell<String>=OnceCell::new();
pub(super) fn initialize()->Result<&'static str,CallbackFailure> {
    CMF_COLOR.get_or_try_init(||native_system_properties::get("ro.boot.hardware.color")
        .map_err(CallbackFailure::new)).map(|value|value.as_str())
}
fn file_failure(error:OperationError)->CallbackFailure {
    match error.into_uncaught() {
        Ok(original)=>unsafe { CallbackFailure::from_uncaught(original) },
        Err(original)=>CallbackFailure::new(original),
    }
}
fn environment_failure(error:native_environment_root::Failure)->CallbackFailure {
    match error.into_uncaught() {
        Ok(original)=>unsafe { CallbackFailure::from_uncaught(original) },
        Err(original)=>CallbackFailure::new(original),
    }
}
fn stream_failure(error:file_stream::Error)->CallbackFailure {
    match error.into_uncaught() {
        Ok(original)=>unsafe { CallbackFailure::from_uncaught(original) },
        Err(original)=>CallbackFailure::new(original),
    }
}

/// The original returned InputStream: a real file stream or compressed resource
/// AssetInputStream, never a path-only token or whole-file byte substitute.
pub enum DefaultWallpaperStream {
    /// Same original FileInputStream chosen by property/CMF selection.
    File(FileInputStream),
    /// Same Context Resources/AssetManager generation's raw resource stream.
    Asset(crate::native_system_resources::AssetInputStream),
}
impl DefaultWallpaperStream {
    /// Original InputStream.close, at the caller's explicit/TWR boundary.
    pub fn close(&self)->Result<(),CallbackFailure> {
        match self {
            Self::File(stream)=>stream.close().map_err(stream_failure),
            Self::Asset(stream)=> { stream.close();Ok(()) },
        }
    }
}
fn open_file(path:&[u16])->Result<Option<DefaultWallpaperStream>,CallbackFailure> {
    if path.is_empty() { return Ok(None); }
    let file=FilePath::new(Some(path)).map_err(|error|file_failure(error.into()))?;
    if !file.exists().map_err(|error|file_failure(error.into()))? { return Ok(None); }
    match FileInputStream::open(file.as_utf16()) {
        Ok(stream)=>Ok(Some(DefaultWallpaperStream::File(stream))),
        // Original IOException-only fallback, not every Throwable/native error.
        Err(error) if error.is_io()=>Ok(None),
        Err(error)=>Err(stream_failure(error)),
    }
}

/// Original openDefaultWallpaper. The actual Context resource getter is delayed
/// until both original file candidates fail, preserving the null/Throwable point.
pub fn open_default_wallpaper(which:i32,
    resources:impl FnOnce()->Result<Option<Resources>,CallbackFailure>)
    ->Result<Option<DefaultWallpaperStream>,CallbackFailure> {
    let cmf=initialize()?;
    if which==2 && !native_system_properties::get_boolean(
        "persist.wm.debug.lockscreen_live_wallpaper",false).map_err(CallbackFailure::new)? {
        return Ok(None);
    }
    let path=native_system_properties::get("ro.config.wallpaper").map_err(CallbackFailure::new)?;
    if let Some(stream)=open_file(&path.to_utf16_vec())? { return Ok(Some(stream)); }
    let mut cmf_path=native_environment_root::partition_path(native_environment_root::Partition::Product)
        .map_err(environment_failure)?.to_vec();
    cmf_path.extend("/wallpaper/image/default_wallpaper_".encode_utf16());
    cmf_path.extend(cmf.encode_utf16());
    if let Some(stream)=open_file(&cmf_path)? { return Ok(Some(stream)); }
    let resources=resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    match unsafe { crate::native_system_resources::reference_open_raw_resource(
        resources.borrowed_handle(),crate::native_wallpaper_manager::resources::DEFAULT_WALLPAPER) } {
        Ok(stream)=>Ok(Some(DefaultWallpaperStream::Asset(stream))),
        Err(original) if native_throwable_sdk::has_catch_membership(&original,
            native_throwable_text_abi::CatchMembership::ResourcesNotFound)=>Ok(None),
        Err(original)=>Err(original),
    }
}

/// Original default live-component selection. The Context text/PackageManager
/// readers remain on that same Context, including lazy package lookup and flags.
/// The verifier must implement the original NameNotFoundException-only null result.
pub fn default_wallpaper_component(
    text:impl FnOnce(u32)->Result<Vec<u16>,CallbackFailure>,
    verify_package:impl FnOnce(&[u16],u64)->Result<bool,CallbackFailure>)
    ->Result<Option<Utf16ComponentName>,CallbackFailure> {
    initialize()?;
    let property=native_system_properties::get("ro.config.wallpaper_component").map_err(CallbackFailure::new)?;
    let mut component=if property.is_empty() { None }
        else { Utf16ComponentName::unflatten_utf16(&property.to_utf16_vec()) };
    if component.is_none() {
        let value=text(crate::native_wallpaper_manager::resources::DEFAULT_WALLPAPER_COMPONENT)?;
        if !value.is_empty() { component=Utf16ComponentName::unflatten_utf16(&value); }
    }
    if let Some(value)=&component {
        // MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE.
        if !verify_package(value.package_utf16(),0x0008_0000|0x0004_0000)? { component=None; }
    }
    Ok(component)
}
