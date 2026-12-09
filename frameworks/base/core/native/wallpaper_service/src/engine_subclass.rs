// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original APP Engine subclass over its constructor-issued Framework
//! superclass. This resident class owns the foreign object and its code lease;
//! the superclass's inward virtual binding is weak and owns no APP authority.
use crate::native_wallpaper_service::{engine_object::Engine, wrappers::{EngineObject, EngineWrapper}};
use native_application_abi::SourceLease;
use native_handler_runtime::CallbackFailure;
use native_wallpaper_service_sdk::EngineSubclassReference;
use std::{ffi::c_void, sync::Arc};

pub(crate) trait EngineCallbacks: Send + Sync {
    fn on_create(&self) -> Result<(), CallbackFailure>;
    fn on_destroy(&self) -> Result<(), CallbackFailure>;
    fn on_surface_created(&self) -> Result<(), CallbackFailure>;
    fn on_surface_changed(&self, format: i32, width: i32, height: i32)
        -> Result<(), CallbackFailure>;
    fn on_surface_destroyed(&self) -> Result<(), CallbackFailure>;
    fn on_surface_redraw_needed(&self) -> Result<(), CallbackFailure>;
    fn on_offsets_changed(&self, x: f32, y: f32, x_step: f32, y_step: f32,
        x_pixels: i32, y_pixels: i32) -> Result<(), CallbackFailure>;
    fn should_zoom_out_wallpaper(&self) -> bool;
    fn should_wait_for_engine_shown(&self) -> bool;
    fn supports_local_color_extraction(&self) -> bool;
}

struct Subclass {
    // Foreign references retire first, inside resident Frame code. The image
    // lease is last even if either foreign release reenters another owner.
    fields: EngineSubclassReference,
    engine: Arc<Engine>,
    source: SourceLease,
}
// Rejected constructor outputs also release their foreign class fields before
// the image lease. Do not rely on parameter/local-variable drop ordering.
struct Adoption {
    fields: EngineSubclassReference,
    source: SourceLease,
}

/// Adopts the actual constructor-issued superclass and the APP callback
/// object together. AT has already validated every foreign callback address
/// against this same image; the Frame owner validates its own issuer here.
/// No main-thread Rc is borrowed or moved onto the engine worker.
pub fn adopt_engine_subclass(fields: EngineSubclassReference, source: SourceLease)
    -> Result<Arc<dyn EngineObject>, CallbackFailure> {
    let incoming = Adoption { fields, source };
    let engine = (|| {
        if incoming.fields.struct_size as usize != std::mem::size_of::<EngineSubclassReference>()
            || incoming.fields.reserved != 0 || incoming.fields.object.as_ptr().is_null() {
            return Err(boundary("Wallpaper Engine subclass receipt is invalid"));
        }
        unsafe { crate::native_wallpaper_service::sdk_owner::engine_from_borrowed_reference(incoming.fields.superclass.as_reference()) }
    })().map_err(|failure| {
        failure
    })?;
    let Adoption { fields, source } = incoming;
    let object = Arc::new(Subclass { fields, engine: engine.clone(), source });
    let callback: Arc<dyn EngineCallbacks> = object.clone();
    engine.bind_subclass(&callback);
    Ok(object)
}

impl Subclass {
    fn result(&self, result: *mut c_void) -> Result<(), CallbackFailure> {
        if result.is_null() { return Ok(()); }
        let original = unsafe { CallbackFailure::from_owned_handle(result) };
        // The failure may release a foreign Throwable after returning through
        // Handler/Binder. Keep the same independent image root through that
        // completion without creating a resident Service/self ownership ring.
        Err(original)
    }
}
impl EngineCallbacks for Subclass {
    fn on_create(&self) -> Result<(), CallbackFailure> {
        let holder = crate::native_wallpaper_service::sdk_owner::holder_reference(&self.engine);
        self.result(unsafe { (self.fields.on_create)(self.fields.object.as_ptr(), &holder) })
    }
    fn on_destroy(&self) -> Result<(), CallbackFailure> {
        self.result(unsafe { (self.fields.on_destroy)(self.fields.object.as_ptr()) })
    }
    fn on_surface_created(&self) -> Result<(), CallbackFailure> {
        let holder = crate::native_wallpaper_service::sdk_owner::holder_reference(&self.engine);
        self.result(unsafe { (self.fields.on_surface_created)(self.fields.object.as_ptr(), &holder) })
    }
    fn on_surface_changed(&self, format: i32, width: i32, height: i32)
        -> Result<(), CallbackFailure> {
        let holder = crate::native_wallpaper_service::sdk_owner::holder_reference(&self.engine);
        self.result(unsafe { (self.fields.on_surface_changed)(self.fields.object.as_ptr(),
            &holder, format, width, height) })
    }
    fn on_surface_destroyed(&self) -> Result<(), CallbackFailure> {
        let holder = crate::native_wallpaper_service::sdk_owner::holder_reference(&self.engine);
        self.result(unsafe { (self.fields.on_surface_destroyed)(self.fields.object.as_ptr(), &holder) })
    }
    fn on_surface_redraw_needed(&self) -> Result<(), CallbackFailure> {
        let holder = crate::native_wallpaper_service::sdk_owner::holder_reference(&self.engine);
        self.result(unsafe { (self.fields.on_surface_redraw_needed)(self.fields.object.as_ptr(), &holder) })
    }
    fn on_offsets_changed(&self, x: f32, y: f32, x_step: f32, y_step: f32,
        x_pixels: i32, y_pixels: i32) -> Result<(), CallbackFailure> {
        self.result(unsafe { (self.fields.on_offsets_changed)(self.fields.object.as_ptr(),
            x, y, x_step, y_step, x_pixels, y_pixels) })
    }
    fn should_zoom_out_wallpaper(&self) -> bool {
        unsafe { (self.fields.should_zoom_out_wallpaper)(self.fields.object.as_ptr()) }
    }
    fn should_wait_for_engine_shown(&self) -> bool {
        unsafe { (self.fields.should_wait_for_engine_shown)(self.fields.object.as_ptr()) }
    }
    fn supports_local_color_extraction(&self) -> bool {
        unsafe { (self.fields.supports_local_color_extraction)(self.fields.object.as_ptr()) }
    }
}
impl EngineObject for Subclass {
    fn destroyed(&self) -> bool { self.engine.destroyed() }
    fn visible(&self) -> bool { self.engine.visible() }
    fn attach(&self, wrapper: &Arc<EngineWrapper>) -> Result<(), CallbackFailure> {
        self.engine.attach(wrapper)
    }
    fn update_surface(&self, force_relayout: bool, force_report: bool, redraw: bool)
        -> Result<(), CallbackFailure> {
        self.engine.update_surface(force_relayout, force_report, redraw)
    }
    fn detach(&self) -> Result<(), CallbackFailure> { self.engine.detach() }
    fn desired_size_changed(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        self.engine.desired_size_changed(width, height)
    }
    fn display_padding_changed(&self, padding: Option<crate::native_wallpaper_service::Rectangle>) -> Result<(), CallbackFailure> {
        self.engine.display_padding_changed(padding)
    }
    fn visibility_changed(&self, visible: bool) -> Result<(), CallbackFailure> {
        self.engine.visibility_changed(visible)
    }
    fn screen_turning_on_changed(&self, turning_on: bool) -> Result<(), CallbackFailure> {
        self.engine.screen_turning_on_changed(turning_on)
    }
    fn ambient_mode_changed(&self, ambient: bool, duration: i64) -> Result<(), CallbackFailure> {
        self.engine.ambient_mode_changed(ambient, duration)
    }
    fn dispatch_wallpaper_command(&self, action: Option<Vec<u16>>, x: i32, y: i32,
        z: i32, extras: Option<native_bundle_object_client::Bundle>) -> Result<(), CallbackFailure> {
        self.engine.dispatch_wallpaper_command(action, x, y, z, extras)
    }
    fn compute_colors(&self) -> Result<Option<Arc<crate::native_wallpaper_colors::WallpaperColors>>, CallbackFailure> {
        // ImageWallpaper's CanvasEngine does not override the original
        // Engine.onComputeColors, whose implementation returns null.
        Ok(None)
    }
    fn set_primary_colors(&self, colors: Option<Arc<crate::native_wallpaper_colors::WallpaperColors>>)
        -> Result<(), CallbackFailure> {
        self.engine.set_primary_color_hints(colors.as_ref().map(|colors| colors.hints()))
    }
    fn set_zoom(&self, value: f32) -> Result<(), CallbackFailure> { self.engine.set_zoom(value) }
    fn update_dimming(&self, value: f32) -> Result<(), CallbackFailure> {
        self.engine.update_dimming(value)
    }
    fn wallpaper_flags_changed(&self, which: i32) -> Result<(), CallbackFailure> {
        self.engine.wallpaper_flags_changed(which)
    }
    fn resized(&self, configuration: Option<Arc<crate::native_configuration::MergedConfiguration>>,
        report_draw: bool) -> Result<(), CallbackFailure> {
        if let Some(configuration) = configuration {
            self.engine.merged_configuration.set_to_owned(&configuration, false)?;
        }
        self.engine.update_surface(true, false, report_draw)
    }
    fn after_resize(&self) -> Result<(), CallbackFailure> {
        self.engine.do_offsets_changed(true)?;
        self.engine.scale_and_crop_screenshot()
    }
    fn do_offsets_changed(&self, always: bool) -> Result<(), CallbackFailure> {
        self.engine.do_offsets_changed(always)
    }
    fn do_command(&self, command: &crate::native_wallpaper_service::engine_window::WallpaperCommand) -> Result<(), CallbackFailure> {
        self.engine.do_command(command)
    }
    fn dispatch_touch(&self, event: &Arc<crate::native_motion_event::MotionEvent>) -> Result<(), CallbackFailure> {
        self.engine.dispatch_touch(event)
    }
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
