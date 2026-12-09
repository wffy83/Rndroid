// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/SplashScreenView.java
// Copyright (C) 2020 The Android Open Source Project

//! Original SplashScreenView.Builder.build and the @hide field accessors Shell uses.
//! Built over the inflater, after the class owner that the inflater constructs.
#![deny(missing_docs)]
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_splash_screen_view::{with_splash, SplashScreenView};
use crate::native_view::{ConstructorResources, ViewObject, ViewReference};
use std::ffi::c_void;
mod r { include!(concat!(env!("OUT_DIR"), "/splash_screen_view_ids.rs")); }

fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

/// Builder inputs used by Shell's SplashscreenContentDrawer.fillViewWithIcon.
#[repr(C)]
pub struct BuilderParams {
    /// setBackgroundColor.
    pub background_color: i32,
    /// Nullable setOverlayDrawable.
    pub overlay: *const Reference,
    /// setIconSize.
    pub icon_size: i32,
    /// Nullable setIconBackground.
    pub icon_background: *const Reference,
    /// Nullable setCenterViewDrawable.
    pub center_drawable: *const Reference,
    /// Whether the center drawable is a SplashScreenView.IconAnimateListener.
    pub center_animate_listener: bool,
    /// Nullable setBrandingDrawable drawable.
    pub branding: *const Reference,
    /// setBrandingDrawable width.
    pub branding_width: i32,
    /// setBrandingDrawable height.
    pub branding_height: i32,
    /// setAllowHandleSolidColor.
    pub allow_handle_solid_color: bool,
}

fn finished(value: Result<(), CallbackFailure>) -> *mut c_void {
    value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original Builder.build: LayoutInflater.from(mContext).inflate(R.layout.splash_screen_view,
/// null, false), then the builder fields.
/// # Safety
/// context is the Builder's live constructor Context argument; params' references are
/// live; output receives one owned View API result.
// API: M:android.window.SplashScreenView.Builder#build()
#[no_mangle]
pub unsafe extern "C" fn native_splash_screen_view_sdk_build(context: *const crate::native_view::object_abi::ConstructorContext,
    params: *const BuilderParams, output: *mut crate::native_view::object_abi::Object) -> *mut c_void {
    finished((|| {
        let params = params.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let arguments = crate::native_view::constructor_context::arguments(context)?;
        let reference = arguments.context.layout_inflater_reference()?;
        let inflater = crate::native_layout_inflater::LayoutInflaterReference::from_borrowed_reference(&reference)
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let ids = ConstructorResources::framework();
        let root = inflater.inflate(r::SPLASH_SCREEN_VIEW, None, false, &ids)?;
        with_splash(&root, |view| build(view, &root, params))?;
        output.write(crate::native_view::object_owner::result(root));
        Ok(())
    })())
}

unsafe fn build(view: &SplashScreenView, root: &ViewReference, params: &BuilderParams)
    -> Result<(), CallbackFailure> {
    {
        let source = root;
        view.fields().init_background_color = params.background_color;
        let acquire = |value: *const Reference| value.as_ref()
            .map(|value| crate::native_graphics_drawable::sdk::acquire(value)).transpose();
        match acquire(params.overlay)? {
            Some(overlay) => view.inherited_view().set_background_drawable(Some(overlay))?,
            None => view.inherited_view().set_background_color(params.background_color as u32)?,
        }
        let branding = source.find_view_by_id(r::SPLASHSCREEN_BRANDING_VIEW as i32)?;
        view.fields().branding_image_view = branding.clone();
        let mut has_icon = false;
        if params.center_animate_listener {
            return Err(unpaired("SplashScreenView animated-icon SurfaceView/IconAnimateListener is not paired"));
        } else if params.icon_size != 0 {
            let image = source.find_view_by_id(r::SPLASHSCREEN_ICON_VIEW as i32)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let layout = image.view().layout_params().and_then(|params| params.group_parameters().cloned())
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            layout.base().set_width(params.icon_size);
            layout.base().set_height(params.icon_size);
            image.view().set_layout_params(Some(layout))?;
            let object = image.allocation()?;
            let image_view = object.image_view_superclass()
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            if let Some(icon) = acquire(params.center_drawable)? {
                image_view.set_image_drawable_super(Some(icon))?;
            }
            if let Some(background) = acquire(params.icon_background)? {
                image.view().set_background_drawable(Some(background))?;
            }
            has_icon = true;
            view.fields().icon_view = Some(image);
        }
        if !params.overlay.is_null() || (!has_icon && !params.allow_handle_solid_color) {
            view.fields().not_copyable = true;
        }
        let branding = branding.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if params.branding_height > 0 && params.branding_width > 0 && !params.branding.is_null() {
            return Err(unpaired("SplashScreenView branding image is not paired"));
        }
        branding.view().set_visibility(8)?;
        Ok(())
    }
}

/// Original getInitBackgroundColor.
/// # Safety
/// view is a live View API Reference.
// API: M:android.window.SplashScreenView#getInitBackgroundColor()
#[no_mangle]
pub unsafe extern "C" fn native_splash_screen_view_sdk_init_background_color(view: *const Reference,
    output: *mut i32) -> *mut c_void {
    finished((|| {
        let view = crate::native_view::acquire_view_reference(view)?;
        output.write(with_splash(&view, |view| Ok(view.fields().init_background_color))?);
        Ok(())
    })())
}

/// Original setNotCopyable / isCopyable / onCopied field operations: 0 sets
/// not-copyable, 1 reads isCopyable into output, 2 is onCopied.
/// # Safety
/// view is a live View API Reference; output is writable.
// API: M:android.window.SplashScreenView#setNotCopyable(), M:android.window.SplashScreenView#isCopyable(), M:android.window.SplashScreenView#onCopied()
#[no_mangle]
pub unsafe extern "C" fn native_splash_screen_view_sdk_copy_state(view: *const Reference, operation: i32,
    output: *mut bool) -> *mut c_void {
    finished((|| {
        let view = crate::native_view::acquire_view_reference(view)?;
        with_splash(&view, |view| {
            let mut fields = view.fields();
            match operation {
                0 => fields.not_copyable = true,
                1 => output.write(!fields.not_copyable),
                // mSurfaceView is null on every paired path, so onCopied only marks.
                2 => fields.is_copied = true,
                _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
            }
            Ok(())
        })
    })())
}
