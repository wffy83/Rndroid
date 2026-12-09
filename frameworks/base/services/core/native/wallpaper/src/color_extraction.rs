// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! WallpaperManagerService's original default-image extraction/TWR body.
//! The original Service monitor owns its cache; this module has no cache/state.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_context_impl::NativeApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_framework::{native_bitmap,native_wallpaper_colors::WallpaperColors};
use std::sync::Arc;

pub(super) fn log(priority:i32,message:&str)->Result<(),CallbackFailure> {
    let tag="WallpaperManagerService".to_utf16_vec();
    let message=message.to_utf16_vec();
    use native_framework::native_log_output as output;
    if priority==5 { output::warning_nullable(output::SYSTEM,Some(&tag),Some(&message))?; }
    else { output::error_nullable(output::SYSTEM,Some(&tag),Some(&message))?; }
    Ok(())
}
fn warning_cause(message:&str,original:&CallbackFailure)->Result<(),CallbackFailure> {
    // Only a real Throwable enters either Java catch below. Its canonical CF
    // remains live through the original Log printer and its release callbacks.
    let readout=native_throwable_sdk::borrowed_readout(original)
        .ok_or_else(||original.clone())?;
    unsafe { native_framework::native_log_output::write_exception_utf16(3,5,
        &"WallpaperManagerService".to_utf16_vec(),
        &message.to_utf16_vec(),readout) }
        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
    Ok(())
}
fn close_after(body:Result<(),CallbackFailure>,close:Result<(),CallbackFailure>)
    ->Result<(),CallbackFailure> {
    match (body,close) {
        (Ok(()),closed)=>closed,
        (Err(primary),Ok(()))=>Err(primary),
        (Err(primary),Err(suppressed))=> {
            if let Some(readout)=native_throwable_sdk::borrowed_readout(&primary) {
                if let Some(cause)=native_throwable_sdk::retained_cause(&suppressed) {
                    unsafe { native_throwable_sdk::add_suppressed(readout,cause) }?;
                    return Err(primary);
                }
            }
            // An unprojected Native failure is not a Java Throwable to which
            // addSuppressed can be applied. Keep both existing owned failures,
            // without inventing a class/cause or changing the primary identity.
            Err(primary)
        }
    }
}

/// Body of extractDefaultImageWallpaperColors after its original cache/dim read.
/// The caller commits a successful color under the SAME Service mLock afterwards.
pub(super) fn extract_default_image(context:&NativeApplicationContext,dim:f32)
    ->Result<Option<Arc<WallpaperColors>>,CallbackFailure> {
    let mut colors=None;
    let extraction=(|| {
        let stream=native_framework::native_wallpaper_manager::open_default_wallpaper(1,
            ||context.context_resources().map_err(|error|error.into_callback_failure()))?;
        let Some(stream)=stream else {
            log(5,"Can't open default wallpaper stream")?;
            // The original return inside TWR skips the final failed-extraction log.
            return Ok(false);
        };
        let body=(|| {
            // This is the original new Options, NOT the null-Options fromBitmap
            // component. Width/MIME/Config/shared ColorSpace commit before pixels.
            let mut options=native_bitmap::DecodeOptions::default();
            let bitmap=match &stream {
                native_framework::native_wallpaper_manager::DefaultWallpaperStream::Asset(stream)=> {
                    // SAFETY: the original stream keeps the same Asset locked
                    // only for this synchronous native decode. Adoption/failure
                    // propagation and the TWR close below occur after the loan.
                    unsafe { native_bitmap::Bitmap::decode_asset_with_options(
                        |decode| stream.with_native_asset(decode),&mut options) }?
                },
                native_framework::native_wallpaper_manager::DefaultWallpaperStream::File(stream)=>
                    native_bitmap::Bitmap::decode_file_input_stream(stream, Some(&mut options))?,
            };
            if let Some(bitmap)=bitmap {
                colors=Some(WallpaperColors::from_bitmap(&bitmap,dim)?);
                // Original recycle occurs ONLY after successful fromBitmap. The
                // Bitmap object and its native peer still retire normally on failure.
                bitmap.recycle();
            }
            Ok(())
        })();
        // Same stream survives body completion/failure until its actual close
        // returns. Drop follows close and never substitutes a finally error.
        let closed=stream.close();
        close_after(body,closed)?;
        Ok(true)
    })();
    use native_throwable_text_abi::CatchMembership as C;
    match extraction {
        Ok(false)=>return Ok(None),
        Ok(true)=>{},
        Err(original) if native_throwable_sdk::has_catch_membership(&original,C::OutOfMemory)=>
            warning_cause("Can't decode default wallpaper stream",&original)?,
        Err(original) if native_throwable_sdk::has_catch_membership(&original,C::IOException)=>
            warning_cause("Can't close default wallpaper stream",&original)?,
        Err(original)=>return Err(original),
    }
    // The colors local survives a caught close IOException after its earlier
    // assignment. It must not be replaced by null merely because close failed.
    if colors.is_none() { log(6,"Extract default image wallpaper colors failed")?; }
    Ok(colors)
}
