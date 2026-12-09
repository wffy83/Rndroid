// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemServiceRegistry's WallpaperManager entry; no service authority or Globals here.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{ContextServiceCache, NativeApplicationContext};
use native_wallpaper_manager_client::{WallpaperManager, WideColorSpace};
use std::sync::Arc;
use std::ffi::c_void;
use native_handler_runtime::CallbackFailure;

/// Constructor failures retain their originating boundary; an unpaired Context source is
/// not converted into Resources.NotFound, a missing service, or successful null colors.
#[derive(Debug)]
pub enum WallpaperConstructionError {
    /// The same outer Activity's original virtual Resources getter failure.
    Original(CallbackFailure),
    /// ServiceManager or WallpaperManager construction failure.
    Binder(binder::Status),
    /// Original Resources read, including NotFound and retained Throwable when available.
    Resources(native_system_resources_client::ResourceReadError),
    /// Existing Context/Resources binding cannot yet supply the original constructor input.
    Context(String),
    /// Original Display query or shared ColorSpace construction failure.
    Display(native_display_client::AccessError),
}

impl WallpaperConstructionError {
    /// Preserve the original error object and exception lease, never classify Debug text.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Original(error) => error,
            Self::Binder(error) => native_binder_failure_sdk::status_to_callback_failure(error),
            Self::Resources(error) => resource_failure(error),
            Self::Context(error) => super::super::context_failure::boundary(error),
            Self::Display(error) => CallbackFailure::new(error),
        }
    }
}

/// Reached listener operations preserve owner errors and missing Context producer inputs.
#[derive(Debug)]
pub enum WallpaperListenerError {
    /// Original shared WallpaperManager operation failure.
    Binder(binder::Status),
    /// Original display lookup could not be supplied by the current Context binding.
    Context(String),
}

fn resource_failure(mut error: native_system_resources_client::ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

pub(super) struct WallpaperFields {
    pub(super) manager: WallpaperManager,
    // Original per-manager floats, not a process-global offset cache. Relaxed
    // atomics only make its original cross-thread field reads Rust-safe.
    wallpaper_x_step: std::sync::atomic::AtomicU32,
    wallpaper_y_step: std::sync::atomic::AtomicU32,
    // ManagerOuterContext retains original outer facts with a weak service-cache edge.
    // Keeping a strong Context here instead would make the Context cache cyclic.
    _outer: Option<native_application_abi::SharedReference>,
}

/// A Context-local manager view; the underlying Globals remain in the shared Wallpaper DSO.
#[derive(Clone)]
pub struct NativeContextWallpaperManager {
    _context: NativeApplicationContext,
    fields: Arc<WallpaperFields>,
}

// The receiver keeps the original manager/Context facts, whose reverse Activity edge is
// weak. Its outward component lease is a separate SDK-view field, never hidden here.
struct WallpaperSdkContext {
    manager: NativeContextWallpaperManager,
}

impl NativeContextWallpaperManager {
    pub fn has_wallpaper_info(&self) -> Result<bool, CallbackFailure> {
        if self.is_disabled() { return Ok(false); }
        let user = self._context.registration_user_id();
        // The existing CREATOR handles true null. A non-null WallpaperInfo is
        // still its explicit unpaired original CREATOR, never a guessed bool.
        self.fields.manager.wallpaper_info_text(1, user).map(|info| info.is_some())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    pub fn send_wallpaper_command(&self,token:Option<&binder::SpIBinder>,action:Option<Vec<u16>>,x:i32,y:i32,z:i32,
        extras:Option<native_bundle_object_client::Bundle>)->Result<(),CallbackFailure>{
        if self.is_disabled(){return Ok(());}
        let session=crate::native_window_manager_global_session::get_window_session()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        session.send_wallpaper_command_status(token,crate::native_window_session_client::WallpaperCommandRequest{
            action,x,y,z,extras,sync:false}).map(|_|())
            .map_err(|error|if native_binder_death::is_remote_aidl_exception_status(&error){
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            }else{error}).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    pub fn set_wallpaper_offset_steps(&self, x: f32, y: f32) -> Result<(), CallbackFailure> {
        if self.is_disabled() { return Ok(()); }
        self.fields.wallpaper_x_step.store(x.to_bits(), std::sync::atomic::Ordering::Relaxed);
        self.fields.wallpaper_y_step.store(y.to_bits(), std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }
    pub fn set_wallpaper_offsets(&self, token: Option<&binder::SpIBinder>, x: f32, y: f32)
        -> Result<(), CallbackFailure> {
        if self.is_disabled() { return Ok(()); }
        let session = crate::native_window_manager_global_session::get_window_session()?;
        let x_step = f32::from_bits(self.fields.wallpaper_x_step.load(std::sync::atomic::Ordering::Relaxed));
        let y_step = f32::from_bits(self.fields.wallpaper_y_step.load(std::sync::atomic::Ordering::Relaxed));
        let session = session.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        session.set_wallpaper_position_status(token, x, y, x_step, y_step)
            .map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Disabled overrides return zero before the StrictMode/Context reads.
    pub fn desired_minimum_width(&self) -> Result<i32, CallbackFailure> {
        if self.is_disabled() { return Ok(0); }
        self.assert_ui_context_method(b"getDesiredMinimumWidth")?;
        crate::native_wallpaper_manager::desired_minimum_width(|| self._context.get_display_id()
            .map_err(super::super::context_failure::boundary))
    }
    pub fn desired_minimum_height(&self) -> Result<i32, CallbackFailure> {
        if self.is_disabled() { return Ok(0); }
        self.assert_ui_context_method(b"getDesiredMinimumHeight")?;
        crate::native_wallpaper_manager::desired_minimum_height(|| self._context.get_display_id()
            .map_err(super::super::context_failure::boundary))
    }
    pub fn suggest_desired_dimensions(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        if self.is_disabled() { return Ok(()); }
        self.assert_ui_context_method(b"suggestDesiredDimensions")?;
        crate::native_wallpaper_manager::suggest_desired_dimensions(width, height,
            || self._context.op_package_name().map_err(native_binder_failure_sdk::status_to_callback_failure),
            || self._context.get_display_id().map_err(super::super::context_failure::boundary))
    }
    /// Original four-argument overload, including the inherited Disabled body.
    pub fn get_bitmap_as_user(&self, user: i32, hardware: bool, which: i32,
        return_default: bool) -> Result<Option<Arc<crate::native_bitmap::Bitmap>>, CallbackFailure> {
        crate::native_wallpaper_manager::peek_bitmap(self, return_default, which, user, hardware)
    }

    /// The original two-argument overload has its own Disabled override.
    pub fn get_bitmap_legacy(&self, user: i32, hardware: bool)
        -> Result<Option<Arc<crate::native_bitmap::Bitmap>>, CallbackFailure> {
        if self.is_disabled() { return Ok(None); }
        crate::native_wallpaper_manager::peek_bitmap(self, true, 1, user, hardware)
    }

    /// Original exactly-one flag check before Context user and Globals reads.
    pub fn peek_bitmap_dimensions(&self, which: i32, return_default: bool)
        -> Result<Option<crate::native_rect::Rect>, CallbackFailure> {
        if which != 1 && which != 2 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Must specify exactly one kind of wallpaper".to_utf16_vec())));
        }
        let user = self._context.registration_user_id();
        crate::native_wallpaper_manager::peek_dimensions(self, return_default, which, user)
    }

    /// Original mWcgEnabled gate and sequential getColorSpace reads of the
    /// SAME cached Bitmap; the manager's original supported set is retained.
    pub fn wallpaper_supports_wcg(&self, which: i32) -> Result<bool, CallbackFailure> {
        let WallpaperManager::Active(proxy) = &self.fields.manager else { return Ok(false); };
        if !proxy.wcg_enabled() { return Ok(false); }
        let user = self._context.registration_user_id();
        let bitmap = crate::native_wallpaper_manager::peek_bitmap(self, false, which, user, false)?;
        let Some(bitmap) = bitmap else { return Ok(false); };
        if bitmap.color_space()?.is_none() { return Ok(false); }
        if bitmap.color_space()?.map_or(false, |space| space.id() == 0) { return Ok(false); }
        Ok(match bitmap.color_space()?.map(|space| space.id()) {
            Some(0) => true,
            Some(6) => proxy.supports(WideColorSpace::DciP3),
            Some(7) => proxy.supports(WideColorSpace::DisplayP3),
            _ => false,
        })
    }

    /// Original Disabled override is a no-op; active instances clear only the
    /// shared Globals references, not the retained Bitmap's recycled state.
    pub fn forget_loaded_wallpaper(&self) -> Result<(), CallbackFailure> {
        if self.is_disabled() { return Ok(()); }
        crate::native_wallpaper_manager::forget_loaded_wallpaper()
    }

    /// Original inherited clearWallpaper(which,user) security request.
    pub fn clear_wallpaper(&self, which: i32, user: i32) -> Result<(), CallbackFailure> {
        crate::native_wallpaper_manager::clear_wallpaper(self, which, user)
    }

    /// Actual getWallpaperInfo() receiver/user selection followed by the
    /// original String.valueOf used after Connection.engineShown. It queries
    /// the service even for the selected Image constructor's null mInfo.
    pub fn wallpaper_info_text(&self) -> Result<Vec<u16>, CallbackFailure> {
        let user = self._context.registration_user_id();
        let value = self.fields.manager.wallpaper_info_text(1, user)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(value.unwrap_or_else(|| "null".to_utf16_vec()))
    }

    /// Original helper on this same cached manager, not an APP-side property.
    pub fn is_lockscreen_live_wallpaper_enabled(&self) -> Result<bool, CallbackFailure> {
        self.fields.manager.is_lockscreen_live_wallpaper_enabled()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Same Context-cached manager identity and original Context facts. Neither lease
    /// copies Globals nor creates a component->manager->component strong cycle.
    pub fn sdk_view(mut self)
        -> Result<native_wallpaper_manager_client::WallpaperManagerSdkView, CallbackFailure> {
        // API: M:android.content.Context#getSystemService(String)
        unsafe extern "C" fn retain_object(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<WallpaperFields>());
        }
        // API: M:android.content.Context#getSystemService(String)
        unsafe extern "C" fn release_object(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<WallpaperFields>()));
        }
        // API: M:android.content.Context#getSystemService(String)
        unsafe extern "C" fn retain_context(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<WallpaperSdkContext>());
        }
        // API: M:android.content.Context#getSystemService(String)
        unsafe extern "C" fn release_context(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<WallpaperSdkContext>()));
        }
        // API: M:android.app.WallpaperManager#getWallpaperColors(int)
        unsafe extern "C" fn colors(data: *const c_void, which: i32,
            present: *mut bool, hints: *mut i32) -> *mut c_void {
            match (*data.cast::<WallpaperSdkContext>()).manager.color_hints(which) {
                Ok(value) => {
                    present.write(value.is_some());
                    if let Some(value) = value { hints.write(value); }
                    std::ptr::null_mut()
                }
                Err(error) => error.into_owned_handle(),
            }
        }
        // API: M:android.app.WallpaperManager#addOnColorsChangedListener(android.app.WallpaperManager.OnColorsChangedListener,android.os.Handler)
        unsafe extern "C" fn add(data: *const c_void,
            listener: native_wallpaper_manager_client::ColorListenerReference,handler:*const c_void) -> *mut c_void {
            let handler=(!handler.is_null()).then(||native_handler_runtime::Handler::from_owned_native_handle(handler));
            (*data.cast::<WallpaperSdkContext>()).manager.add_listener_reference(listener,handler.as_ref())
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        // API: M:android.app.WallpaperManager#removeOnColorsChangedListener(android.app.WallpaperManager.OnColorsChangedListener)
        unsafe extern "C" fn remove(data: *const c_void,
            listener: native_wallpaper_manager_client::ColorListenerReference) -> *mut c_void {
            (*data.cast::<WallpaperSdkContext>()).manager.remove_listener_reference(listener)
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        // API: M:android.app.WallpaperManager#isLockscreenLiveWallpaperEnabled()
        unsafe extern "C" fn lockscreen_live(data: *const c_void, output: *mut bool) -> *mut c_void {
            match (*data.cast::<WallpaperSdkContext>()).manager.is_lockscreen_live_wallpaper_enabled() {
                Ok(value) => { output.write(value); std::ptr::null_mut() },
                Err(error) => error.into_owned_handle(),
            }
        }
        // API: M:android.app.WallpaperManager#getBitmapAsUser(int,boolean,int,boolean)
        unsafe extern "C" fn bitmap(data: *const c_void, user: i32, hardware: bool,
            which: i32, return_default: bool, present: *mut bool,
            output: *mut native_application_abi::Reference) -> *mut c_void {
            match (*data.cast::<WallpaperSdkContext>()).manager.get_bitmap_as_user(
                user, hardware, which, return_default) {
                Ok(value) => {
                    present.write(value.is_some());
                    if let Some(bitmap) = value { output.write(bitmap.as_reference()); }
                    std::ptr::null_mut()
                },
                Err(error) => error.into_owned_handle(),
            }
        }
        // API: M:android.app.WallpaperManager#getBitmapAsUser(int,boolean)
        unsafe extern "C" fn bitmap_legacy(data: *const c_void, user: i32, hardware: bool,
            present: *mut bool, output: *mut native_application_abi::Reference) -> *mut c_void {
            match (*data.cast::<WallpaperSdkContext>()).manager.get_bitmap_legacy(user, hardware) {
                Ok(value) => {
                    present.write(value.is_some());
                    if let Some(bitmap) = value { output.write(bitmap.as_reference()); }
                    std::ptr::null_mut()
                },
                Err(error) => error.into_owned_handle(),
            }
        }
        // API: M:android.app.WallpaperManager#peekBitmapDimensions(int,boolean)
        unsafe extern "C" fn dimensions(data: *const c_void, which: i32, return_default: bool,
            present: *mut bool, width: *mut i32, height: *mut i32) -> *mut c_void {
            match (*data.cast::<WallpaperSdkContext>()).manager.peek_bitmap_dimensions(which, return_default) {
                Ok(value) => {
                    present.write(value.is_some());
                    if let Some(rect) = value { width.write(rect.width()); height.write(rect.height()); }
                    std::ptr::null_mut()
                },
                Err(error) => error.into_owned_handle(),
            }
        }
        // API: M:android.app.WallpaperManager#wallpaperSupportsWcg(int)
        unsafe extern "C" fn supports_wcg(data: *const c_void, which: i32, output: *mut bool) -> *mut c_void {
            match (*data.cast::<WallpaperSdkContext>()).manager.wallpaper_supports_wcg(which) {
                Ok(value) => { output.write(value); std::ptr::null_mut() },
                Err(error) => error.into_owned_handle(),
            }
        }
        // API: M:android.app.WallpaperManager#forgetLoadedWallpaper()
        unsafe extern "C" fn forget(data: *const c_void) -> *mut c_void {
            (*data.cast::<WallpaperSdkContext>()).manager.forget_loaded_wallpaper()
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        // API: M:android.app.WallpaperManager#clearWallpaper(int,int)
        unsafe extern "C" fn clear(data: *const c_void, which: i32, user: i32) -> *mut c_void {
            (*data.cast::<WallpaperSdkContext>()).manager.clear_wallpaper(which, user)
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        // API: M:android.app.WallpaperManager#getDesiredMinimumWidth()
        unsafe extern "C" fn desired_width(data: *const c_void, output: *mut i32) -> *mut c_void {
            match (*data.cast::<WallpaperSdkContext>()).manager.desired_minimum_width() {
                Ok(value) => { output.write(value); std::ptr::null_mut() },
                Err(original) => original.into_owned_handle(),
            }
        }
        // API: M:android.app.WallpaperManager#getDesiredMinimumHeight()
        unsafe extern "C" fn desired_height(data: *const c_void, output: *mut i32) -> *mut c_void {
            match (*data.cast::<WallpaperSdkContext>()).manager.desired_minimum_height() {
                Ok(value) => { output.write(value); std::ptr::null_mut() },
                Err(original) => original.into_owned_handle(),
            }
        }
        // API: M:android.app.WallpaperManager#suggestDesiredDimensions(int,int)
        unsafe extern "C" fn suggest_dimensions(data: *const c_void, width: i32, height: i32) -> *mut c_void {
            (*data.cast::<WallpaperSdkContext>()).manager.suggest_desired_dimensions(width, height)
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        // API: M:android.app.WallpaperManager#setWallpaperOffsetSteps(float,float)
        unsafe extern "C" fn offset_steps(data: *const c_void, x: f32, y: f32) -> *mut c_void {
            (*data.cast::<WallpaperSdkContext>()).manager.set_wallpaper_offset_steps(x, y)
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        // API: M:android.app.WallpaperManager#setWallpaperOffsets(android.os.IBinder,float,float)
        unsafe extern "C" fn offsets(data: *const c_void, token: *mut binder::unstable_api::AIBinder,
            x: f32, y: f32) -> *mut c_void {
            let token = if token.is_null() { None } else {
                extern "C" { fn AIBinder_incStrong(token: *mut binder::unstable_api::AIBinder); }
                AIBinder_incStrong(token);
                binder::unstable_api::new_spibinder(token)
            };
            (*data.cast::<WallpaperSdkContext>()).manager.set_wallpaper_offsets(token.as_ref(), x, y)
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        // API: M:android.app.WallpaperManager#sendWallpaperCommand(android.os.IBinder,String,int,int,int,android.os.Bundle)
        unsafe extern "C" fn send_command(data:*const c_void,token:*mut binder::unstable_api::AIBinder,
            action:*const u16,length:usize,x:i32,y:i32,z:i32,extras:*const native_application_abi::Reference)->*mut c_void{
            let result=(||{
                let token=if token.is_null(){None}else{
                    extern "C"{fn AIBinder_incStrong(token:*mut binder::unstable_api::AIBinder);}
                    AIBinder_incStrong(token);binder::unstable_api::new_spibinder(token)
                };
                let action=if action.is_null(){None}else{Some(std::slice::from_raw_parts(action,length).to_vec())};
                let extras=if extras.is_null(){None}else{
                    Some(native_bundle_object_client::Bundle::from_borrowed_reference(&*extras)
                        .ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidInput,
                            "Wallpaper command Bundle is not its original SDK object")))?)
                };
                (*data.cast::<WallpaperSdkContext>()).manager.send_wallpaper_command(token.as_ref(),action,x,y,z,extras)
            })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
        }
        // API: M:android.app.WallpaperManager#getWallpaperInfo()
        unsafe extern "C" fn has_info(data: *const c_void, output: *mut bool) -> *mut c_void {
            match (*data.cast::<WallpaperSdkContext>()).manager.has_wallpaper_info() {
                Ok(value) => { output.write(value); std::ptr::null_mut() },
                Err(original) => original.into_owned_handle(),
            }
        }
        // API: M:android.app.WallpaperManager#getInstance(android.content.Context)
        unsafe extern "C" fn retain_outer_context(data: *const c_void,
            output: *mut native_application_abi::SharedReference) -> *mut c_void {
            match (*data.cast::<WallpaperSdkContext>()).manager._context.outer_context_reference() {
                // This outer root uses the Context owner's cross-thread release transport.
                Ok(root) => {
                    output.write(native_application_abi::SharedReference::from_owned(root));
                    std::ptr::null_mut()
                }
                Err(error) => error.into_owned_handle(),
            }
        }
        let object = unsafe { native_application_abi::Reference::from_raw_parts(
            Arc::into_raw(self.fields.clone()).cast(), retain_object, release_object ) };
        let outer = self._context.outer_context_reference()?;
        // A WindowContext SDK clone has an outward whole-object lease. The
        // manager's inward member must not retain that lease behind its own
        // component's CanvasEngine. Preserve SAME Context fields/cache/weak
        // mOuterContext; only the separate returned facade keeps this root.
        self._context = self._context.inward_manager_context();
        let context = unsafe { native_application_abi::Reference::from_raw_parts(
            Arc::into_raw(Arc::new(WallpaperSdkContext { manager: self })).cast(),
            retain_context, release_context ) };
        Ok(native_wallpaper_manager_client::WallpaperManagerSdkView {
            object, context, activity_lifetime: unsafe { native_application_abi::SharedReference::from_owned(outer) },
            retain_outer_context,
            color_hints: colors, add_listener: add, remove_listener: remove,
            lockscreen_live, bitmap, bitmap_legacy, dimensions, supports_wcg,
            forget, clear, desired_width, desired_height, suggest_dimensions, offset_steps, offsets, has_info, send_command })
    }

    /// FallbackHome's real getWallpaperColors overload: user first, StrictMode second,
    /// display third, then shared Globals. Disabled's override bypasses all four.
    pub fn color_hints(&self, which: i32) -> Result<Option<i32>, CallbackFailure> {
        if self.is_disabled() { return Ok(None); }
        let user = self._context.registration_user_id();
        self.assert_ui_context_method(b"getWallpaperColors")?;
        let display = self._context.get_display_id().map_err(super::super::context_failure::boundary)?;
        self.fields.manager.color_hints(which, user, display)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    fn assert_ui_context_method(&self, method: &[u8]) -> Result<(), CallbackFailure> {
        // API: M:android.app.WallpaperManager#getWallpaperColors(int)
        unsafe extern "C" fn is_ui(data: *const c_void) -> bool {
            (*data.cast::<NativeContextWallpaperManager>())._context.is_ui_context()
        }
        // API: M:android.app.WallpaperManager#getWallpaperColors(int)
        unsafe extern "C" fn describe(_data: *const c_void, _output: *mut c_void,
            _emit: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
            // Selected attached Activity is UI by the real ContextImpl kind. A reached
            // bad-UI Context requires its real Object.toString; do not substitute an
            // address, class string or successful empty diagnostic for that missing body.
            super::super::context_failure::boundary(
                "WallpaperManager bad-UI Context.toString receiver is not paired").into_owned_handle()
        }
        // Original StrictMode.assertUiContext reads the shared process policy, including
        // its initial LAX value. A Context envelope's transport field is not readiness.
        let operations = crate::native_strictmode_runtime::NativeStrictMode::implicit_direct_boot_operations();
        let context = crate::native_strictmode_vm_abi::UiContext {
            context: (self as *const Self).cast(), is_ui_context: is_ui, describe };
        let failure = unsafe { (operations.assert_ui_context)(&context, method.as_ptr(), method.len()) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    unsafe fn add_listener_reference(&self,
        listener: native_wallpaper_manager_client::ColorListenerReference,
        handler:Option<&native_handler_runtime::Handler>) -> Result<(), CallbackFailure> {
        if self.is_disabled() { return Ok(()); }
        let user = self._context.registration_user_id();
        let display = self._context.get_display_id().map_err(super::super::context_failure::boundary)?;
        self.fields.manager.add_color_listener_with_handler(listener, user, display,handler)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    unsafe fn remove_listener_reference(&self,
        listener: native_wallpaper_manager_client::ColorListenerReference) -> Result<(), CallbackFailure> {
        if self.is_disabled() { return Ok(()); }
        let user = self._context.registration_user_id();
        let display = self._context.get_display_id().map_err(super::super::context_failure::boundary)?;
        self.fields.manager.remove_color_listener(listener, user, display)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original DisabledWallpaperManager branch. It must bypass later Context/API reads.
    pub fn is_disabled(&self) -> bool {
        matches!(self.fields.manager, WallpaperManager::Disabled)
    }

    /// FallbackHome's original null-Handler registration, using this outer Context's user/display.
    pub fn add_color_listener(&self, listener: &native_wallpaper_manager_client::ColorListener)
        -> Result<(), WallpaperListenerError> {
        if self.is_disabled() { return Ok(()); }
        let user = self._context.registration_user_id();
        let display = self._context.get_display_id().map_err(WallpaperListenerError::Context)?;
        unsafe { self.fields.manager.add_color_listener(listener.reference(), user, display) }
            .map_err(WallpaperListenerError::Binder)
    }

    /// FallbackHome's release path removes this same listener object from shared Globals.
    pub fn remove_color_listener(&self, listener: &native_wallpaper_manager_client::ColorListener)
        -> Result<(), WallpaperListenerError> {
        if self.is_disabled() { return Ok(()); }
        let user = self._context.registration_user_id();
        let display = self._context.get_display_id().map_err(WallpaperListenerError::Context)?;
        unsafe { self.fields.manager.remove_color_listener(listener.reference(), user, display) }
            .map_err(WallpaperListenerError::Binder)
    }
}

impl crate::native_wallpaper_manager::BitmapContext for NativeContextWallpaperManager {
    fn color_management_supported(&self,id:i32) -> Option<bool> {
        match &self.fields.manager {
            WallpaperManager::Disabled=>None,
            WallpaperManager::Active(proxy)=>Some(id==0 || match id {
                6=>proxy.supports(WideColorSpace::DciP3),
                7=>proxy.supports(WideColorSpace::DisplayP3),
                _=>false,
            }),
        }
    }
    fn op_package_name(&self) -> Result<String, CallbackFailure> {
        self._context.op_package_name().map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn attribution_tag(&self) -> Option<&str> { self._context.attribution_tag() }
    fn check_read_internal_permission(&self) -> Result<i32, CallbackFailure> {
        self._context.check_self_permission("android.permission.READ_WALLPAPER_INTERNAL")
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn resources(&self) -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
        match self._context.outer_activity() {
            Some(activity) => activity.upgrade()
                .ok_or_else(|| super::super::context_failure::boundary(
                    "Wallpaper API lost its actual outer Activity"))?.resources(),
            None => self._context.context_resources().map_err(resource_failure),
        }
    }
    fn target_sdk(&self) -> Result<i32, CallbackFailure> {
        self._context.application_info_target_sdk()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}

impl ContextServiceCache {
    pub(in super::super) unsafe fn wallpaper(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextWallpaperManager>, WallpaperConstructionError> {
        use WallpaperConstructionError as Error;
        self.fetch_with_error(|state| &mut state.wallpaper, || {
            let service = native_framework_service_manager::get_service("wallpaper")
                .map_err(|error| Error::Binder(super::service_manager_failure(error)))?;
            if service.is_none() {
                // ApplicationInfo is consulted only in this branch; isInstantApp only for P+.
                let target = context.application_target_sdk().map_err(Error::Context)?;
                if target >= 28 && context.application_is_instant_app().map_err(Error::Context)? {
                    super::missing("wallpaper");
                    return Ok(None);
                }
                // This specific gate uses Resources.getSystem(), not the outer Resources.
                let enabled = native_system_resources_client::system_boolean_classified(
                    super::super::resource_ids::CONFIG_ENABLEWALLPAPERSERVICE)
                    .map_err(Error::Resources)?;
                if !enabled {
                    return Ok(Some(Arc::new(WallpaperFields {
                        manager: WallpaperManager::disabled(), _outer: None,
                        wallpaper_x_step: std::sync::atomic::AtomicU32::new((-1_f32).to_bits()),
                        wallpaper_y_step: std::sync::atomic::AtomicU32::new((-1_f32).to_bits()),
                    })));
                }
                crate::native_log_output::error(crate::native_log_output::MAIN, "SystemServiceRegistry",
                    "No wallpaper service");
            }
            let outer = context.manager_outer_reference();
            // The handler parameter is evaluated by the original fetcher, although unused by
            // the constructor. Globals selects the process main Looper in its shared owner.
            let _handler = context.main_thread_handler().map_err(Error::Binder)?;
            let pending = WallpaperManager::begin(service.as_ref()).map_err(Error::Binder)?;
            let outer_activity = context.outer_activity();
            let outer_resources = || -> Result<native_system_resources_client::Resources, Error> {
                match &outer_activity {
                    Some(activity) => {
                        let activity = activity.upgrade().ok_or_else(|| Error::Context(
                            "Wallpaper constructor lost its actual outer Activity".to_owned()))?;
                        activity.resources().map_err(Error::Original)?
                            .ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_failure()))
                    }
                    None => context.context_resources().map_err(Error::Resources)?
                        .ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_failure())),
                }
            };
            let resources = outer_resources()?;
            // The actual typed Resources lease keeps its original C handle live. The
            // Framework-only owner reads that same Resources, including System's null
            // sentinel; an APP's opaque SDK lease is never reinterpreted as a Rust object.
            let configuration = unsafe { crate::native_system_resources::reference_configuration(
                resources.borrowed_handle()) }.map_err(Error::Resources)?;
            let wcg = configuration.is_screen_wide_color_gamut()
                && outer_resources()?.boolean(super::super::resource_ids::CONFIG_ENABLEWCGMODE)
                    .map_err(Error::Resources)?;
            let display = context.get_display_no_verify().map_err(Error::Context)?;
            let mut spaces = Vec::new();
            if let Some(display) = display {
                for color in display.supported_wide_color_gamut().map_err(Error::Display)? {
                    // Display's original method returns only these named palette objects.
                    spaces.push(match color.id() {
                        6 => WideColorSpace::DciP3,
                        7 => WideColorSpace::DisplayP3,
                        _ => unreachable!("Display returned a non-P3 wide-gamut object"),
                    });
                }
            }
            Ok(Some(Arc::new(WallpaperFields {
                manager: pending.finish(wcg, spaces),
                _outer: Some(unsafe { native_application_abi::SharedReference::from_owned(outer) }),
                wallpaper_x_step: std::sync::atomic::AtomicU32::new((-1_f32).to_bits()),
                wallpaper_y_step: std::sync::atomic::AtomicU32::new((-1_f32).to_bits()),
            })))
        }).map(|fields| fields.map(|fields| NativeContextWallpaperManager {
            _context: context.clone(), fields,
        }))
    }
}
