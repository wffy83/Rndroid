// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/ImageDecoder.java
// Copyright (C) 2017 The Android Open Source Project

//! Selected original ImageDecoder ByteArray/Asset sources and Bitmap/Drawable decode lifetime.
//! Native decode/Bitmap/gainmap ownership remains the same mature HWUI implementation.
#![deny(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use native_drawable_factory_client::DrawableInstanceHandle;
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::native_file_descriptor_abi;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_file_input_stream as file_stream;

#[cfg(not(native_framework_libcore))]
extern crate self as native_image_decoder;
#[cfg(not(native_framework_libcore))]
extern crate native_bitmap;
#[cfg(not(native_framework_libcore))]
extern crate native_color_space;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_compatibility;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_drawable;
#[cfg(not(native_framework_libcore))]
extern crate native_nine_patch;

#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_core_libart::native_close_guard as guard;
use native_utf16::EncodeUtf16 as _;
use crate::native_bitmap::Bitmap;
use crate::native_color_space::HeaderColor;
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::{Cause, BorrowedException};
use std::{cell::UnsafeCell, ffi::{c_char,c_void,CStr}, ptr::NonNull, sync::Arc};

#[repr(C)]
struct ErrorReceiver {
    context:*mut c_void,
    report:unsafe extern "C" fn(*mut c_void,i32,bool,*const c_char),
}
#[repr(C)]
struct Header {
    width:i32,height:i32,mime:*const c_char,color:i32,
    transform:[f32;9],parameters:[f64;7],
}
extern "C" {
    fn native_image_decoder_create_bytes(bytes:*const u8,length:usize,error:*const ErrorReceiver)->*mut c_void;
    fn native_image_decoder_create_fd(fd: i32, error: *const ErrorReceiver) -> *mut c_void;
    fn native_image_decoder_sampled_size(object: *mut c_void, sample: i32, dimensions: *mut [i32; 2]);
    fn native_image_decoder_decode_crop(object: *mut c_void, width: i32, height: i32,
        crop: *const [i32; 4], error: *const ErrorReceiver) -> crate::native_bitmap::NativeCreation;
    fn native_image_decoder_header(object:*mut c_void)->Header;
    fn native_image_decoder_decode_bitmap(object:*mut c_void,mutable:bool,target_srgb:bool,
        error:*const ErrorReceiver)->crate::native_bitmap::NativeCreation;
    fn native_image_decoder_delete(object:*mut c_void);
}
struct Errors { failure:Option<CallbackFailure> }

// ABI-INTEROP: throw_exception
unsafe extern "C" fn report_error(context:*mut c_void,tag:i32,prefix:bool,message:*const c_char) {
    let errors=&mut *context.cast::<Errors>();
    if errors.failure.is_some() { return; }
    let mut units=Vec::new();
    let length=if message.is_null() {0} else {CStr::from_ptr(message).to_bytes().len()};
    if units.try_reserve_exact(length+32).is_err() {
        errors.failure=Some(native_throwable_sdk::out_of_memory_failure());return;
    }
    if !message.is_null() {
        let bytes=CStr::from_ptr(message).to_bytes();
        // These HWUI error texts are literal ASCII and dimensions/result names.
        units.extend(bytes.iter().map(|byte|u16::from(*byte)));
    }
    let original=match tag {
        1=>if message.is_null() { native_throwable_sdk::out_of_memory_failure() }
            else { native_throwable_sdk::out_of_memory_message(Some(&units)) },
        2=>native_throwable_sdk::io_message(Some(&units)),
        3=>native_throwable_sdk::illegal_state_message(Some(&units)),
        4|5=>{
            if !prefix { units.clear(); }
            units.extend(if tag==4 { "Input was incomplete." } else { "Input contained an error." }.encode_utf16());
            let cause=Cause { context:std::ptr::null_mut(),release:None,describe:None,print_stack:None,
                readout:BorrowedException::UNAVAILABLE };
            let failure=native_core_oj::native_throwable_sdk::constructor_failure(
                native_core_oj::native_throwable_sdk_owner::io_subclass_message_cause(
                    "android.graphics.ImageDecoder$DecodeException",Some(&units),cause));
            failure
        },
        _=>CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "ImageDecoder HEVC P010 capability branch is not paired")),
    };
    errors.failure=Some(original);
}
struct Decoder { native:NonNull<c_void> }
struct DecoderLifetime { decoder:Decoder, guard:guard::CloseGuard, mutable:bool }
struct SourceTrace(bool);
impl Drop for SourceTrace {
    fn drop(&mut self) { if self.0 { native_trace_client::trace_end(1<<13); } }
}
impl Drop for DecoderLifetime {
    fn drop(&mut self) { self.guard.close(); }
}
impl Drop for Decoder {
    fn drop(&mut self) { unsafe { native_image_decoder_delete(self.native.as_ptr()); } }
}
fn boundary(message:&'static str)->CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,message))
}
fn open_decoder(object: *mut c_void) -> Result<DecoderLifetime, CallbackFailure> {
    let decoder = Decoder { native: NonNull::new(object)
        .ok_or_else(|| boundary("ImageDecoder native create returned no object or original failure"))? };
    let guard = guard::CloseGuard::get();
    let decoder = DecoderLifetime { decoder, guard, mutable: false };
    decoder.guard.open_literal(guard::Closer::Close, None)
        .map_err(|_| boundary("ImageDecoder CloseGuard native capture failure"))?;
    Ok(decoder)
}
/// Original createSource(byte[]) then decodeBitmap(source,listener). The listener
/// sees the actual ColorSpace header after the caller's mutable-required field
/// assignment; true selects its original setTargetColorSpace(SRGB).
/// The byte array stays live until the borrowing decoder closes.
pub fn decode_bitmap(bytes:Vec<u8>,mutable:bool,
    header_listener:&mut dyn FnMut(Option<&HeaderColor>)->Result<bool,CallbackFailure>)
    ->Result<Arc<Bitmap>,CallbackFailure> {
    struct End;
    impl Drop for End { fn drop(&mut self) { native_trace_client::trace_end(1<<13); } }
    native_trace_client::trace_begin(1<<13,Some("ImageDecoder#decodeBitmap"));
    let _end=End;
    let errors=UnsafeCell::new(Errors { failure:None });
    let receiver=ErrorReceiver { context:errors.get().cast(),report:report_error };
    let object=unsafe { native_image_decoder_create_bytes(
        bytes.as_ptr(),bytes.len(),&receiver) };
    if let Some(error)=unsafe { (*errors.get()).failure.take() } { return Err(error); }
    let mut decoder = open_decoder(object)?;
    let header=unsafe { native_image_decoder_header(decoder.decoder.native.as_ptr()) };
    // callHeaderDecoded creates its Size and MIME before getColorSpace and listener.
    let _size=[header.width,header.height];
    let mut mime=Vec::new();
    if !header.mime.is_null() {
        let bytes=unsafe { CStr::from_ptr(header.mime) }.to_bytes();
        mime.try_reserve_exact(bytes.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        mime.extend(bytes.iter().map(|byte|u16::from(*byte)));
    }
    let color=crate::native_color_space::header_color(header.color,header.transform,header.parameters)
        .map_err(|error|error.into_callback_failure())?;
    // Caller has set mMutable=!hardware before original color management.
    // ByteArraySource.getDensity() is DENSITY_NONE, so computeDensity returns 0
    // before native decoding; no Display/Resources/default density query here.
    decoder.mutable=mutable;
    let target_srgb=header_listener(color.as_ref())?;
    // Original ImageDecoderSourceTrace is entered after the header callback,
    // before computeDensity/native decode and closed before decoder.close().
    let tracing=native_trace_client::is_tag_enabled(1<<13);
    if tracing {
        use std::fmt::Write;
        let mut description=String::new();
        description.try_reserve_exact(128).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        write!(description,"ID#w={};h={};src=ByteArraySource{{len={}}}",
            header.width,header.height,bytes.len()).expect("format into reserved original trace text");
        native_trace_client::trace_begin(1<<13,Some(&description));
    }
    let source_trace=SourceTrace(tracing);
    let created=unsafe { native_image_decoder_decode_bitmap(decoder.decoder.native.as_ptr(),decoder.mutable,target_srgb,&receiver) };
    if let Some(error)=unsafe { (*errors.get()).failure.take() } {
        unsafe { Bitmap::discard_native_result(created); }
        return Err(error);
    }
    let bitmap=unsafe { Bitmap::from_image_decoder(created) }?
        .ok_or_else(||boundary("ImageDecoder decodeBitmap returned null without its original failure"))?;
    bitmap.set_density(0);
    // Decoder close precedes the outer trace finally, including every error path.
    drop(source_trace);
    drop(decoder);
    Ok(bitmap)
}

fn target_dimension(original: i32, sample: i32, sampled: i32) -> i32 {
    if sample >= original { return 1; }
    let target = original / sample;
    if sampled == target || sampled.wrapping_mul(sample).wrapping_sub(original).wrapping_abs() < sample {
        sampled
    } else {
        target
    }
}

fn file_failure(error: file_stream::Error) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

/// FileSource decodeBitmap with the two original header choices used by WallpaperCropper.
/// The file and allocator remain the existing ImageDecoder and HWUI owners.
pub fn decode_file_crop(file: &native_file_path_client::FilePath, sample: i32, crop: [i32; 4])
    -> Result<Arc<Bitmap>, CallbackFailure> {
    native_trace_client::trace_begin(1 << 13, Some("ImageDecoder#decodeBitmap"));
    let _decode_trace = SourceTrace(true);
    let stream = file_stream::FileInputStream::open(file.as_utf16()).map_err(file_failure)?;
    let decoded = (|| {
        let errors = UnsafeCell::new(Errors { failure: None });
        let receiver = ErrorReceiver { context: errors.get().cast(), report: report_error };
        let fd = unsafe { native_file_descriptor_abi::native_file_descriptor_get(stream.borrowed_descriptor()) };
        let object = unsafe { native_image_decoder_create_fd(fd, &receiver) };
        if let Some(error) = unsafe { (*errors.get()).failure.take() } { return Err(error); }
        let decoder = open_decoder(object)?;
        let header = unsafe { native_image_decoder_header(object) };
        let _color = crate::native_color_space::header_color(header.color, header.transform, header.parameters)
            .map_err(|error| error.into_callback_failure())?;
        if sample <= 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&"sampleSize must be positive".to_utf16_vec())));
        }
        let mut sampled = [0; 2];
        unsafe { native_image_decoder_sampled_size(object, sample, &mut sampled); }
        let width = target_dimension(header.width, sample, sampled[0]);
        let height = target_dimension(header.height, sample, sampled[1]);
        let [left, top, right, bottom] = crop;
        if left < 0 || top < 0 || right > width || bottom > height {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &format!("Subset Rect({left}, {top} - {right}, {bottom}) not contained by scaled image bounds: ({width} x {height})").to_utf16_vec())));
        }
        let trace = native_trace_client::is_tag_enabled(1 << 13);
        if trace {
            native_trace_client::trace_begin(1 << 13, Some(&format!("ID#w={};h={};src=FileSource{{file={}}}",
                header.width, header.height, String::from_utf16_lossy(file.as_utf16()))));
        }
        let _source_trace = SourceTrace(trace);
        let created = unsafe { native_image_decoder_decode_crop(decoder.decoder.native.as_ptr(),
            width, height, &crop, &receiver) };
        if let Some(error) = unsafe { (*errors.get()).failure.take() } {
            unsafe { Bitmap::discard_native_result(created); }
            return Err(error);
        }
        let bitmap = unsafe { Bitmap::from_image_decoder(created) }?
            .ok_or_else(|| boundary("ImageDecoder file decode returned null without its original failure"))?;
        bitmap.set_density(0);
        Ok(bitmap)
    })();
    if let Err(error) = stream.close() {
        if !error.is_io() { return Err(file_failure(error)); }
    }
    decoded
}

/// The original AssetInputStream used by AssetInputStreamSource, with its SAME Asset.
/// # Safety
/// Invoke each native borrow exactly once, synchronously, with the original live
/// Asset pinned only for that native call. Neither pointer nor callback escapes.
/// close is the same idempotent stream close, not a copied file/bytes substitute.
#[cfg(not(native_framework_libcore))]
pub unsafe trait AssetInputStream: Send + Sync {
    /// Loans the original native Asset for one synchronous create/decode call.
    fn with_native_asset(&self, body: &mut dyn FnMut(*mut c_void));
    /// Original IoUtils.closeQuietly on this same AssetInputStream.
    fn close(&self);
}

/// Original AssetInputStream retained by the Framework decoder.
#[cfg(native_framework_libcore)]
pub(crate) type DecodeAsset = Arc<crate::native_system_resources::AssetInputStream>;
/// Original AssetInputStream retained by the standalone decoder.
#[cfg(not(native_framework_libcore))]
pub type DecodeAsset = Arc<dyn AssetInputStream>;

/// Original one-use source with its original Resources, TypedValue density and monitor.
pub struct AssetInputStreamSource {
    monitor: native_monitor_client::Monitor,
    input: std::sync::Mutex<Option<DecodeAsset>>,
    resources: crate::native_graphics_drawable::DrawableResources,
    assets: native_framework_resources::ResourceAssets,
    density: i32,
    input_stream_source: bool,
}
impl AssetInputStreamSource {
    /// Takes the SAME stream. Maps only TypedValue DEFAULT/NONE as the original ctor.
    pub fn new(input: DecodeAsset,
        resources: crate::native_graphics_drawable::DrawableResources,
        assets: native_framework_resources::ResourceAssets, density: i32) -> Arc<Self> {
        Arc::new(Self { monitor: native_monitor_client::Monitor::new(),
            input: std::sync::Mutex::new(Some(input)), resources, assets,
            density: if density == 0 { 160 } else if density == 0xffff { 0 } else { density },
            input_stream_source: false })
    }
    /// Original BitmapDrawable InputStreamSource for its concrete AssetInputStream.
    /// Density is already mapped from TypedValue; zero means Bitmap.DENSITY_NONE.
    /// This source consumes the stream once but its caller, not ImageDecoder, closes it.
    pub fn for_bitmap(input: DecodeAsset,
        resources: crate::native_graphics_drawable::DrawableResources,
        assets: native_framework_resources::ResourceAssets, density: i32) -> Arc<Self> {
        Arc::new(Self { monitor: native_monitor_client::Monitor::new(),
            input: std::sync::Mutex::new(Some(input)), resources, assets, density,
            input_stream_source: true })
    }
    fn create(self: &Arc<Self>, prefer_animation: bool) -> Result<(AssetDecoder, bool, bool), CallbackFailure> {
        // Original synchronized createImageDecoder covers take, nCreate and
        // assigning the stream to that decoder. No storage Mutex spans callbacks.
        let _monitor = self.monitor.enter();
        let input = { self.input.lock().unwrap().take() };
        let input = input.ok_or_else(|| native_throwable_sdk::io_message(
            Some(&if self.input_stream_source { "Cannot reuse InputStreamSource" }
                else { "Cannot reuse AssetInputStreamSource" }.to_utf16_vec())))?;
        let mut result = AssetDecoder { decoder: None, guard: None, input,
            owns_input: !self.input_stream_source };
        let errors = UnsafeCell::new(Errors { failure: None });
        let receiver = ErrorReceiver { context: errors.get().cast(), report: report_error };
        let mut animated = false;
        let mut nine_patch = false;
        let mut created = None;
        result.input.with_native_asset(&mut |asset| {
            // This original JNI replacement is the entire native borrow. Do not
            // invoke Resources/header/factory while the stream's data lock is held.
            created = Some(unsafe { native_image_decoder_create_asset(
                asset, &receiver, prefer_animation, self.input_stream_source,
                &mut animated, &mut nine_patch) });
        });
        let object = created.ok_or_else(|| boundary("original Asset create borrow did not run"))?;
        result.decoder = NonNull::new(object).map(|native| Decoder { native });
        if let Some(error) = unsafe { (*errors.get()).failure.take() } { return Err(error); }
        if result.decoder.is_none() {
            return Err(boundary("ImageDecoder Asset create returned no object or original failure"));
        }
        result.guard.insert(guard::CloseGuard::get()).open_literal(guard::Closer::Close, None)
            .map_err(|_| boundary("ImageDecoder CloseGuard native capture failure"))?;
        Ok((result, animated, nine_patch))
    }
}

extern "C" {
    // ABI-INTEROP: ImageDecoder_nCreateAsset, ImageDecoder_nCreateInputStream
    fn native_image_decoder_create_asset(asset: *mut c_void, error: *const ErrorReceiver,
        prefer_animation: bool, input_stream_source: bool, animated: *mut bool, nine_patch: *mut bool) -> *mut c_void;
    // ABI-INTEROP: ImageDecoder_nDecodeBitmap
    fn native_image_decoder_decode_drawable_bitmap(object: *mut c_void, width: i32, height: i32,
        error: *const ErrorReceiver) -> crate::native_bitmap::NativeCreation;
    // ABI-INTEROP: ImageDecoder_nGetPadding
    fn native_image_decoder_padding(object: *mut c_void, padding: *mut i32);
}
// The stream is the decoder's original mInputStream, not Source's consumed field.
// Drop models close(): CloseGuard first, native decoder next, owned stream last.
struct AssetDecoder {
    decoder: Option<Decoder>,
    guard: Option<guard::CloseGuard>,
    input: DecodeAsset,
    owns_input: bool,
}
impl Drop for AssetDecoder {
    fn drop(&mut self) {
        if let Some(guard) = self.guard.as_ref() {
            guard.close();
        }
        drop(self.decoder.take());
        if self.owns_input { self.input.close(); }
    }
}

/// ResourcesImpl's original AssetInputStream decodeDrawable path. Its real header
/// callback sets ALLOCATOR_SOFTWARE, not mutable/resize/unpremul/postprocessing.
/// Decoder, input, original Source and each returned Throwable retain their real
/// owners through normal/failure cleanup. The caller keeps its original IO catch.
pub fn decode_asset_drawable(source: Arc<AssetInputStreamSource>)
    -> Result<DrawableInstanceHandle, CallbackFailure> {
    decode_source(source, true, true, |bitmap, padding, source| {
        crate::native_graphics_drawable::decoded_image_for_resources(bitmap, padding,
            source.assets.clone(), source.resources.clone())
    })
}

/// Original ImageDecoder.decodeBitmap for BitmapDrawable's concrete resource stream.
/// The original Bitmap returns before decoder close; the caller closes its same stream.
/// Animation selection prefers the still image, without constructing a Drawable wrapper.
pub fn decode_asset_bitmap(source: Arc<AssetInputStreamSource>, out_padding: Option<&mut [i32; 4]>)
    -> Result<Arc<Bitmap>, CallbackFailure>
{
    decode_source(source, false, out_padding.is_some(), |bitmap, padding, _| {
        if let (Some(out), Some(padding)) = (out_padding, padding) {
            *out = padding;
        }
        Ok(bitmap)
    })
}

fn decode_source<R>(source: Arc<AssetInputStreamSource>, prefer_animation: bool, read_padding: bool,
    finish: impl FnOnce(Arc<Bitmap>, Option<[i32; 4]>, &AssetInputStreamSource) -> Result<R, CallbackFailure>)
    -> Result<R, CallbackFailure> {
    struct End;
    impl Drop for End { fn drop(&mut self) { native_trace_client::trace_end(1 << 13); } }
    native_trace_client::trace_begin(1 << 13, Some(if prefer_animation {
        "ImageDecoder#decodeDrawable" } else { "ImageDecoder#decodeBitmap" }));
    let _end = End;
    let (decoder, animated, nine_patch) = source.create(prefer_animation)?;
    let native = decoder.decoder.as_ref().expect("successful original constructor").native.as_ptr();
    let header = unsafe { native_image_decoder_header(native) };
    // callHeaderDecoded: Size and MIME precede ColorSpace and the original
    // Resources listener's allocator assignment. All are OUTSIDE stream borrow.
    let _size = [header.width, header.height];
    let mut mime = Vec::new();
    if !header.mime.is_null() {
        let text = unsafe { CStr::from_ptr(header.mime) }.to_bytes();
        mime.try_reserve_exact(text.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        mime.extend(text.iter().map(|byte| u16::from(*byte)));
    }
    let _color = crate::native_color_space::header_color(header.color, header.transform, header.parameters)
        .map_err(|error| error.into_callback_failure())?;
    let tracing = native_trace_client::is_tag_enabled(1 << 13);
    if tracing {
        use std::fmt::Write;
        let mut description = String::new();
        description.try_reserve_exact(128).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        write!(description, "ID#w={};h={};src={}{{s=null}}", header.width, header.height,
            if source.input_stream_source { "InputStream" } else { "AssetInputStream" })
            .expect("format into reserved original trace text");
        native_trace_client::trace_begin(1 << 13, Some(&description));
    }
    let _source_trace = SourceTrace(tracing);
    // Listener changed only allocator: requestedResize/unpremul/mutable are the
    // actual original defaults, not guesses at configuration or encoded data.
    let mut density = source.density;
    let mut width = header.width;
    let mut height = header.height;
    if density != 0 && !nine_patch {
        let noncompat = source.resources.density_metrics().map_err(asset_resource_failure)?[1];
        if noncompat != density {
            let destination = source.resources.density_metrics().map_err(asset_resource_failure)?[0];
            if density != destination && !(density < destination &&
                crate::native_graphics_compatibility::native_graphics_compatibility_target_sdk() >= 28) {
                let scale = destination as f32 / density as f32;
                width = ((width as f32 * scale + 0.5) as i32).max(1);
                height = ((height as f32 * scale + 0.5) as i32).max(1);
                density = destination;
            }
        }
    }
    if prefer_animation && animated {
        return Err(boundary("selected ImageDecoder AnimatedImageDrawable constructor is not paired"));
    }
    let errors = UnsafeCell::new(Errors { failure: None });
    let receiver = ErrorReceiver { context: errors.get().cast(), report: report_error };
    let mut created = None;
    decoder.input.with_native_asset(&mut |_| {
        created = Some(unsafe { native_image_decoder_decode_drawable_bitmap(
            native, width, height, &receiver) });
    });
    let created = created.ok_or_else(|| boundary("original Asset decode borrow did not run"))?;
    if let Some(error) = unsafe { (*errors.get()).failure.take() } {
        unsafe { Bitmap::discard_native_result(created); }
        return Err(error);
    }
    let bitmap = unsafe { Bitmap::from_image_decoder(created) }?.ok_or_else(||
        boundary("ImageDecoder drawable decode returned null without its original failure"))?;
    bitmap.set_density(density);
    let padding = if read_padding && bitmap.nine_patch_chunk().as_ref().map_or(false, |chunk|
        crate::native_nine_patch::NinePatch::is_nine_patch_chunk(Some(chunk.as_slice()))) {
        let mut padding = [0; 4];
        unsafe { native_image_decoder_padding(native, padding.as_mut_ptr()); }
        Some(padding)
    } else { None };
    // SAME Bitmap reaches the already-paired native Drawable factory before the
    // source trace ends and decoder close, never while holding the stream lock.
    finish(bitmap, padding, source.as_ref())
}
fn asset_resource_failure(error: native_framework_resources::PackageResourcesError) -> CallbackFailure {
    match error {
        native_framework_resources::PackageResourcesError::Original { failure, .. } => failure,
        error => CallbackFailure::new(error),
    }
}
