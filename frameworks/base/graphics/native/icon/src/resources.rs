// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Icon.java
// Copyright (C) 2015 The Android Open Source Project

//! Icon.java's TYPE_RESOURCE loading, retaining the original Resources in mObj1.

use super::Icon;
use native_drawable_client::Drawable;
use crate::native_graphics_drawable::{self as drawable, sdk};
use crate::native_graphics_paint::BlendMode;
use crate::native_core_oj::native_file_input_stream::FileInputStream;
use native_handler_runtime::CallbackFailure;
use crate::native_log_output::{self as log, MAIN};
use native_system_resources_client::{Resources, Theme};
use native_throwable_sdk::{self as throwable, CatchMembership};
use std::{ptr::NonNull, sync::{Arc, Mutex}};

const TAG: &str = "Icon";

/// Original Context and ApplicationPackageManager operations used by Icon.
pub trait ResourceContext {
    /// Original Context.getPackageName, used for an empty resource package.
    fn icon_package_name(&self) -> Result<String, CallbackFailure>;
    /// The original Context resources used to construct BitmapDrawable.
    fn icon_resources(&self) -> Result<Option<Resources>, CallbackFailure>;
    /// The original theme from the loading Context, including in as-user loads.
    fn icon_theme(&self) -> Result<Option<Theme>, CallbackFailure>;
    /// Original getApplicationInfo(GET_SHARED_LIBRARY_FILES | MATCH_UNINSTALLED_PACKAGES),
    /// followed by getResourcesForApplication(ai).
    fn icon_package_resources(&self, package: &str) -> Result<Resources, CallbackFailure>;
}

impl Icon {
    /// Original resource-kind Icon.loadDrawableAsUser. A missing package in the requested
    /// user falls through to the normal context lookup. Other failures escape unchanged.
    pub fn load_drawable_as_user(&self, context: &(impl ResourceContext + ?Sized), user: i32,
        resources_as_user: impl FnOnce(&str, i32) -> Result<Resources, CallbackFailure>)
        -> Result<Option<Drawable>, CallbackFailure> {
        if self.kind() == 2 && self.cached_resources().is_none() {
            let source_package = self.resource_package()?;
            let package = resolve_package(source_package, context)?;
            let resource_package = source_package.ok_or_else(throwable::null_pointer_failure)?;
            if !resource_package.iter().copied().eq("android".encode_utf16()) {
                match resources_as_user(&package, user) {
                    Ok(resources) => self.set_resources(resources),
                    Err(error) if throwable::has_catch_membership(&error, CatchMembership::NameNotFound) => {
                        log::error(MAIN, TAG, &format!("Unable to find pkg={} user={user}: {error}",
                            String::from_utf16_lossy(resource_package)));
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        self.load_drawable(context)
    }

    /// Original Icon.loadDrawable, with the same cache, class and tint state.
    pub fn load_drawable(&self, context: &(impl ResourceContext + ?Sized)) -> Result<Option<Drawable>, CallbackFailure> {
        let loaded = match self.kind() {
            1 | 3 | 5 => {
                let resources = context.icon_resources()?;
                let bitmap = if self.kind() == 3 { self.data_bitmap()? } else { self.bitmap()? };
                Some(icon_bitmap_drawable(resources.as_ref(), bitmap, self.kind() == 5)?)
            }
            2 => self.load_resource_drawable(context)?,
            4 | 6 => match self.open_local_icon_stream()? {
                Some(stream) => {
                    let resources = context.icon_resources()?;
                    let bitmap = super::Bitmap::decode_file_input_stream(&stream, None)?;
                    Some(icon_bitmap_drawable(resources.as_ref(), bitmap, self.kind() == 6)?)
                }
                None => None,
            },
            _ => None,
        };
        if let Some(image) = loaded.as_ref() {
            if self.tint.is_some() || !matches!(self.blend_mode, Some(BlendMode::SrcIn)) {
                apply_tint(image, self)?;
            }
        }
        Ok(loaded)
    }

    fn open_local_icon_stream(&self) -> Result<Option<FileInputStream>, CallbackFailure> {
        let spelling = self.uri_string()?.ok_or_else(throwable::null_pointer_failure)?;
        let uri = crate::native_uri::Uri::parse(spelling);
        let scheme = uri.scheme().unwrap_or_default();
        if scheme.iter().copied().eq("content".encode_utf16()) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Icon content URI requires ContentResolver.openTypedAssetFileDescriptor")));
        }
        let is_file = scheme.iter().copied().eq("file".encode_utf16());
        let opened = (|| {
            let decoded;
            let path = if is_file {
                let path = uri.encoded_path().ok_or_else(throwable::null_pointer_failure)?;
                decoded = crate::native_uri::decode_utf16(&path)
                    .map_err(|error| CallbackFailure::new(std::io::Error::other(error)))?;
                decoded.as_slice()
            } else { spelling };
            FileInputStream::open(path).map_err(crate::native_bitmap::file_failure)
        })();
        match opened {
            Ok(stream) => Ok(Some(stream)),
            Err(error) if throwable::has_catch_membership(&error, if is_file { CatchMembership::Exception }
                else { CatchMembership::FileNotFound }) => {
                log::warning(MAIN, TAG, &format!("Unable to load image from {}: {}: {error}",
                    if is_file { "URI" } else { "path" }, String::from_utf16_lossy(spelling)));
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn load_resource_drawable(&self, context: &(impl ResourceContext + ?Sized)) -> Result<Option<Drawable>, CallbackFailure> {
        let package = self.resource_package()?;
        let id = self.resource_id()? as u32;
        if self.cached_resources().is_none() {
            let resolved = resolve_package(package, context)?;
            let resources = if resolved == "android" {
                Resources::system()
            } else {
                match context.icon_package_resources(&resolved) {
                    Ok(resources) => resources,
                    Err(error) if throwable::has_catch_membership(&error, CatchMembership::NameNotFound) => {
                        let icon = String::from_utf16_lossy(&self.description()?);
                        log::error(MAIN, TAG, &format!("Unable to find pkg={resolved} for icon {icon}: {error}"));
                        return Ok(None);
                    }
                    Err(error) => return Err(error),
                }
            };
            self.set_resources(resources);
        }
        let resources = self.cached_resources().expect("Icon Resources assigned before load");
        let loaded = (|| {
            let theme = context.icon_theme()?;
            let Some(image) = resources.drawable_for_density(id, 0, theme.as_ref())? else { return Ok(None); };
            fix_bitmap_size(&resources, image).map(Some)
        })();
        match loaded {
            Err(error) if throwable::borrowed_readout(&error).is_some_and(|view| view.operations.runtime_exception) => {
                let package = package.map_or_else(|| "null".into(), String::from_utf16_lossy);
                log::error(MAIN, TAG, &format!("Unable to load resource 0x{id:08x} from pkg={package}: {error}"));
                Ok(None)
            }
            value => value,
        }
    }

    fn cached_resources(&self) -> Option<Resources> {
        self.resources.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    fn set_resources(&self, resources: Resources) {
        // Java assigns after the lookup; no resource/Package operation runs under this field lock.
        let old = self.resources.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(resources);
        drop(old);
    }
}

fn resolve_package(package: Option<&[u16]>, context: &(impl ResourceContext + ?Sized)) -> Result<String, CallbackFailure> {
    package.filter(|name| !name.is_empty()).map_or_else(|| context.icon_package_name(),
        |name| Ok(String::from_utf16_lossy(name)))
}

fn fix_bitmap_size(resources: &Resources, image: Drawable) -> Result<Drawable, CallbackFailure> {
    let original = unsafe { sdk::acquire(image.as_reference()) }?;
    let handle = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
    let drawable = unsafe { drawable::borrow_instance(handle) };
    if !drawable.is_bitmap_drawable()? { return Ok(image); }
    bitmap_drawable(Some(resources), scale_bitmap(drawable.bitmap_drawable_bitmap())?)
}

fn scale_bitmap(mut bitmap: Option<Arc<super::Bitmap>>) -> Result<Option<Arc<super::Bitmap>>, CallbackFailure> {
    if let Some(current) = bitmap.as_ref() {
        let max = crate::native_render_node::RecordingCanvas::max_bitmap_size()?;
        if current.byte_count()? > max {
            let width = current.get_width()?;
            let height = current.get_height()?;
            let bytes_per_pixel = current.row_bytes()? / width;
            let max_pixels = max / bytes_per_pixel;
            let ratio = width as f32 / height as f32;
            let max_height = (f64::from(max_pixels as f32 / ratio).sqrt()) as i32;
            let max_width = (max_height as f32 * ratio) as i32;
            if width > max_width || height > max_height {
                let scale = (max_width as f32 / width as f32).min(max_height as f32 / height as f32);
                let width = ((width as f32) * scale) as i32;
                let height = ((height as f32) * scale) as i32;
                bitmap = Some(current.scaled_with_filter(width.max(1), height.max(1), true)?);
            }
        }
    }
    Ok(bitmap)
}

fn bitmap_drawable(resources: Option<&Resources>, bitmap: Option<Arc<super::Bitmap>>)
    -> Result<Drawable, CallbackFailure> {
    let instance = drawable::bitmap_instance_for_resources(resources, bitmap)?;
    let original = Arc::new(Mutex::new(instance));
    Ok(Drawable::from_value(unsafe { native_drawable_client::class_abi::DrawableValue::from_owner(sdk::reference(&original)) }))
}

fn icon_bitmap_drawable(resources: Option<&Resources>, bitmap: Option<Arc<super::Bitmap>>, adaptive: bool)
    -> Result<Drawable, CallbackFailure> {
    let drawable = bitmap_drawable(resources, scale_bitmap(bitmap)?)?;
    if !adaptive { return Ok(drawable); }
    let adaptive = unsafe { sdk::adaptive_icon([None, Some(drawable.as_reference()), None]) }?;
    Ok(Drawable::from_value(unsafe {
        native_drawable_client::class_abi::DrawableValue::from_owner(sdk::reference(&adaptive))
    }))
}

fn apply_tint(image: &Drawable, icon: &Icon) -> Result<(), CallbackFailure> {
    let original = unsafe { sdk::acquire(image.as_reference()) }?;
    let handle = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
    let drawable = unsafe { drawable::borrow_instance(handle) };
    drawable.mutate()?;
    let tint = icon.tint.as_ref().map(|tint| unsafe {
        native_color_state_list_client::ColorStateList::from_borrowed_handle(NonNull::from(tint.as_ref()).cast())
    });
    drawable.set_tint_list(tint)?;
    drawable.set_tint_blend_mode(icon.blend_mode.map(BlendMode::value))
}
