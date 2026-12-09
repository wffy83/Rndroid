// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Globals bitmap/default caches and selected AssetInputStream decode.
//! Context API receivers stay with the actual Context; no APP cache or service
//! authority is placed here. File/asset streams keep their original decoder/close paths.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Globals, globals, wire, rethrow_remote};
use crate::native_bitmap::{Bitmap, DecodeOptions};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use native_throwable_text_abi::CatchMembership as C;
use std::sync::Arc;

/// Actual methods of the Manager's original outer Context, borrowed only for
/// this synchronous call. Implementations must preserve virtual Resources and
/// original permission/metadata errors, not reconstruct Context identities.
pub trait BitmapContext {
    /// Original Context.getOpPackageName, at each original read point.
    fn op_package_name(&self) -> Result<String, CallbackFailure>;
    /// Original nullable Context.getAttributionTag.
    fn attribution_tag(&self) -> Option<&str>;
    /// Original Context.checkSelfPermission, evaluated only on a valid cache hit.
    fn check_read_internal_permission(&self) -> Result<i32, CallbackFailure>;
    /// Original Context.getResources, delayed until default resource selection.
    fn resources(&self) -> Result<Option<Resources>, CallbackFailure>;
    /// Original Context.getApplicationInfo().targetSdkVersion in Security catch.
    fn target_sdk(&self) -> Result<i32, CallbackFailure>;
    /// Actual nullable ColorManagementProxy and supported named-object membership.
    /// None is the original null proxy, not an invented empty supported set.
    fn color_management_supported(&self, id:i32) -> Option<bool>;
}

pub(super) struct CachedWallpaper {
    bitmap: Arc<Bitmap>, user: i32, which: i32,
}
impl CachedWallpaper {
    fn is_valid(&self, user: i32, which: i32) -> bool {
        self.user == user && self.which == which && !self.bitmap.is_recycled()
    }
}
fn original(error: binder::Status) -> CallbackFailure {
    native_binder_failure_sdk::status_to_callback_failure(error)
}
fn warning(message: &str) -> Result<(), CallbackFailure> {
    crate::native_log_output::warning_nullable(crate::native_log_output::MAIN,
        Some(&"WallpaperManager".to_utf16_vec()),
        Some(&message.to_utf16_vec())).map(|_| ())
}
fn warning_cause(message: &str, error: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(error).ok_or_else(|| error.clone())?;
    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
        &"WallpaperManager".to_utf16_vec(),
        &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
}
fn close_after(body: Result<(), CallbackFailure>, close: Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    match (body, close) {
        (Ok(()), closed) => closed,
        (Err(primary), Ok(())) => Err(primary),
        (Err(primary), Err(suppressed)) => {
            if let Some(readout) = native_throwable_sdk::borrowed_readout(&primary) {
                if let Some(cause) = native_throwable_sdk::retained_cause(&suppressed) {
                    unsafe { native_throwable_sdk::add_suppressed(readout, cause) }?;
                    return Err(primary);
                }
            }
            Err(primary)
        }
    }
}
fn decode_default(stream: &crate::native_wallpaper_manager::DefaultWallpaperStream, options: &mut DecodeOptions)
    -> Result<Option<Arc<Bitmap>>, CallbackFailure> {
    match stream {
        crate::native_wallpaper_manager::DefaultWallpaperStream::Asset(stream) => {
            // SAFETY: the same stream pins its Asset under its cursor mutex for
            // the synchronous native decoder only. No raw Asset escapes; Bitmap
            // adoption and failure propagation finish after that loan returns.
            unsafe { Bitmap::decode_asset_with_options(
                |decode| stream.with_native_asset(decode), options) }
        }
        crate::native_wallpaper_manager::DefaultWallpaperStream::File(stream) => Bitmap::decode_file_input_stream(stream,Some(options)),
    }
}

impl Globals {
    pub(super) fn forget_bitmaps(&self) {
        let monitor = self.state.lock();
        let cached = monitor.borrow_mut().cached_wallpaper.take();
        drop(cached);
        let default = self.default_wallpaper.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop(default);
    }
    fn is_static(&self, which: i32) -> Result<bool, CallbackFailure> {
        wire::is_static_wallpaper(&self.service, which).map_err(rethrow_remote).map_err(original)
    }
    fn supported(&self, context: &dyn BitmapContext) -> Result<bool, CallbackFailure> {
        let package = context.op_package_name()?;
        wire::is_wallpaper_supported(&self.service, Some(&package))
            .map_err(rethrow_remote).map_err(original)
    }
    fn default_bitmap(&self, context: &dyn BitmapContext, which: i32)
        -> Result<Option<Arc<Bitmap>>, CallbackFailure> {
        // Original unsynchronized local snapshot, before the monitor used for
        // the final write. No field representation lock spans decode/close.
        let mut bitmap = self.default_wallpaper.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if bitmap.as_ref().map_or(true, |bitmap| bitmap.is_recycled()) {
            bitmap = None;
            let decoded = (|| {
                let stream = crate::native_wallpaper_manager::open_default_wallpaper(which, || context.resources())?;
                let Some(stream) = stream else { return Ok(()); };
                let body = (|| {
                    let mut options = DecodeOptions::default();
                    bitmap = decode_default(&stream, &mut options)?;
                    Ok(())
                })();
                // The local assignment survives a caught close IOException.
                close_after(body, stream.close())
            })();
            match decoded {
                Ok(()) => {},
                Err(error) if native_throwable_sdk::has_catch_membership(&error, C::OutOfMemory)
                    || native_throwable_sdk::has_catch_membership(&error, C::IOException) =>
                    warning_cause("Can't decode stream", &error)?,
                Err(error) => return Err(error),
            }
        }
        let _monitor = self.state.lock();
        let previous = std::mem::replace(&mut *self.default_wallpaper.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), bitmap.clone());
        drop(previous);
        Ok(bitmap)
    }
    fn current_bitmap(&self, context: &dyn BitmapContext, which: i32, user: i32, hardware: bool)
        -> Result<Option<Arc<Bitmap>>, CallbackFailure> {
        let out = crate::native_bundle_object::BundleReference::new();
        let package = context.op_package_name()?;
        let file = wire::get_wallpaper_file(&self.service, Some(&package), context.attribution_tag(),
            Some(&self.callback), which, &out, user, true).map_err(rethrow_remote).map_err(original)?;
        let Some(file) = file else { return Ok(None); };
        let mut bitmap=None;
        let decoded=(|| {
            // Constructor evaluation is before TWR admission; its failure does
            // not synthesize BufferedInputStream.close or extra PFD rollback.
            let source=crate::native_parcel_file_descriptor::AutoCloseInputStream::new(file.clone())?;
            let stream=native_core_oj::native_buffered_input_stream::BufferedInputStream::new(source)?;
            let body=(|| {
                let output=native_core_oj::native_byte_array_output_stream::ByteArrayOutputStream::new()?;
                loop {
                    // This receiver is the same retained AutoClose FIS, with a private
                    // BIS buffer; it has no mapped-array/deactivate precondition.
                    let data=unsafe{stream.read_byte()}?;
                    if data == -1 { break; }
                    output.write(data)?;
                }
                let bytes=output.to_byte_array()?;
                bitmap=Some(crate::native_image_decoder::decode_bitmap(bytes,!hardware,&mut |color| {
                    let supported=context.color_management_supported(color.map_or(-1,|color|color.id()));
                    if supported == Some(false) {
                        // Original setTargetColorSpace(ColorSpace.get(SRGB)), then Log.w.
                        native_color_space_client::NamedColorSpace::from_ordinal(0)
                            .map_err(|error|error.into_callback_failure())?;
                        warning(&format!("Not supported color space: {}",
                            color.map_or_else(||"null".to_owned(),|color|color.text())))?;
                        Ok(true)
                    } else { Ok(false) }
                })?);
                Ok(())
            })();
            close_after(body,stream.close())
        })();
        match decoded {
            Ok(())=>Ok(bitmap),
            Err(error) if native_throwable_sdk::has_catch_membership(&error,C::OutOfMemory)
                || native_throwable_sdk::has_catch_membership(&error,C::IOException)=>{
                warning_cause("Can't decode file",&error)?;
                Ok(None)
            },
            Err(error)=>Err(error),
        }
    }
}

/// Original getBitmapAsUser core after getColorManagementProxy's field read.
pub fn peek_bitmap(context: &dyn BitmapContext, return_default: bool, which: i32,
    user: i32, hardware: bool) -> Result<Option<Arc<Bitmap>>, CallbackFailure> {
    let globals = globals().map_err(original)?;
    if !globals.supported(context)? { return Ok(None); }
    {
        let monitor = globals.state.lock();
        let cached = monitor.borrow().cached_wallpaper.as_ref().filter(|cached|
            cached.is_valid(user, which)).map(|cached| cached.bitmap.clone());
        if let Some(bitmap) = cached {
            if context.check_read_internal_permission()? == 0 { return Ok(Some(bitmap)); }
        }
        let previous = monitor.borrow_mut().cached_wallpaper.take();
        drop(previous);
        let current = match globals.current_bitmap(context, which, user, hardware) {
            Ok(bitmap) => bitmap,
            Err(error) if native_throwable_sdk::has_catch_membership(&error, C::OutOfMemory) => {
                let mut message = "Out of memory loading the current wallpaper: ".to_utf16_vec();
                message.extend(native_throwable_sdk::callback_failure_to_string(&error)?);
                crate::native_log_output::warning_nullable(crate::native_log_output::MAIN,
                    Some(&"WallpaperManager".to_utf16_vec()), Some(&message))?;
                None
            },
            Err(error) if native_throwable_sdk::has_catch_membership(&error, C::Security) => {
                if native_compatibility_client::is_change_enabled(239784307)
                    && !native_compatibility_client::is_change_enabled(237508058) {
                    warning("No permission to access wallpaper, returning default wallpaper to avoid crashing legacy app.")?;
                    return globals.default_bitmap(context, 1);
                }
                if context.target_sdk()? < 27 {
                    warning("No permission to access wallpaper, suppressing exception to avoid crashing legacy app.")?;
                    None
                } else { return Err(error); }
            },
            Err(error) => return Err(error),
        };
        if let Some(bitmap) = current {
            monitor.borrow_mut().cached_wallpaper = Some(CachedWallpaper { bitmap: bitmap.clone(), user, which });
            return Ok(Some(bitmap));
        }
    }
    if return_default || (which == 2 && globals.is_static(2)?) {
        globals.default_bitmap(context, which)
    } else { Ok(None) }
}

/// Original dimensions query; the returned Rect is retained in the Frame
/// caller. Decode/close catches and default fallback retain their old order.
pub fn peek_dimensions(context: &dyn BitmapContext, return_default: bool, which: i32, user: i32)
    -> Result<Option<crate::native_rect::Rect>, CallbackFailure> {
    let globals = globals().map_err(original)?;
    if !globals.supported(context)? { return Ok(Some(crate::native_rect::Rect::default())); }
    let mut dimensions: Option<crate::native_rect::Rect> = None;
    {
        let _monitor = globals.state.lock();
        let out = crate::native_bundle_object::BundleReference::new();
        let queried = (|| {
            let package = context.op_package_name().map_err(|error| (error, false))?;
            let file = wire::get_wallpaper_file(&globals.service, Some(&package), context.attribution_tag(),
                Some(&globals.callback), which, &out, user, true).map_err(|status| {
                    let remote = native_binder_death::is_remote_aidl_exception_status(&status);
                    (original(status), remote)
                })?;
            let Some(file) = file else { return Ok(()); };
            let body = (|| {
                let mut options=DecodeOptions { in_just_decode_bounds:true,..DecodeOptions::default() };
                let descriptor=file.file_descriptor();
                unsafe { Bitmap::decode_file_descriptor(descriptor,&mut options) }?;
                dimensions=Some(crate::native_rect::Rect { left:0,top:0,
                    right:options.out_width,bottom:options.out_height });
                Ok(())
            })();
            close_after(body, file.close()).map_err(|error| (error, false))
        })();
        match queried {
            Ok(()) => {},
            Err((error, true)) =>
                warning_cause("peek wallpaper dimensions failed", &error)?,
            Err((error, false)) if native_throwable_sdk::has_catch_membership(&error, C::IOException) => {},
            Err((error, false)) => return Err(error),
        }
    }
    if dimensions.as_ref().map_or(true, |rect| rect.width() == 0 || rect.height() == 0)
        && (return_default || (which == 2 && globals.is_static(2)?)) {
        let stream = crate::native_wallpaper_manager::open_default_wallpaper(which, || context.resources())?;
        if let Some(stream) = stream {
            let body = (|| {
                let mut options = DecodeOptions { in_just_decode_bounds: true, ..DecodeOptions::default() };
                decode_default(&stream, &mut options)?;
                dimensions = Some(crate::native_rect::Rect { left: 0, top: 0,
                    right: options.out_width, bottom: options.out_height });
                Ok(())
            })();
            // Original IoUtils.closeQuietly ignores only Exception; an Error
            // from close still supersedes the body's pending error.
            if let Err(error) = stream.close() {
                // The selected Asset/File close producers issue IOException
                // or a positively described RuntimeException. Native failure
                // without those facts is not guessed to be Java Exception.
                let caught = native_throwable_sdk::has_catch_membership(&error, C::IOException)
                    || native_throwable_sdk::borrowed_readout(&error)
                        .map_or(false, |readout| readout.operations.runtime_exception);
                if !caught { return Err(error); }
            }
            body?;
        }
    }
    Ok(dimensions)
}

/// Original explicit API/Callback cache invalidation on the same Globals.
pub fn forget_loaded_wallpaper() -> Result<(), CallbackFailure> {
    globals().map_err(original)?.forget_bitmaps();
    Ok(())
}

/// Original clearWallpaper invocation. No invalidation is substituted for the
/// service operation, and only the original Remote exception is rethrown.
pub fn clear_wallpaper(context: &dyn BitmapContext, which: i32, user: i32)
    -> Result<(), CallbackFailure> {
    let globals = globals().map_err(original)?;
    let package = context.op_package_name()?;
    wire::clear_wallpaper(&globals.service, Some(&package), which, user)
        .map_err(rethrow_remote).map_err(original)
}
