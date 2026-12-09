// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK representation of the allocating Framework classes. The
//! references below retain those SAME fields; no APP state or surface/size
//! snapshot is introduced by these public getters.
use crate::native_wallpaper_service::wrappers::WallpaperService;
use crate::native_wallpaper_service::engine_object::Engine;
use native_application_abi::{Reference, SharedReference};
use crate::native_base_surface_holder::BaseSurfaceHolder;
use native_handler_runtime::CallbackFailure;
use crate::native_surface::SurfaceRecording;
use crate::native_surface::Surface;
use native_wallpaper_service_sdk::{WallpaperServiceReference, SurfaceHolderReference,
    SurfaceReference, CanvasReference, RectReference, EngineReference};
use std::{ffi::c_void, sync::{Arc, Mutex}};
use binder::unstable_api::{AIBinder, AsNative};

extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }

fn output_result(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

// API: C:android.service.wallpaper.WallpaperService#<init>()
unsafe extern "C" fn service_retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<WallpaperService>());
}
// API: C:android.service.wallpaper.WallpaperService#<init>()
unsafe extern "C" fn service_release(data: *const c_void) {
    Arc::decrement_strong_count(data.cast::<WallpaperService>());
}
/// Adopts only a reference issued by this actual constructor owner. It never
/// interprets another Reference's opaque payload as a WallpaperService.
/// # Safety
/// reference is a live, borrowed constructor capability during this retain.
pub unsafe fn from_borrowed_reference(reference: &Reference)
    -> Result<Arc<WallpaperService>, CallbackFailure> {
    if !reference.has_class(SERVICE_REFERENCE_CLASS.identity()) {
        return Err(boundary("WallpaperService constructor Reference has another issuer"));
    }
    service_retain(reference.as_ptr());
    Ok(Arc::from_raw(reference.as_ptr().cast()))
}
fn service_reference(service: &Arc<WallpaperService>) -> WallpaperServiceReference {
    WallpaperServiceReference {
        object: unsafe { SharedReference::from_owned(Reference::from_class_parts(
            Arc::into_raw(service.clone()).cast(), service_retain, service_release, SERVICE_REFERENCE_CLASS.identity())) },
        on_create: service_on_create, on_destroy: service_on_destroy,
        on_bind: service_on_bind, provide_engine_looper: service_provide_engine_looper,
    }
}
/// Allocates the original WallpaperService superclass before APP final fields.
/// # Safety
/// output is writable and uninitialized; success writes it exactly once.
#[no_mangle]
// API: C:android.service.wallpaper.WallpaperService#<init>()
pub unsafe extern "C" fn native_wallpaper_service_sdk_new(output: *mut WallpaperServiceReference)
    -> *mut c_void {
    output_result((|| {
        output.write(service_reference(&WallpaperService::new()?));
        Ok(())
    })())
}
// API: M:android.app.Service#onCreate()
unsafe extern "C" fn service_on_create(data: *const c_void) -> *mut c_void {
    output_result((*data.cast::<WallpaperService>()).on_create())
}
// API: M:android.app.Service#onDestroy()
unsafe extern "C" fn service_on_destroy(data: *const c_void) -> *mut c_void {
    output_result((*data.cast::<WallpaperService>()).on_destroy())
}
// API: M:android.service.wallpaper.WallpaperService#onBind(android.content.Intent)
unsafe extern "C" fn service_on_bind(data: *const c_void, output: *mut *mut c_void) -> *mut c_void {
    // Borrow the constructor's same Arc for this synchronous issuance. The
    // returned peer separately owns its actual ServiceRecord source lease.
    let service = std::mem::ManuallyDrop::new(Arc::from_raw(data.cast::<WallpaperService>()));
    output_result((|| {
        let binder = service.on_bind()?;
        let raw = binder.as_native().cast_mut();
        AIBinder_incStrong(raw);
        output.write(raw.cast());
        Ok(())
    })())
}
// API: M:android.service.wallpaper.WallpaperService#onProvideEngineLooper()
unsafe extern "C" fn service_provide_engine_looper(data: *const c_void,
    output: *mut *const c_void) -> *mut c_void {
    output_result((|| {
        output.write((*data.cast::<WallpaperService>()).default_engine_looper()?
            .into_owned_native_handle());
        Ok(())
    })())
}

// API: C:android.service.wallpaper.WallpaperService.Engine#<init>()
unsafe extern "C" fn engine_retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Engine>());
}
// API: C:android.service.wallpaper.WallpaperService.Engine#<init>()
unsafe extern "C" fn engine_release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Engine>()));
}
pub(crate) unsafe fn engine_from_borrowed_reference(reference: &Reference)
    -> Result<Arc<Engine>, CallbackFailure> {
    if !is_engine_reference_issued(reference) {
        return Err(boundary("Wallpaper Engine superclass Reference has another constructor issuer"));
    }
    engine_retain(reference.as_ptr());
    Ok(Arc::from_raw(reference.as_ptr().cast()))
}
/// Constructor provenance only; this never borrows or interprets APP storage.
/// AT uses it before retiring a returned superclass on image rejection.
pub fn is_engine_reference_issued(reference: &Reference) -> bool {
    reference.has_class(ENGINE_REFERENCE_CLASS.identity())
}
fn engine_reference(engine: Arc<Engine>) -> EngineReference {
    EngineReference {
        object: unsafe { native_application_abi::SharedReference::from_owned(
            Reference::from_class_parts(Arc::into_raw(engine).cast(), engine_retain, engine_release, ENGINE_REFERENCE_CLASS.identity())) },
        set_fixed_size_allowed: engine_fixed_size, set_show_for_all_users: engine_show_for_all,
        set_offset_notifications_enabled: engine_offset_notifications,
        display_context: engine_display_context, surface_holder: engine_holder,
        wallpaper_flags: engine_flags, report_engine_shown: engine_report_shown,
        notify_local_colors_changed: engine_local_colors, retained_service: engine_source,
    }
}
/// Allocates the actual Engine superclass before CanvasEngine's final fields.
/// # Safety
/// service is a live borrowed constructor-issued Reference and output is
/// writable/uninitialized. Error leaves it untouched; success writes once.
#[no_mangle]
// API: C:android.service.wallpaper.WallpaperService.Engine#<init>()
pub unsafe extern "C" fn native_wallpaper_engine_sdk_new(service: *const Reference,
    output: *mut EngineReference) -> *mut c_void {
    output_result((|| {
        let service = service.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let service = from_borrowed_reference(service)?;
        output.write(engine_reference(Engine::construct(&service)?));
        Ok(())
    })())
}
// API: M:android.service.wallpaper.WallpaperService.Engine#setFixedSizeAllowed(boolean)
unsafe extern "C" fn engine_fixed_size(data: *const c_void, allowed: bool) -> *mut c_void {
    (*data.cast::<Engine>()).set_fixed_size_allowed(allowed);
    std::ptr::null_mut()
}
// API: M:android.service.wallpaper.WallpaperService.Engine#setShowForAllUsers(boolean)
unsafe extern "C" fn engine_show_for_all(data: *const c_void, show: bool) -> *mut c_void {
    output_result((*data.cast::<Engine>()).set_show_for_all_users(show))
}
// API: M:android.service.wallpaper.WallpaperService.Engine#setOffsetNotificationsEnabled(boolean)
unsafe extern "C" fn engine_offset_notifications(data: *const c_void, enabled: bool) -> *mut c_void {
    output_result((*data.cast::<Engine>()).set_offset_notifications_enabled(enabled))
}
// API: M:android.service.wallpaper.WallpaperService.Engine#getDisplayContext()
unsafe extern "C" fn engine_display_context(data: *const c_void, present: *mut bool,
    output: *mut native_application_abi::Context) -> *mut c_void {
    let context = (*data.cast::<Engine>()).fields.lock().unwrap().display_context.clone();
    present.write(context.is_some());
    if let Some(context) = context { output.write(context.context_view()); }
    std::ptr::null_mut()
}
// API: M:android.service.wallpaper.WallpaperService.Engine#getSurfaceHolder()
unsafe extern "C" fn engine_holder(data: *const c_void,
    output: *mut SurfaceHolderReference) -> *mut c_void {
    let engine = std::mem::ManuallyDrop::new(Arc::from_raw(data.cast::<Engine>()));
    output.write(holder_reference(&engine));
    std::ptr::null_mut()
}
// API: M:android.service.wallpaper.WallpaperService.Engine#getWallpaperFlags()
unsafe extern "C" fn engine_flags(data: *const c_void, output: *mut i32) -> *mut c_void {
    output_result((|| { output.write((*data.cast::<Engine>()).wallpaper_flags()?); Ok(()) })())
}
// API: M:android.service.wallpaper.WallpaperService.Engine#reportEngineShown(boolean)
unsafe extern "C" fn engine_report_shown(data: *const c_void, wait: bool) -> *mut c_void {
    output_result((*data.cast::<Engine>()).report_engine_shown(wait))
}
// API: M:android.service.wallpaper.WallpaperService.Engine#notifyLocalColorsChanged(java.util.List,java.util.List)
unsafe extern "C" fn engine_local_colors(data: *const c_void, _regions: *const Reference,
    region_count: usize, _colors: *const Reference, color_count: usize) -> *mut c_void {
    // Selected empty loop does not dereference either list, but retains the
    // mandatory original getWallpaperColors/setPrimary tail and its failure.
    output_result((*data.cast::<Engine>()).notify_local_colors_changed(region_count, color_count))
}
// API: M:android.os.Handler#post(Runnable)
unsafe extern "C" fn engine_source(data: *const c_void, output: *mut SharedReference) -> *mut c_void {
    output_result((|| { output.write((*data.cast::<Engine>()).retained_service_shared()?); Ok(()) })())
}

// API: M:android.service.wallpaper.WallpaperService.Engine#getSurfaceHolder()
unsafe extern "C" fn holder_retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<HolderView>());
}
// API: M:android.service.wallpaper.WallpaperService.Engine#getSurfaceHolder()
unsafe extern "C" fn holder_release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<HolderView>()));
}
// Only an allocating-owner SDK view: it retains the same anonymous holder's
// enclosing Engine, not a copied holder or an inward strong Service edge.
struct HolderView { holder: Arc<BaseSurfaceHolder>, _engine: Arc<Engine> }
/// Retains the exact BaseSurfaceHolder and its original enclosing field owner.
pub(crate) fn holder_reference(engine: &Arc<Engine>) -> SurfaceHolderReference {
    let view = Arc::new(HolderView { holder: engine.holder.clone(), _engine: engine.clone() });
    SurfaceHolderReference { object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
        Arc::into_raw(view).cast(), holder_retain, holder_release,
    )) }, set_fixed_size: holder_fixed_size,
        surface: holder_surface, surface_frame: holder_frame }
}
// API: M:android.view.SurfaceHolder#setFixedSize(int,int)
unsafe extern "C" fn holder_fixed_size(data: *const c_void, width: i32, height: i32) -> *mut c_void {
    output_result((*data.cast::<HolderView>()).holder.set_fixed_size_from_subclass(width, height))
}
// API: M:android.view.SurfaceHolder#getSurface()
unsafe extern "C" fn holder_surface(data: *const c_void, output: *mut SurfaceReference) -> *mut c_void {
    output.write(surface_reference((*data.cast::<HolderView>()).holder.surface()));
    std::ptr::null_mut()
}
// API: M:android.view.SurfaceHolder#getSurfaceFrame()
unsafe extern "C" fn holder_frame(data: *const c_void, output: *mut RectReference) -> *mut c_void {
    output.write(rect_reference((*data.cast::<HolderView>()).holder.surface_frame()));
    std::ptr::null_mut()
}

type SharedRect = Mutex<crate::native_rect::Rect>;
// API: M:android.view.SurfaceHolder#getSurfaceFrame()
unsafe extern "C" fn rect_retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<SharedRect>()); }
// API: M:android.view.SurfaceHolder#getSurfaceFrame()
unsafe extern "C" fn rect_release(data: *const c_void) { Arc::decrement_strong_count(data.cast::<SharedRect>()); }
fn rect_reference(rect: &Arc<SharedRect>) -> RectReference {
    RectReference { object: unsafe { Reference::from_class_parts( Arc::into_raw(rect.clone()).cast(),
        rect_retain, rect_release, RECT_REFERENCE_CLASS.identity()) }, width: rect_width, height: rect_height }
}
// API: M:android.graphics.Rect#width()
unsafe extern "C" fn rect_width(data: *const c_void) -> i32 {
    (*data.cast::<SharedRect>()).lock().unwrap().width()
}
// API: M:android.graphics.Rect#height()
unsafe extern "C" fn rect_height(data: *const c_void) -> i32 {
    (*data.cast::<SharedRect>()).lock().unwrap().height()
}

// API: M:android.view.SurfaceHolder#getSurface()
unsafe extern "C" fn surface_retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Surface>()); }
// API: M:android.view.SurfaceHolder#getSurface()
unsafe extern "C" fn surface_release(data: *const c_void) { Arc::decrement_strong_count(data.cast::<Surface>()); }
fn surface_reference(surface: &Arc<Surface>) -> SurfaceReference {
    SurfaceReference { object: unsafe { Reference::from_raw_parts( Arc::into_raw(surface.clone()).cast(),
        surface_retain, surface_release ) }, lock_hardware_canvas: surface_lock,
        unlock_canvas_and_post: surface_post, hwui_destroy: surface_hwui_destroy }
}
// API: M:android.view.Surface#lockHardwareCanvas(), M:android.view.Surface#lockHardwareWideColorGamutCanvas()
unsafe extern "C" fn surface_lock(data: *const c_void, wide_color: bool,
    output: *mut CanvasReference) -> *mut c_void {
    output_result((|| {
        let canvas = (*data.cast::<Surface>()).lock_hardware_canvas(wide_color)?;
        output.write(canvas_reference(canvas));
        Ok(())
    })())
}
// API: M:android.view.Surface#unlockCanvasAndPost(android.graphics.Canvas)
unsafe extern "C" fn surface_post(data: *const c_void, canvas: *const CanvasReference) -> *mut c_void {
    output_result((|| {
        let canvas = canvas.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let original = borrowed_canvas(&canvas.object)?;
        (*data.cast::<Surface>()).unlock_hardware_canvas_and_post(original)
    })())
}
// API: M:android.view.Surface#hwuiDestroy()
unsafe extern "C" fn surface_hwui_destroy(data: *const c_void) -> *mut c_void {
    output_result((*data.cast::<Surface>()).hwui_destroy())
}

// This Arc is only a reference to the original RecordingCanvas (and its node
// lease), not another Canvas state owner. Its original same-identity method
// still determines Surface.unlockCanvasAndPost, not this view's allocation.
// API: M:android.view.Surface#lockHardwareCanvas(), M:android.view.Surface#lockHardwareWideColorGamutCanvas()
unsafe extern "C" fn canvas_retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<SurfaceRecording>());
}
// API: M:android.view.Surface#lockHardwareCanvas(), M:android.view.Surface#lockHardwareWideColorGamutCanvas()
unsafe extern "C" fn canvas_release(data: *const c_void) {
    Arc::decrement_strong_count(data.cast::<SurfaceRecording>());
}
fn canvas_reference(canvas: SurfaceRecording) -> CanvasReference {
    CanvasReference { object: unsafe { Reference::from_class_parts( Arc::into_raw(Arc::new(canvas)).cast(),
        canvas_retain, canvas_release, CANVAS_REFERENCE_CLASS.identity()) }, draw_bitmap: canvas_draw_bitmap }
}
unsafe fn borrowed_canvas(reference: &Reference) -> Result<&SurfaceRecording, CallbackFailure> {
    if !reference.has_class(CANVAS_REFERENCE_CLASS.identity()) {
        return Err(boundary("Surface SDK Canvas has another allocating issuer"));
    }
    Ok(&*reference.as_ptr().cast())
}
// API: M:android.graphics.Canvas#drawBitmap(android.graphics.Bitmap,android.graphics.Rect,android.graphics.Rect,android.graphics.Paint)
unsafe extern "C" fn canvas_draw_bitmap(surface: *const c_void, data: *const c_void, bitmap: *const Reference,
    destination: *const RectReference) -> *mut c_void {
    output_result((|| {
        let bitmap = bitmap.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let bitmap = crate::native_bitmap::Bitmap::from_borrowed_reference(bitmap)?;
        let destination = destination.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !destination.object.has_class(RECT_REFERENCE_CLASS.identity()) {
            return Err(boundary("Canvas SDK Rect has another allocating issuer"));
        }
        // The actual mutable Rect is read once under its field borrow, without
        // retaining that borrow over native drawing or a callback/destructor.
        let destination = *(*destination.object.as_ptr().cast::<SharedRect>()).lock().unwrap();
        (*surface.cast::<Surface>()).draw_hardware_bitmap(
            &*data.cast::<SurfaceRecording>(), &bitmap, &destination)
    })())
}

static CANVAS_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static ENGINE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static RECT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static SERVICE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
