// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/SplashScreenView.java
// Copyright (C) 2020 The Android Open Source Project

//! Original android.window.SplashScreenView (a FrameLayout subclass) and its @hide
//! Builder.build, as used by Shell's splash-screen starting window. The animated-icon
//! SurfaceView/SurfaceControlViewHost, parceled copy to the client and branding-image
//! layout branches are not paired; their surface fields therefore stay null, which
//! makes the original onDetachedFromWindow release a no-op beyond its ViewGroup super.
#![deny(missing_docs)]
use crate::native_frame_layout::FrameLayout;
use native_handler_runtime::CallbackFailure;
use crate::native_view::{ConstructorResources, View, ViewContext, ViewGroup, ViewObject, ViewReference};
use std::{ffi::c_void, sync::{Arc, Mutex}};

/// Original instance fields reached by the paired Builder and Shell paths.
#[derive(Default)]
pub struct Fields {
    /// mNotCopyable.
    pub not_copyable: bool,
    /// mIsCopied.
    pub is_copied: bool,
    /// mInitBackgroundColor.
    pub init_background_color: i32,
    /// mIconView.
    pub icon_view: Option<ViewReference>,
    /// mBrandingImageView.
    pub branding_image_view: Option<ViewReference>,
}

/// The same original FrameLayout subclass allocation.
pub struct SplashScreenView { frame: Arc<FrameLayout>, fields: Mutex<Fields> }

fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

impl SplashScreenView {
    /// Original SplashScreenView(Context, AttributeSet), from the inflater.
    /// # Safety
    /// Same Context/parser/declaring source live on the inflating owner until return.
    pub unsafe fn new_xml(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        parser: &mut native_system_resources_client::XmlResourceParser, source: u32)
        -> Result<Arc<Self>, CallbackFailure> {
        let frame = FrameLayout::new_styled_xml(context, crate::native_view::declaration_name!("android.window.SplashScreenView"),
            ids, parser, source)?;
        let actual = Arc::new(Self { frame, fields: Mutex::new(Fields::default()) });
        let allocation: Arc<dyn ViewObject> = actual.clone();
        actual.inherited_view().bind_allocation(&allocation);
        Ok(actual)
    }
    /// The same allocation's fields, for its Builder and accessors.
    pub fn fields(&self) -> std::sync::MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl ViewObject for SplashScreenView {
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.FrameLayout")
    }
    fn should_delay_child_pressed_state_super(&self) -> bool { false }
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.window.SplashScreenView"))
    }
    fn inherited_view(&self) -> Arc<View> { self.frame.inherited_view() }
    fn inherited_group(&self) -> Option<Arc<ViewGroup>> { self.frame.inherited_group() }
    fn group_layout(&self) -> Option<&dyn crate::native_view::ViewGroupLayout> { self.frame.group_layout() }
    fn frame_layout_superclass(&self) -> Option<&FrameLayout> {
        self.frame.frame_layout_superclass()
    }
    unsafe fn on_measure(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        self.frame.on_measure(width, height)
    }
    unsafe fn on_measure_in_read(&self, width: i32, height: i32, source: &crate::native_view::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> { self.frame.on_measure_in_read(width, height, source) }
    unsafe fn measure_child_with_margins_in_read(&self, child: &crate::native_view::ViewReadLoan<'_>,
        spec: [i32; 2], used: [i32; 2]) -> Result<(), CallbackFailure> {
        self.frame.measure_child_with_margins_in_read(child, spec, used)
    }
    /// Original onLayout: super, then the branding-image margin adjustment.
    unsafe fn on_layout(&self, changed: bool, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<(), CallbackFailure> {
        self.frame.on_layout(changed, left, top, right, bottom)?;
        let (branding, icon) = {
            let fields = self.fields();
            (fields.branding_image_view.clone(), fields.icon_view.clone())
        };
        let branding = branding.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let branding_height = branding.view().height();
        if branding_height == 0 || icon.is_none() { return Ok(()); }
        if branding.view().visibility() != 0 { return Ok(()); }
        Err(unpaired("SplashScreenView visible branding-image margin adjustment is not paired"))
    }
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> { self.frame.on_finish_inflate() }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> { self.frame.resolve_layout_params() }
    fn resolve_layout_params_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.frame.resolve_layout_params_in_read(read)
    }
    fn has_transient_state(&self) -> bool { self.frame.has_transient_state() }
    fn on_set_alpha(&self, alpha: i32) -> Result<bool, CallbackFailure> { self.frame.on_set_alpha(alpha) }
    fn splash_screen_view(&self) -> Option<&(dyn std::any::Any + Send + Sync)> { Some(self) }
    unsafe fn invalidate_drawable(&self, who: *const c_void) -> Result<(), CallbackFailure> {
        self.frame.invalidate_drawable(who)
    }
}


/// Runs `body` on the same SplashScreenView allocation, retained through the call.
/// # Safety
/// view is a live View reference used on its original owner.
pub unsafe fn with_splash<R>(view: &ViewReference, body: impl FnOnce(&SplashScreenView) -> Result<R, CallbackFailure>)
    -> Result<R, CallbackFailure> {
    let allocation = view.allocation()?;
    let splash = allocation.splash_screen_view().and_then(|any| any.downcast_ref::<SplashScreenView>())
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    body(splash)
}
