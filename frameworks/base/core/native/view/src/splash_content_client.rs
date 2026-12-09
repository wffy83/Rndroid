// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SDK result of the original Shell SplashScreenView builder.
use super::{AttachAction, ConstructorContext, View, ViewResult};
use native_application_abi::{Reference, SharedReference};
use native_drawable_client::Drawable;
use native_handler_runtime::{CallbackFailure, Handler, LooperError};
use std::{ffi::c_void, mem::MaybeUninit, ptr};

/// The builder inputs used by Shell's original starting-window content drawer.
pub struct SplashContentParams<'a> {
    /// Background color from the actual splash theme.
    pub background_color: i32,
    /// Original nullable window overlay.
    pub overlay: Option<&'a Drawable>,
    /// Original resolved icon size.
    pub icon_size: i32,
    /// Original nullable icon background.
    pub icon_background: Option<&'a Drawable>,
    /// Original nullable center drawable.
    pub center_drawable: Option<&'a Drawable>,
    /// Original nullable branding drawable.
    pub branding: Option<&'a Drawable>,
    /// Original resolved branding bounds.
    pub branding_size: [i32; 2],
    /// Whether the original builder accepts a solid-color background.
    pub allow_handle_solid_color: bool,
}

#[repr(C)]
struct BuilderParams {
    background_color: i32,
    overlay: *const Reference,
    icon_size: i32,
    icon_background: *const Reference,
    center_drawable: *const Reference,
    center_animate_listener: bool,
    branding: *const Reference,
    branding_width: i32,
    branding_height: i32,
    allow_handle_solid_color: bool,
}

/// Retains the actual detached starting content while Shell hands it from the
/// drawing worker to the existing splash Handler. Use stays on that Handler.
#[derive(Clone)]
pub struct SplashContent {
    view: SharedReference,
    owner: Handler,
    // Inflated Views refer to the package Context behind its cached inflater.
    // Retain that exact Context through the handoff and release it after the View.
    _context: SharedReference,
}

impl SplashContent {
    /// Invokes the original builder and retains its detached result for the
    /// splash Handler selected by the starting-window creator.
    pub fn build(context: &ConstructorContext, params: &SplashContentParams<'_>, owner: Handler)
        -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_splash_screen_view_sdk_build(context: *const ConstructorContext,
                params: *const BuilderParams, output: *mut super::ViewObjectResult) -> *mut c_void;
        }
        fn reference(drawable: Option<&Drawable>) -> *const Reference {
            drawable.map_or(ptr::null(), |value| value.as_reference())
        }

        let params = BuilderParams {
            background_color: params.background_color,
            overlay: reference(params.overlay),
            icon_size: params.icon_size,
            icon_background: reference(params.icon_background),
            center_drawable: reference(params.center_drawable),
            center_animate_listener: false,
            branding: reference(params.branding),
            branding_width: params.branding_size[0],
            branding_height: params.branding_size[1],
            allow_handle_solid_color: params.allow_handle_solid_color,
        };
        let mut output = MaybeUninit::uninit();
        let failure = unsafe { native_splash_screen_view_sdk_build(context, &params, output.as_mut_ptr()) };
        unsafe { super::result(failure) }?;
        let result = ViewResult::from_owned(unsafe { output.assume_init() });
        if result.view().is_attached_to_window()? {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        let view = unsafe { SharedReference::from_owned(result.view().as_reference().clone()) };
        let context = context.shared_callback_source();
        Ok(Self { view, owner, _context: context })
    }

    /// Registers an attach action on the selected splash Handler.
    pub fn add_attach_action<T: AttachAction + Send + Sync>(&self, action: T)
        -> Result<(), CallbackFailure> {
        self.with_view(|view| view.add_splash_attach_action(action))
    }

    /// Borrows this same View on its splash Handler through the synchronous call.
    pub fn with_view<R>(&self, call: impl FnOnce(&View<'_>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        if !self.owner.is_current_thread() {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        let view = View::issue(self.view.as_reference().clone(), self);
        if view.handler()?.is_some_and(|handler| !handler.is_current_thread()) {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        call(&view)
    }
}
