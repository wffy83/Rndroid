// Copyright (C) 2023 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WallpaperCropper recovery for the default display's static image.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::wallpaper::{data::{self,WallpaperRecord},display_helper::WallpaperDisplayHelper};
use native_file_path_client::FilePath;
use native_handler_runtime::CallbackFailure;
use native_framework::{decode_file_crop, native_bitmap, native_rect::Rect};
use std::sync::Arc;

pub(super) struct WallpaperCropper { display:Arc<WallpaperDisplayHelper> }
fn log(priority:i32,message:&str)->Result<(),CallbackFailure> {
    let tag="WallpaperCropper".to_utf16_vec();
    let message=message.to_utf16_vec();
    use native_framework::native_log_output as output;
    if priority==5 { output::warning_nullable(output::SYSTEM,Some(&tag),Some(&message))?; }
    else { output::error_nullable(output::SYSTEM,Some(&tag),Some(&message))?; }
    Ok(())
}
impl WallpaperCropper {
    pub fn new(display:Arc<WallpaperDisplayHelper>)->Self { Self { display } }
    fn generate(&self,wallpaper:&WallpaperRecord)->Result<(),CallbackFailure> {
        let display = self.display.get_or_create(0)?;
        let (mut hint, source, crop, user) = {
            let data = wallpaper.lock().unwrap();
            (data.crop_hint, data.source.clone(), data.crop.clone(), data.user_id)
        };
        let info = self.display.display_info(0)?;
        let absolute = source.absolute_file().map_err(data::path_failure)?;
        let mut options = native_bitmap::DecodeOptions {
            in_just_decode_bounds: true, ..native_bitmap::DecodeOptions::default()
        };
        native_bitmap::Bitmap::decode_file(absolute.as_utf16(), Some(&mut options))?;
        let success = if options.out_width <= 0 || options.out_height <= 0 {
            log(5, "Invalid wallpaper data")?;
            false
        } else {
            let (width, height) = {
                let display = display.lock().unwrap();
                (display.width, display.height)
            };
            let (image_width, image_height) = (options.out_width, options.out_height);
            let mut need_crop = false;
            if hint.is_empty() {
                hint = Rect { left: 0, top: 0, right: image_width, bottom: image_height };
            } else {
                hint.offset(image_width.wrapping_sub(hint.right).min(0),
                    image_height.wrapping_sub(hint.bottom).min(0));
                hint.left = hint.left.max(0);
                hint.top = hint.top.max(0);
                need_crop = image_height > hint.height() || image_width > hint.width();
            }
            let max_texture = crate::wallpaper::gl_helper::max_texture_size()?;
            let need_scale = hint.height() > height || hint.height() > max_texture || hint.width() > max_texture;
            if need_scale {
                let scale = height as f32 / hint.height() as f32;
                if ((hint.width() as f32 * scale) as i32) < info.logical_width {
                    let screen_aspect = info.logical_height as f32 / info.logical_width as f32;
                    hint.bottom = (hint.width() as f32 * screen_aspect) as i32;
                    need_crop = true;
                }
            }
            if !need_crop && !need_scale {
                let copied = native_framework::native_file_utils::copy_file_deprecated(&source, &crop)?;
                if !copied { let _ = crop.delete().map_err(data::query_failure)?; }
                copied
            } else {
                match Self::decode_and_write(&source, &crop, hint, user, width, height, max_texture) {
                    Ok(()) => true,
                    Err(ref error) if native_throwable_sdk::is_exception(error) => false,
                    Err(error) => return Err(error),
                }
            }
        };
        if !success {
            log(6, "Unable to apply new wallpaper")?;
            let _ = crop.delete().map_err(data::query_failure)?;
        }
        if crop.exists().map_err(data::query_failure)? {
            let _ = native_framework::native_selinux::restorecon_file(Some(&crop))?;
        }
        Ok(())
    }

    fn decode_and_write(source: &FilePath, crop: &FilePath, hint: Rect, user: i32,
        width: i32, height: i32, max_texture: i32) -> Result<(), CallbackFailure> {
        if height == 0 {
            return Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec())));
        }
        let ratio = hint.height().wrapping_div(height);
        let mut sample = 1;
        while sample <= ratio / 2 { sample *= 2; }
        let mut estimate = hint;
        estimate.scale(1.0 / sample as f32);
        let height_ratio = height as f32 / estimate.height() as f32;
        let output_width = (estimate.width() as f32 * height_ratio) as i32;
        if output_width > max_texture {
            let new_height = (height as f32 / height_ratio) as i32;
            let new_width = (width as f32 / height_ratio) as i32;
            estimate = hint;
            estimate.left = estimate.left.wrapping_add(hint.width().wrapping_sub(new_width) / 2);
            estimate.top = estimate.top.wrapping_add(hint.height().wrapping_sub(new_height) / 2);
            estimate.right = estimate.left.wrapping_add(new_width);
            estimate.bottom = estimate.top.wrapping_add(new_height);
            estimate.scale(1.0 / sample as f32);
        }
        let safe_width = (estimate.width() as f32 * height_ratio) as i32;
        let safe_height = (estimate.height() as f32 * height_ratio) as i32;

        let record_name = if source.name().iter().copied().eq(data::SOURCE.encode_utf16()) {
            "decode_record"
        } else {
            "decode_lock_record"
        };
        let record = data::child(&data::directory(user)?, record_name)?;
        let _ = record.create_new_file().map_err(data::query_failure)?;
        let bitmap = decode_file_crop(source, sample,
            [estimate.left, estimate.top, estimate.right, estimate.bottom])?;
        let _ = record.delete().map_err(data::query_failure)?;
        let final_crop = bitmap.scaled_with_filter(safe_width, safe_height, true)?;

        use native_core_oj::native_file_output_stream::{api_failure, FileOutputStream};
        let file = FileOutputStream::open_file(crop).map_err(stream_failure)?;
        let mut buffered = None;
        let written = (|| {
            buffered = Some(native_core_oj::native_buffered_output_stream::for_file(&file, 32 * 1024)?);
            let output = buffered.as_ref().expect("original BufferedOutputStream assigned");
            let _ = final_crop.compress_to_buffered_file(1 /* PNG */, 100, output)?;
            output.flush().map_err(stream_failure)
        })();
        if let Some(buffered) = buffered {
            if let Err(error) = buffered.close() { ignore_close_failure(error.primary)?; }
        }
        if let Err(error) = file.close() { ignore_close_failure(api_failure(error))?; }
        written
    }
}

fn stream_failure(error: native_file_path_client::Failure) -> CallbackFailure {
    match error.into_policy_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

fn ignore_close_failure(error: native_file_path_client::Failure) -> Result<(), CallbackFailure> {
    if error.is_io() { return Ok(()); }
    let failure = stream_failure(error);
    if native_throwable_sdk::is_exception(&failure)
        && !native_throwable_sdk::borrowed_readout(&failure).is_some_and(|value| value.operations.runtime_exception) {
        Ok(())
    } else {
        Err(failure)
    }
}

impl crate::wallpaper::data_parser::WallpaperCropper for WallpaperCropper {
    fn generate_crop(&self,wallpaper:&WallpaperRecord)->Result<(),CallbackFailure> {
        // Original TimingsTraceAndSlog end is NOT a finally around exceptions.
        let timing=crate::native_timings_trace_and_slog::TimingsTraceAndSlog::with_tag("WallpaperCropper")?;
        timing.trace_begin("WPMS.generateCrop")?;
        self.generate(wallpaper)?;
        timing.trace_end()?;
        Ok(())
    }
}
