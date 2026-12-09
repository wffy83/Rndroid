// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Bitmap.java
// Copyright (C) 2006 The Android Open Source Project

//! Original selected BitmapFactory(AssetInputStream, null/default Options) and Bitmap
//! pixels/scaling, backed by the existing shared HWUI BitmapWrapper owner.

#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::native_file_descriptor_abi;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_file_input_stream as file_stream;

#[cfg(not(native_framework_libcore))]
extern crate self as native_bitmap;
#[cfg(not(native_framework_libcore))]
extern crate native_canvas;
#[cfg(not(native_framework_libcore))]
extern crate native_color_space;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_paint;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_shader;
#[cfg(not(native_framework_libcore))]
extern crate native_hardware_buffer;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_render_node;
#[cfg(not(native_framework_libcore))]
extern crate native_strictmode_runtime;

#[cfg(target_os = "android")]
mod parcel;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_color_space::HeaderColor;
use std::{cell::UnsafeCell,ffi::{c_char,c_void,CStr},sync::{Arc,Mutex,atomic::{AtomicBool,AtomicI32,Ordering}}};
mod sdk_owner;
#[cfg(native_framework_libcore)]
mod picture_sdk_owner;

// The same original allocating Bitmap also supplies BitmapShader's synchronous
// typed borrow. No second Bitmap, copied config or independently retained peer.
#[cfg(not(native_framework_libcore))]
unsafe impl crate::native_graphics_shader::ShaderBitmap for Bitmap {
    fn is_recycled(&self) -> bool { Bitmap::is_recycled(self) }
    fn config(&self) -> Result<Option<i32>, CallbackFailure> { Bitmap::config(self) }
    unsafe fn with_native_peer(&self, callback: &mut dyn FnMut(*mut c_void)) -> Result<(), CallbackFailure> {
        self.with_live_peer("BitmapShader's bitmap has been recycled", callback)
    }
}

// Original BaseCanvas receives this SAME final Bitmap object. The Rust borrow
// expresses that argument without making RenderNode depend on BitmapFactory's
// Resources/Drawable constructor chain. No fields/peer/source are copied.
#[cfg(not(native_framework_libcore))]
unsafe impl crate::native_canvas::CanvasBitmapPeer for Bitmap {
    fn is_recycled(&self)->bool { Bitmap::is_recycled(self) }
    fn object_to_string_utf16(&self)->Result<Vec<u16>,CallbackFailure> {
        Bitmap::object_to_string_utf16(self)
    }
    fn is_premultiplied(&self)->Result<bool,CallbackFailure> { Bitmap::is_premultiplied(self) }
    fn config(&self)->Result<Option<i32>,CallbackFailure> { Bitmap::config(self) }
    fn has_alpha(&self)->Result<bool,CallbackFailure> { Bitmap::has_alpha(self) }
    fn byte_count(&self)->Result<i32,CallbackFailure> { Bitmap::byte_count(self) }
    fn width(&self)->i32 { Bitmap::width(self) }
    fn height(&self)->i32 { Bitmap::height(self) }
    fn density(&self)->i32 { Bitmap::density(self) }
    fn is_mutable(&self)->bool { self.mutable }
    fn set_density(&self,density:i32) { Bitmap::set_density(self,density); }
    unsafe fn with_pixels(&self, draw: &mut dyn FnMut()) {
        Bitmap::with_pixels(self, draw);
    }
    unsafe fn with_canvas_peer(&self, receiver: &mut dyn FnMut(*mut c_void))
        -> Result<(), CallbackFailure> {
        Bitmap::with_canvas_peer(self, receiver)
    }
}

impl Bitmap {
    /// Serializes the synchronous raster operation with the original pixel owner.
    /// # Safety
    /// Drawing may access native pixels but must not reenter this Bitmap.
    pub(crate) unsafe fn with_pixels(&self, draw: &mut dyn FnMut()) {
        #[cfg(native_framework_libcore)]
        let fields = self.lock_canvas_pixels();
        #[cfg(native_framework_libcore)]
        let _write = fields.write();
        #[cfg(not(native_framework_libcore))]
        let _fields = self.fields.lock().unwrap();
        draw();
    }

    /// Borrows the original Bitmap peer for a synchronous Canvas operation.
    /// # Safety
    /// The native caller retains the Bitmap and may not keep the pointer or reenter it.
    pub(crate) unsafe fn with_canvas_peer(&self, receiver: &mut dyn FnMut(*mut c_void))
        -> Result<(), CallbackFailure> {
        let fields = self.fields.lock().unwrap();
        if fields.recycled {
            drop(fields);
            return Err(self.recycled_canvas_failure());
        }
        receiver(fields.peer);
        Ok(())
    }

    pub(crate) fn recycled_canvas_failure(&self) -> CallbackFailure {
        match self.object_to_string_utf16() {
            Ok(description) => {
                let mut message = "Canvas: trying to use a recycled bitmap ".to_utf16_vec();
                message.extend(description);
                native_throwable_sdk::runtime_exception_message(Some(&message))
            }
            Err(failure) => failure,
        }
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn lock_canvas_pixels(&self) -> CanvasPixels<'_> {
        CanvasPixels(self.fields.lock().unwrap())
    }

    // The peer allocation survives recycle and is never replaced. The caller
    // retains this Bitmap until HWUI has taken its own gate reference.
    #[cfg(native_framework_libcore)]
    pub(crate) fn peer_for_recording(&self) -> *mut c_void {
        self.fields.lock().unwrap().peer
    }
}

/// The original Bitmap lock covering a synchronous native pixel access.
#[cfg(native_framework_libcore)]
pub(crate) struct CanvasPixels<'a>(std::sync::MutexGuard<'a, Fields>);

#[cfg(native_framework_libcore)]
impl CanvasPixels<'_> {
    pub(crate) fn live_peer(&self) -> Option<*mut c_void> {
        (!self.0.recycled).then_some(self.0.peer)
    }

    pub(crate) fn write(&self) -> CanvasPixelWrite<'_> {
        unsafe { native_bitmap_peer_lock_pixels(self.0.peer); }
        CanvasPixelWrite(&self.0)
    }
}

#[cfg(native_framework_libcore)]
pub(crate) struct CanvasPixelWrite<'a>(&'a Fields);

#[cfg(native_framework_libcore)]
impl Drop for CanvasPixelWrite<'_> {
    fn drop(&mut self) {
        unsafe { native_bitmap_peer_unlock_pixels(self.0.peer); }
    }
}

#[cfg(native_framework_libcore)]
extern "C" {
    // ABI-INTEROP: CanvasJNI::setBitmap
    fn native_bitmap_peer_lock_pixels(peer: *mut c_void);
    // ABI-INTEROP: CanvasJNI::setBitmap
    fn native_bitmap_peer_unlock_pixels(peer: *mut c_void);
}

#[repr(C)]
/// Original mature HWUI Bitmap peer creation result at the Rust/C++ language edge.
pub struct NativeCreation {
    /// One owned same BitmapWrapper peer, nonnull on bitmap success.
    pub peer:*mut c_void,
    /// Original allocation/argument outcome, zero on a legal decode-null.
    pub failure:i32,
}
type Creation = NativeCreation;
#[repr(C)]
struct Info { width:i32,height:i32,immutable:bool }
#[repr(C)]
struct DefaultOptionsWire {
    context:*mut c_void,
    publish:unsafe extern "C" fn(*mut c_void,i32,i32,*const c_char,i32,*const ColorProfile)->i32,
    only_bounds:bool,
    preferred_config:i32,
}
#[repr(C)]
struct ColorProfile { kind:i32,transform:[f32;9],parameters:[f64;7] }
#[repr(C)]
struct InputStreamWire {
    context:*mut c_void,
    read:unsafe extern "C" fn(*mut c_void,*mut c_void,usize)->i32,
    skip:unsafe extern "C" fn(*mut c_void,i64,*mut i64)->bool,
}
#[repr(C)]
struct OutputStreamWire{
    context:*mut c_void,
    write:unsafe extern "C" fn(*mut c_void,*const c_void,usize)->bool,
    flush:unsafe extern "C" fn(*mut c_void),
}
struct StreamWrite<'a>{
    stream: CompressOutput<'a>,
    // A missing native throwable producer is not an original Java exception
    // which the mature adapter may describe/clear. Keep that true boundary.
    failure:Option<CallbackFailure>,
}
enum CompressOutput<'a> {
    ByteArray(&'a native_core_oj::native_byte_array_output_stream::ByteArrayOutputStream),
    File(&'a native_core_oj::native_file_output_stream::FileOutputStream),
    BufferedFile(&'a native_core_oj::native_buffered_output_stream::BufferedOutputStream),
}
impl CompressOutput<'_> {
    fn write(&self, bytes: &[u8]) -> Result<(), CallbackFailure> {
        match self {
            Self::ByteArray(stream) => stream.write_bytes(bytes),
            Self::File(stream) => stream.write(bytes).map_err(|error| match error.into_uncaught() {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(error) => CallbackFailure::new(error),
            }),
            Self::BufferedFile(stream) => stream.write(bytes).map_err(file_operation_failure),
        }
    }
    fn flush(&self) -> Result<(), CallbackFailure> {
        match self {
            Self::ByteArray(stream) => stream.flush(),
            Self::File(_) => Ok(()), // FileOutputStream inherits OutputStream.flush.
            Self::BufferedFile(stream) => stream.flush().map_err(file_operation_failure),
        }
    }
}
fn file_operation_failure(error: native_file_path_client::Failure) -> CallbackFailure {
    match error.into_policy_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn has_adapter_throwable(error:&CallbackFailure)->bool{
    native_throwable_sdk::borrowed_readout(error)
        .map_or(false,|readout|!readout.context.is_null())
}
// ExceptionDescribe clears real thrown objects, including a Throwable raised
// while printing. An unavailable readout/Native formatter capability is not a
// Java exception and must escape rather than turn into decode-null/false.
fn describe_and_clear_adapter_exception(error:CallbackFailure)->Result<(),CallbackFailure>{
    if !has_adapter_throwable(&error){return Err(error);}
    match native_throwable_sdk::print_callback_failure(&error){
        Ok(())=>Ok(()),
        Err(print_error) if has_adapter_throwable(&print_error)=>Ok(()),
        Err(print_error)=>Err(print_error),
    }
}
// ABI-INTEROP: SkJavaOutputStream::write
unsafe extern "C" fn write_stream(context:*mut c_void,bytes:*const c_void,length:usize)->bool{
    let state=&mut *context.cast::<StreamWrite<'_>>();
    let bytes=if length==0{&[]}else{std::slice::from_raw_parts(bytes.cast::<u8>(),length)};
    match state.stream.write(bytes){
        Ok(())=>true,
        Err(error)=>{
            if let Err(error)=describe_and_clear_adapter_exception(error){
                if state.failure.is_none(){state.failure=Some(error);}
            }
            false
        }
    }
}
// ABI-INTEROP: SkJavaOutputStream::flush
unsafe extern "C" fn flush_stream(context:*mut c_void){
    let state=&mut *context.cast::<StreamWrite<'_>>();
    if let Err(error)=state.stream.flush(){
        // Unlike write, the original adapter does not describe/clear a flush
        // exception. Its pending Throwable escapes nativeCompress, with no
        // Java normal-only traceEnd. The concrete BAOS implementation is empty.
        if state.failure.is_none(){state.failure=Some(error);}
    }
}
struct StreamRead<'a> {
    stream:&'a file_stream::FileInputStream,
    temporary:Vec<u8>,
    failure:Option<CallbackFailure>,
}
impl StreamRead<'_> {
    fn exception(&mut self,error:file_stream::Error) {
        let error=file_failure(error);
        if let Err(error)=describe_and_clear_adapter_exception(error){
            if self.failure.is_none(){self.failure=Some(error);}
        }
    }
}
// ABI-INTEROP: doRead
unsafe extern "C" fn read_stream(context:*mut c_void,output:*mut c_void,size:usize)->i32 {
    let state=&mut *context.cast::<StreamRead<'_>>();
    if state.failure.is_some() { return -2; }
    let count=size.min(state.temporary.len());
    match state.stream.read(&mut state.temporary[..count]) {
        Ok(read)=> {
            if read>0 { std::ptr::copy_nonoverlapping(state.temporary.as_ptr(),output.cast(),read as usize); }
            read
        }
        Err(error)=> { state.exception(error);-2 }
    }
}
// ABI-INTEROP: doSkip
unsafe extern "C" fn skip_stream(context:*mut c_void,size:i64,output:*mut i64)->bool {
    let state=&mut *context.cast::<StreamRead<'_>>();
    if state.failure.is_some() { return false; }
    match state.stream.skip(size) {
        Ok(skipped)=> { output.write(skipped);true }
        Err(error)=> { state.exception(error);false }
    }
}
extern "C" {
    fn native_bitmap_peer_create(width:i32,height:i32,config:i32,color_space:*mut c_void)->Creation;
    fn native_bitmap_decode_bytes_default(data:*const u8,length:usize)->Creation;
    fn native_bitmap_decode_bytes_options(data:*const u8,length:usize,options:*const DefaultOptionsWire)->Creation;
    fn native_bitmap_peer_copy(peer:*mut c_void,config:i32,mutable:bool,task_snapshot:bool)->Creation;
    fn native_bitmap_peer_set_premultiplied(peer:*mut c_void,premultiplied:bool);
    fn native_bitmap_peer_copy_pixels_from_buffer(peer:*mut c_void,data:*const u8,remaining:usize)->bool;
    fn native_bitmap_peer_copy_pixels_to_buffer(peer:*mut c_void,data:*mut u8,remaining:usize)->bool;
    fn native_bitmap_peer_get_pixel(peer:*mut c_void,x:i32,y:i32)->i32;
    fn native_bitmap_peer_erase(peer:*mut c_void,color:i32);
    fn native_bitmap_decode_asset_default(asset:*mut c_void,options:*const DefaultOptionsWire)->Creation;
    fn native_bitmap_decode_fd_default(descriptor:i32,options:*const DefaultOptionsWire)->Creation;
    fn native_bitmap_is_seekable(descriptor:i32)->bool;
    fn native_bitmap_decode_stream_default(input:*const InputStreamWire,options:*const DefaultOptionsWire)->Creation;
    fn native_bitmap_peer_destroy(peer:*mut c_void);
    fn native_bitmap_peer_recycle(peer:*mut c_void);
    fn native_bitmap_peer_info(peer:*mut c_void)->Info;
    fn native_bitmap_peer_color_profile(peer:*mut c_void)->ColorProfile;
    fn native_bitmap_peer_scale(peer:*mut c_void,width:i32,height:i32,filter:bool)->Creation;
    fn native_bitmap_peer_get_pixels(peer:*mut c_void,pixels:*mut i32);
    fn native_bitmap_peer_row_bytes(peer:*mut c_void)->i32;
    fn native_bitmap_peer_config(peer:*mut c_void)->i32;
    fn native_bitmap_peer_is_premultiplied(peer:*mut c_void)->bool;
    fn native_bitmap_peer_has_alpha(peer:*mut c_void)->bool;
    // ABI-INTEROP: Bitmap_hasMipMap / Bitmap_setHasMipMap
    fn native_bitmap_peer_has_mipmap(peer:*mut c_void)->bool;
    fn native_bitmap_peer_set_has_mipmap(peer:*mut c_void,value:bool);
    fn native_bitmap_peer_set_has_alpha(peer: *mut c_void, value: bool, premultiplied: bool);
    fn native_bitmap_peer_compress(peer:*mut c_void,format:i32,quality:i32,
        stream:*const OutputStreamWire,storage:*mut c_void,capacity:usize)->bool;
}
/// Selected BitmapFactory.Options: original freshly constructed defaults, with
/// only the cropper's bounds flag exposed. Other decoder inputs are not implemented.
pub struct DecodeOptions {
    /// Original inPreferredConfig, initially ARGB_8888 (and legally nullable).
    pub in_preferred_config:Option<i32>,
    /// Original inJustDecodeBounds, initially false.
    pub in_just_decode_bounds:bool,
    /// Original outWidth, initially zero and reset to -1 when native decode begins.
    pub out_width:i32,
    /// Original outHeight, initially zero and reset to -1 when native decode begins.
    pub out_height:i32,
    /// Original nullable outMimeType, populated before Config and ColorSpace.
    pub out_mime_type:Option<Vec<u16>>,
    /// Original nullable Bitmap.Config native integer, not a second native config owner.
    pub out_config:Option<i32>,
    /// The same shared ColorSpace.get(Named) object returned by GraphicsJNI.
    pub out_color_space:Option<Arc<HeaderColor>>,
}
impl Default for DecodeOptions {
    fn default()->Self { Self { in_preferred_config:Some(5),in_just_decode_bounds:false,
        out_width:0,out_height:0,out_mime_type:None,out_config:None,out_color_space:None } }
}
struct OptionsPublication { options:DecodeOptions, failure:Option<CallbackFailure> }

// ABI-INTEROP: doDecode
unsafe extern "C" fn publish_options(context:*mut c_void,width:i32,height:i32,
    mime:*const c_char,config:i32,color:*const ColorProfile)->i32 {
    // The issuer owns this UnsafeCell. Only this synchronous callback accesses
    // its mutable state during the C++ call; no live competing Rust &mut exists.
    let publication=&mut *context.cast::<OptionsPublication>();
    let mime=if mime.is_null() { None } else {
        let bytes=CStr::from_ptr(mime).to_bytes();
        let mut value=Vec::new();
        if value.try_reserve_exact(bytes.len()).is_err() {
            publication.failure=Some(native_throwable_sdk::out_of_memory_failure());
            return 1;
        }
        // Original getMimeType only supplies ASCII MIME names, never image bytes.
        value.extend(bytes.iter().map(|unit|u16::from(*unit)));
        Some(value)
    };
    // Original width/height/MIME then Config.nativeToConfig, then getColorSpace.
    publication.options.out_width=width;
    publication.options.out_height=height;
    publication.options.out_mime_type=mime;
    publication.options.out_config=match config { 1|3|4|5|6|7|8=>Some(config), _=>None };
    let color=&*color;
    let space=crate::native_color_space::header_color(color.kind,color.transform,color.parameters)
        .map(|value|value.map(Arc::new)).map_err(|error|error.into_callback_failure());
    match space {
        Ok(space)=> { publication.options.out_color_space=space;0 }
        Err(failure)=> { publication.failure=Some(failure);2 }
    }
}
struct Fields { peer:*mut c_void,recycled:bool,color_space:Option<Arc<HeaderColor>> }
unsafe impl Send for Fields {}
/// One original Bitmap object, retaining its native peer through recycle and
/// releasing the peer only when this object's last original reference retires.
pub struct Bitmap { fields:Mutex<Fields>,width:i32,height:i32,mutable:bool,density:AtomicI32,
    requested_premultiplied:AtomicBool,
    nine_patch:Option<Arc<Vec<u8>>>,nine_patch_insets:Option<Arc<NinePatchInsets>> }

/// Original immutable Bitmap.mNinePatchInsets, kept after pixel recycle too.
#[derive(Debug)]
pub struct NinePatchInsets {
    /// Same unscaled optical layout insets.
    pub optical:[i32;4],
    /// Same unscaled outline insets.
    pub outline:[i32;4],
    /// Original outline radius.
    pub radius:f32,
    /// Original outline alpha byte divided by 255.
    pub alpha:f32,
}
#[repr(C)]
struct NativePatchInfo { chunk:*const u8,chunk_size:usize,optical:[i32;4],outline:[i32;4],
    radius:f32,alpha:u8,has_insets:bool }
extern "C" {
    // ABI-INTEROP: bitmap::createBitmap / NinePatchPeeker::createNinePatchInsets
    fn native_bitmap_peer_patch_info(peer:*mut c_void)->NativePatchInfo;
}
impl Drop for Bitmap { fn drop(&mut self) {
    let fields=self.fields.get_mut().unwrap();
    unsafe { native_bitmap_peer_destroy(fields.peer); }
} }
impl Bitmap{
    /// Original recycled exception precedes the mature native pre-upload request.
    pub fn prepare_to_draw(&self) -> Result<(), CallbackFailure> {
        extern "C" {
            // ABI-INTEROP: Bitmap_prepareToDraw on the same owned NativeBitmapPeer.
            fn native_bitmap_peer_prepare_to_draw(peer: *mut c_void);
        }
        let fields=self.fields.lock().unwrap();
        if fields.recycled{return Err(state("Can't prepareToDraw on a recycled bitmap!"));}
        // HWUI retains the actual pixel storage and its gate for the queued upload.
        unsafe { native_bitmap_peer_prepare_to_draw(fields.peer); }
        Ok(())
    }
}

fn invalid(message:&str)->CallbackFailure { native_throwable_sdk::illegal_argument_message(
    Some(&message.to_utf16_vec())) }
fn state(message:&str)->CallbackFailure { native_throwable_sdk::illegal_state_message(
    Some(&message.to_utf16_vec())) }
fn boundary(message:&'static str)->CallbackFailure { CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::Other,message)) }
pub(crate) fn file_failure(error:file_stream::Error)->CallbackFailure {
    if matches!(&error,file_stream::Error::ArrayLength
        | file_stream::Error::Allocation)
        || matches!(&error,file_stream::Error::Open(value) if value.code==3) {
        return native_throwable_sdk::out_of_memory_failure();
    }
    match error.into_uncaught() {
        Ok(original)=>unsafe { CallbackFailure::from_uncaught(original) },
        Err(error)=>CallbackFailure::new(error),
    }
}
impl Bitmap {
    /// Original selected software Bitmap.extractAlpha. The actual iconloader
    /// passes its newly created software target, not a hardware-readback input.
    /// # Safety
    /// paint borrows the original same-Frame Paint object; original graphics
    /// serialization covers source/native Paint/offset writes throughout return.
    pub unsafe fn extract_alpha(&self,paint:*const c_void,offsets:Option<&mut[i32]>)
        ->Result<Arc<Self>,CallbackFailure>{
        extern "C"{
            // ABI-INTEROP: Bitmap_extractAlpha
            fn native_bitmap_peer_extract_alpha(source:*mut c_void,paint:*const c_void,
                offsets:*mut i32,length:usize)->NativeCreation;
        }
        if self.is_recycled(){return Err(state("Can't extractAlpha on a recycled bitmap"));}
        let paint = crate::native_graphics_paint::borrow_native(paint)?;
        if self.config()?==Some(7){
            return Err(boundary("Bitmap.extractAlpha hardware StrictMode readback is outside the selected software consumer"));
        }
        let (offsets,length)=offsets.map_or((std::ptr::null_mut(),0),|value|(value.as_mut_ptr(),value.len()));
        let result=self.with_live_peer("Can't extractAlpha on a recycled bitmap",
            |source|native_bitmap_peer_extract_alpha(source,paint.as_ptr(),offsets,length))?;
        if result.failure==4{
            return Err(native_throwable_sdk::out_of_memory_message(Some(
                &"failed to allocate pixels for alpha".to_utf16_vec())));
        }
        let bitmap=Self::adopt(result,None)?.ok_or_else(||native_throwable_sdk::runtime_exception_message(Some(
            &"Failed to extractAlpha on Bitmap".to_utf16_vec())))?;
        bitmap.set_density(self.density());
        Ok(bitmap)
    }
    /// Original BitmapFactory.decodeByteArray(data,offset,length), null Options.
    /// Invalid encoded bytes return real null; no empty bitmap/placeholder is made.
    pub fn decode_byte_array(data:Option<&[u8]>,offset:i32,length:i32)
        ->Result<Option<Arc<Self>>,CallbackFailure> {
        if (offset|length)<0 {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(None));
        }
        let data=data.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if data.len()>i32::MAX as usize {
            return Err(boundary("BitmapFactory byte array exceeds the original Java array range"));
        }
        let data = &data[Self::decode_byte_range(data.len() as i32, offset, length)?];
        Self::decode_default_bytes(|| unsafe { native_bitmap_decode_bytes_default(data.as_ptr(), data.len()) })
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn decode_shared_byte_array(data: &crate::native_byte_array_storage::ByteArray, offset: i32,
        length: i32) -> Result<Option<Arc<Self>>, CallbackFailure> {
        if (offset | length) < 0 { return Err(native_throwable_sdk::array_index_out_of_bounds_message(None)); }
        let range = Self::decode_byte_range(data.len(), offset, length)?;
        Self::decode_default_bytes(|| data.with_bytes(|data| {
            let encoded = &data[range];
            // The default decoder has no Options callbacks and consumes the slice before returning.
            unsafe { native_bitmap_decode_bytes_default(encoded.as_ptr(), encoded.len()) }
        }))
    }

    fn decode_byte_range(size: i32, offset: i32, length: i32) -> Result<std::ops::Range<usize>, CallbackFailure> {
        if size < offset.wrapping_add(length) {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(None));
        }
        let start = offset as usize;
        let end = start.checked_add(length as usize).filter(|end| *end <= size as usize)
            .ok_or_else(|| boundary("BitmapFactory native byte range escaped the original array after integer overflow"))?;
        Ok(start..end)
    }

    fn decode_default_bytes(decode: impl FnOnce() -> Creation) -> Result<Option<Arc<Self>>, CallbackFailure> {
        struct End;
        impl Drop for End { fn drop(&mut self) { native_trace_client::trace_end(1<<1); } }
        native_trace_client::trace_begin(1<<1,Some("decodeBitmap"));
        let _end=End;
        Self::adopt(decode(), None)
    }
    /// Same original byte[] decoder and selected actual Options fields. The
    /// options' output fields are committed by the same mature codec callback.
    pub fn decode_byte_array_with_options(data:Option<&[u8]>,offset:i32,length:i32,
        options:&mut DecodeOptions)->Result<Option<Arc<Self>>,CallbackFailure> {
        if (offset|length)<0 {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(None));
        }
        let data=data.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if data.len()>i32::MAX as usize {
            return Err(boundary("BitmapFactory byte array exceeds the original Java array range"));
        }
        if (data.len() as i32)<offset.wrapping_add(length) {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(None));
        }
        let end=(offset as usize).checked_add(length as usize);
        let data=end.and_then(|end|data.get(offset as usize..end)).ok_or_else(||
            boundary("BitmapFactory native byte range escaped after integer overflow"))?;
        struct End;
        impl Drop for End { fn drop(&mut self) { native_trace_client::trace_end(1<<1); } }
        native_trace_client::trace_begin(1<<1,Some("decodeBitmap"));
        let _end=End;
        let only_bounds=options.in_just_decode_bounds;
        let preferred_config=options.in_preferred_config.unwrap_or(0);
        let publication=UnsafeCell::new(OptionsPublication {
            options:std::mem::take(options),failure:None });
        let wire=DefaultOptionsWire { context:publication.get().cast(),publish:publish_options,
            only_bounds,preferred_config };
        let result=unsafe { native_bitmap_decode_bytes_options(data.as_ptr(),data.len(),&wire) };
        let publication=publication.into_inner();
        *options=publication.options;
        if let Some(error)=publication.failure {
            unsafe { Self::discard_native_result(result); }
            return Err(error);
        }
        Self::adopt(result,None)
    }
    /// Original Bitmap.copy; null allocation remains null. Hardware readback
    /// still goes through original StrictMode before dereferencing Config.
    pub fn copy(&self,config:Option<i32>,mutable:bool)->Result<Option<Arc<Self>>,CallbackFailure> {
        self.copy_internal(config,mutable,false)
    }

    /// Copies a completed SurfaceFlinger task capture for JPEG persistence.
    /// CPU-readable sRGB captures can be read without creating a RenderThread context.
    pub fn copy_task_snapshot_pixels(&self)->Result<Option<Arc<Self>>,CallbackFailure> {
        self.copy_internal(Some(5),false,true)
    }

    fn copy_internal(&self,config:Option<i32>,mutable:bool,task_snapshot:bool)
        ->Result<Option<Arc<Self>>,CallbackFailure> {
        if self.is_recycled() { return Err(state("Can't copy a recycled bitmap")); }
        if config==Some(7)&&mutable { return Err(invalid("Hardware bitmaps are always immutable")); }
        if self.config()?==Some(7) {
            crate::native_strictmode_runtime::NativeStrictMode::note_custom_slow_call(
                "Warning: attempt to read pixels from hardware bitmap, which is very slow operation")
                .map_err(crate::native_strictmode_runtime::NativeStrictModeError::into_callback_failure)?;
        }
        let config=config.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let result=unsafe { self.with_live_peer("Can't copy a recycled bitmap",
            |peer|native_bitmap_peer_copy(peer,config,mutable,task_snapshot)) }?;
        let copied=Self::adopt(result,None)?;
        if let Some(copied)=&copied {
            let premultiplied=self.requested_premultiplied.load(Ordering::Relaxed);
            copied.requested_premultiplied.store(premultiplied,Ordering::Relaxed);
            unsafe { copied.with_native_peer(|peer|native_bitmap_peer_set_premultiplied(peer,premultiplied)); }
            copied.set_density(self.density());
        }
        Ok(copied)
    }
    /// Selected original ByteBuffer branch of copyPixelsFromBuffer. Checks and
    /// native copy precede the original position read/update; failure never moves it.
    /// # Safety
    /// Buffer is the original borrowed SDK argument and its backing array lives
    /// through return. Neither this call nor the mature C++ copy retains it.
    pub unsafe fn copy_pixels_from_buffer(&self,buffer:Option<&native_direct_buffer_abi::HeapReference>)
        ->Result<(),CallbackFailure> {
        if self.is_recycled() { return Err(state("copyPixelsFromBuffer called on recycled bitmap")); }
        if self.config()?==Some(7) {
            return Err(state("unable to copyPixelsFromBuffer, Config#HARDWARE bitmaps are immutable"));
        }
        let buffer=buffer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let buffer=native_core_oj::native_direct_buffer::heap::HeapByteBuffer::acquire(buffer)
            .ok_or_else(||boundary("ByteBuffer pixel argument was not issued by its original owner"))?;
        let elements=buffer.remaining();
        let bytes=i64::from(self.byte_count()?);
        if i64::from(elements)<bytes {
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"Buffer not large enough for pixels".to_utf16_vec())));
        }
        let copied=self.with_live_peer("copyPixelsFromBuffer called on recycled bitmap",
            |peer|buffer.with_remaining_bytes(|data,remaining|
                native_bitmap_peer_copy_pixels_from_buffer(peer,data,remaining)))?;
        if !copied { return Err(boundary("ByteBuffer changed during the bounded native pixel borrow")); }
        let position=buffer.position().wrapping_add(bytes as i32);
        buffer.set_position(position).map_err(|original|
            native_throwable_sdk::constructor_failure(original))
    }
    /// Original selected ByteBuffer output branch. Unlike copyFrom, this API
    /// does not begin with checkRecycled; getConfig/getByteCount keep their own
    /// original warning and recycled-zero behavior. A failure never moves position.
    /// # Safety
    /// The SDK argument carries an exclusive writable array borrow through the
    /// native copy/position update; the buffer/array loan cannot escape this call.
    pub unsafe fn copy_pixels_to_buffer(&self,buffer:Option<&native_direct_buffer_abi::HeapReference>)
        ->Result<(),CallbackFailure>{
        if self.config()?==Some(7){return Err(state("unable to copyPixelsToBuffer, pixel access is not supported on Config#HARDWARE bitmaps"));}
        let buffer=buffer.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let buffer=native_core_oj::native_direct_buffer::heap::HeapByteBuffer::acquire(buffer)
            .ok_or_else(||boundary("ByteBuffer pixel argument was not issued by its original owner"))?;
        let elements=buffer.remaining();
        let bytes=i64::from(self.byte_count()?);
        if i64::from(elements)<bytes{
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"Buffer not large enough for pixels".to_utf16_vec())));
        }
        let copied=self.with_live_peer("copyPixelsToBuffer called on recycled bitmap",
            |peer|buffer.with_remaining_mutable_bytes(|data,remaining|
                native_bitmap_peer_copy_pixels_to_buffer(peer,data,remaining)))?;
        if !copied{return Err(boundary("ByteBuffer changed during the bounded native pixel borrow"));}
        let position=buffer.position().wrapping_add(bytes as i32);
        buffer.set_position(position).map_err(|original|native_throwable_sdk::constructor_failure(original))
    }
    /// Original eraseColor(int), including recycled then immutable checks.
    pub fn erase_color(&self,color:i32)->Result<(),CallbackFailure>{
        if self.is_recycled(){return Err(state("Can't erase a recycled bitmap"));}
        if !self.mutable{return Err(state("cannot erase immutable bitmaps"));}
        unsafe { self.with_live_peer("Can't erase a recycled bitmap", |peer|native_bitmap_peer_erase(peer,color)) }
    }
    /// Original getPixel, with exact x/y validation order and sRGB native read.
    pub fn pixel(&self,x:i32,y:i32)->Result<i32,CallbackFailure>{
        if self.is_recycled(){return Err(state("Can't call getPixel() on a recycled bitmap"));}
        if self.config()?==Some(7){return Err(state("unable to getPixel(), pixel access is not supported on Config#HARDWARE bitmaps"));}
        if x<0{return Err(invalid("x must be >= 0"));}
        if y<0{return Err(invalid("y must be >= 0"));}
        self.warn_recycled("getWidth")?;
        if x>=self.width{return Err(invalid("x must be < bitmap.width()"));}
        self.warn_recycled("getHeight")?;
        if y>=self.height{return Err(invalid("y must be < bitmap.height()"));}
        unsafe { self.with_live_peer("Can't call getPixel() on a recycled bitmap",
            |peer|native_bitmap_peer_get_pixel(peer,x,y)) }
    }
    /// Original three-argument createBitmap with default hasAlpha=true and SRGB.
    /// Config is the original nullable enum's nativeInt, not an inferred color type.
    pub fn create(width:i32,height:i32,config:Option<i32>)->Result<Arc<Self>,CallbackFailure> {
        // This default-overload argument is evaluated BEFORE the dimensions guard,
        // even for ALPHA_8, whose native body subsequently ignores the color space.
        let color_space=crate::native_color_space::color_space_for_id(0)?;
        if width<=0 || height<=0 { return Err(invalid("width and height must be > 0")); }
        if config==Some(7) { return Err(invalid("can't create mutable bitmap with Config.HARDWARE")); }
        let config=config.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !matches!(config,1|3|4|5|6|8) {
            return Err(boundary("Bitmap.Config is not an original constructor-issued enum value"));
        }
        // Java evaluates getNativeInstance even though Bitmap_creator discards
        // it for ALPHA_8. The same shared palette/native object remains authoritative.
        let native=color_space.native_instance()?;
        let result=unsafe { native_bitmap_peer_create(width,height,config,native) };
        Self::adopt(result,None)?.ok_or_else(|| boundary("Bitmap_creator returned no Bitmap without an exception"))
    }
    /// Original Bitmap.wrapHardwareBuffer, sharing the same GraphicBuffer with HWUI.
    #[cfg(target_os = "android")]
    pub fn wrap_hardware_buffer(buffer: &crate::native_hardware_buffer::HardwareBuffer, color_space: i32)
        -> Result<Option<Arc<Self>>, CallbackFailure> {
        use crate::native_hardware_buffer::USAGE_GPU_SAMPLED_IMAGE;
        if buffer.usage()? & USAGE_GPU_SAMPLED_IMAGE == 0 {
            return Err(invalid("HardwareBuffer must have GPU_SAMPLED_IMAGE usage"));
        }
        let color_space = crate::native_color_space::color_space_for_id(color_space)?.native_instance()?;
        unsafe {
            extern "C" {
                // ABI-INTEROP: Bitmap_wrapHardwareBufferBitmap
                fn native_bitmap_peer_wrap_hardware_buffer(buffer: *mut c_void,
                    color_space: *mut c_void) -> NativeCreation;
            }
            let result = buffer.with_ahardware_buffer(|buffer|
                native_bitmap_peer_wrap_hardware_buffer(buffer, color_space))?;
            Self::adopt(result, None)
        }
    }

    /// Original Bitmap.getHardwareBuffer. The wrapper takes its own native strong reference.
    #[cfg(target_os = "android")]
    pub fn hardware_buffer(&self) -> Result<crate::native_hardware_buffer::HardwareBuffer, CallbackFailure> {
        let fields = self.fields.lock().unwrap();
        if fields.recycled { return Err(state("getHardwareBuffer called on a recycled bitmap")); }
        unsafe {
            extern "C" {
                // ABI-INTEROP: Bitmap_getHardwareBuffer
                fn native_bitmap_peer_get_hardware_buffer(peer: *mut c_void) -> *mut c_void;
            }
            let buffer = native_bitmap_peer_get_hardware_buffer(fields.peer);
            if buffer.is_null() {
                return Err(state("Hardware config is only supported config in Bitmap_getHardwareBuffer"));
            }
            crate::native_hardware_buffer::HardwareBuffer::from_ahardware_buffer(buffer)
        }
    }

    /// Original Bitmap.getDefaultDensity shared class read/initialization.
    /// It is not a Canvas supplied density constant or another class cache.
    pub fn get_default_density() -> i32 {
        crate::native_bitmap_density::get_default_density()
    }
    fn adopt(result:Creation,density:Option<i32>)->Result<Option<Arc<Self>>,CallbackFailure> {
        Self::adopt_metadata(result,density,None)
    }
    fn adopt_metadata(result:Creation,density:Option<i32>,chunk_message:Option<&str>)
        ->Result<Option<Arc<Self>>,CallbackFailure> {
        if result.failure!=0 {
            if !result.peer.is_null() { unsafe { native_bitmap_peer_destroy(result.peer); } }
            return Err(if result.failure==1 { native_throwable_sdk::out_of_memory_failure() }
                else { boundary("Bitmap native decode received an invalid or closed Asset") });
        }
        if result.peer.is_null() { return Ok(None); }
        let metadata=unsafe {native_bitmap_peer_patch_info(result.peer)};
        let nine_patch=if metadata.chunk.is_null(){None}else{
            let mut chunk=Vec::new();
            if chunk.try_reserve_exact(metadata.chunk_size).is_err() {
                unsafe {native_bitmap_peer_destroy(result.peer);}
                return Err(match chunk_message {
                    Some(message)=>native_throwable_sdk::out_of_memory_message(Some(
                        &message.to_utf16_vec())),
                    None=>native_throwable_sdk::out_of_memory_failure(),
                });
            }
            chunk.extend_from_slice(unsafe {std::slice::from_raw_parts(metadata.chunk,metadata.chunk_size)});
            Some(Arc::new(chunk))
        };
        let nine_patch_insets=metadata.has_insets.then(||Arc::new(NinePatchInsets {
            optical:metadata.optical,outline:metadata.outline,radius:metadata.radius,
            alpha:metadata.alpha as f32/255.0,
        }));
        let info=unsafe { native_bitmap_peer_info(result.peer) };
        let density=density.unwrap_or_else(Self::get_default_density);
        Ok(Some(Arc::new(Self { fields:Mutex::new(Fields { peer:result.peer,recycled:false,color_space:None }),
            width:info.width,height:info.height,mutable:!info.immutable,density:AtomicI32::new(density),
            requested_premultiplied:AtomicBool::new(true),
            nine_patch,nine_patch_insets })))
    }
    /// Adopts the original ImageDecoder's one BitmapWrapper result. The original
    /// Bitmap constructor reads default density before decodeBitmap sets its Source density.
    /// # Safety
    /// result transfers one peer from the same HWUI allocating language edge.
    pub unsafe fn from_image_decoder(result:NativeCreation)
        ->Result<Option<Arc<Self>>,CallbackFailure> {
        Self::adopt_metadata(result,None,Some("Failed to allocate nine patch chunk."))
    }
    /// Original getNinePatchChunk returns the SAME retained array, not a reparse.
    pub fn nine_patch_chunk(&self)->Option<Arc<Vec<u8>>> {self.nine_patch.clone()}
    /// Original hidden getNinePatchInsets returns its constructor-issued object.
    pub fn nine_patch_insets(&self)->Option<Arc<NinePatchInsets>> {self.nine_patch_insets.clone()}
    /// Retires an unpublished mature peer before its original pending failure
    /// escapes; no Bitmap construction/default-density read is performed.
    /// # Safety
    /// result transfers the native creation ownership, if its peer is nonnull.
    pub unsafe fn discard_native_result(result:NativeCreation) {
        if !result.peer.is_null() { native_bitmap_peer_destroy(result.peer); }
    }
    /// Real asset branch of BitmapFactory.decodeStream with null Options.
    /// # Safety
    /// borrow lends the original live native Asset only to the supplied native
    /// decoder. It releases that borrow before publication/adoption below; no
    /// Asset reference escapes or is closed/duplicated by this Bitmap owner.
    pub unsafe fn decode_asset(borrow:impl FnOnce(&mut dyn FnMut(*mut c_void)->NativeCreation)->NativeCreation)
        ->Result<Option<Arc<Self>>,CallbackFailure> {
        // Original Java decodeStream try/finally, independent of decoder result.
        struct End;
        impl Drop for End { fn drop(&mut self) { native_trace_client::trace_end(1<<1); } }
        native_trace_client::trace_begin(1<<1,Some("decodeBitmap"));
        let _end=End;
        Self::adopt(borrow(&mut|asset|native_bitmap_decode_asset_default(asset,std::ptr::null())),None)
    }
    /// Original decodeStream Asset branch with newly constructed default Options.
    /// Publishes the original output fields and shared ColorSpace before pixels.
    /// # Safety
    /// Same original Asset borrowing contract as decode_asset. Only the mature
    /// native decoder runs inside borrow, not metadata adoption or retirement.
    pub unsafe fn decode_asset_with_options(
        borrow:impl FnOnce(&mut dyn FnMut(*mut c_void)->NativeCreation)->NativeCreation,
        options:&mut DecodeOptions)->Result<Option<Arc<Self>>,CallbackFailure> {
        struct End;
        impl Drop for End { fn drop(&mut self) { native_trace_client::trace_end(1<<1); } }
        native_trace_client::trace_begin(1<<1,Some("decodeBitmap"));
        let _end=End;
        // Original defaults validate without invoking ColorSpace; sampleSize=0
        // is corrected to one by the selected native path, densities remain zero,
        // preferred config is ARGB_8888 and inPremultiplied/inScaled are true.
        let original=std::mem::take(options);
        let only_bounds=original.in_just_decode_bounds;
        let preferred_config=original.in_preferred_config.unwrap_or(0);
        let publication=UnsafeCell::new(OptionsPublication { options:original,failure:None });
        let wire=DefaultOptionsWire { context:publication.get().cast(),publish:publish_options,only_bounds,preferred_config };
        let result=borrow(&mut|asset|native_bitmap_decode_asset_default(asset,&wire));
        let publication=publication.into_inner();
        *options=publication.options;
        if let Some(failure)=publication.failure {
            // getColorSpace's pending exception survives remaining native work;
            // retire any produced peer before escaping the SAME original failure.
            if !result.peer.is_null() { unsafe { native_bitmap_peer_destroy(result.peer); } }
            return Err(failure);
        }
        Self::adopt(result,None)
    }
    /// Original decodeFileDescriptor with fresh default options, including bounds
    /// output publication, fd cursor restoration and the original broken-fd IOException.
    /// The nonseekable branch uses the original borrowed FileInputStream and
    /// ignores its close Throwable in the original finally.
    /// # Safety
    /// descriptor borrows the canonical FileDescriptor object for this call.
    pub unsafe fn decode_file_descriptor(descriptor:*const c_void, options:&mut DecodeOptions)
        ->Result<Option<Arc<Self>>,CallbackFailure> {
        struct End;
        impl Drop for End { fn drop(&mut self) { native_trace_client::trace_end(1<<1); } }
        native_trace_client::trace_begin(1<<1,Some("decodeFileDescriptor"));
        let _end=End;
        let raw=native_file_descriptor_abi::native_file_descriptor_get(descriptor);
        if !native_bitmap_is_seekable(raw) {
            let stream=file_stream::FileInputStream::from_borrowed_descriptor(descriptor)
                .map_err(file_failure)?;
            let result=Self::decode_stream_internal(&stream,Some(options));
            if let Err(error)=stream.close() {
                let failure=file_failure(error);
                if native_throwable_sdk::borrowed_readout(&failure).is_none() { return Err(failure); }
            }
            return result;
        }
        let publication=UnsafeCell::new(OptionsPublication {
            options:std::mem::take(options),failure:None });
        let wire=DefaultOptionsWire { context:publication.get().cast(),publish:publish_options,
            only_bounds:unsafe { (*publication.get()).options.in_just_decode_bounds },
            preferred_config:unsafe { (*publication.get()).options.in_preferred_config.unwrap_or(0) } };
        let result=native_bitmap_decode_fd_default(raw,&wire);
        let publication=publication.into_inner();
        *options=publication.options;
        if let Some(failure)=publication.failure {
            if !result.peer.is_null() { unsafe { native_bitmap_peer_destroy(result.peer); } }
            return Err(failure);
        }
        if result.failure==3 {
            return Err(native_throwable_sdk::io_message(Some(&
                "broken file descriptor".to_utf16_vec())));
        }
        Self::adopt(result,None)
    }

    fn decode_stream_internal(stream:&file_stream::FileInputStream,
        options:Option<&mut DecodeOptions>)->Result<Option<Arc<Self>>,CallbackFailure> {
        // Original decodeStreamInternal allocates inTempStorage before native
        // doDecode resets output fields. This allocation is its actual OOME.
        let mut temporary=Vec::new();
        temporary.try_reserve_exact(16*1024).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        temporary.resize(16*1024,0);
        let read=UnsafeCell::new(StreamRead { stream,temporary,failure:None });
        let input=InputStreamWire { context:read.get().cast(),read:read_stream,skip:skip_stream };
        let result=if let Some(options)=options {
            let original=std::mem::take(options);
            let only_bounds=original.in_just_decode_bounds;
            let preferred_config=original.in_preferred_config.unwrap_or(0);
            let publication=UnsafeCell::new(OptionsPublication { options:original,failure:None });
            let wire=DefaultOptionsWire { context:publication.get().cast(),publish:publish_options,only_bounds,preferred_config };
            let result=unsafe { native_bitmap_decode_stream_default(&input,&wire) };
            let publication=publication.into_inner();
            *options=publication.options;
            if let Some(error)=publication.failure {
                unsafe { Self::discard_native_result(result); }
                return Err(error);
            }
            result
        } else { unsafe { native_bitmap_decode_stream_default(&input,std::ptr::null()) } };
        if let Some(failure)=read.into_inner().failure {
            unsafe { Self::discard_native_result(result); }
            return Err(failure);
        }
        Self::adopt(result,None)
    }

    /// Original decodeStream of the same canonical FileInputStream, with null
    /// or fresh/default Options. It does not close the caller's stream.
    pub fn decode_file_input_stream(stream:&file_stream::FileInputStream,
        options:Option<&mut DecodeOptions>)->Result<Option<Arc<Self>>,CallbackFailure> {
        struct End;
        impl Drop for End { fn drop(&mut self) { native_trace_client::trace_end(1<<1); } }
        native_trace_client::trace_begin(1<<1,Some("decodeBitmap"));
        let _end=End;
        Self::decode_stream_internal(stream,options)
    }

    /// Selected original decodeFile(nonnull path, fresh default Options).
    /// Keeps constructor/decode Exception catch/log/null and finally; OOME is
    /// not swallowed, and the stream is not substituted by an fd decoder.
    pub fn decode_file(path:&[u16],options:Option<&mut DecodeOptions>)
        ->Result<Option<Arc<Self>>,CallbackFailure> {
        let mut stream=None;
        let opened=file_stream::FileInputStream::open(path);
        let result=match opened {
            Ok(opened)=> {
                stream=Some(opened);
                Self::decode_file_input_stream(stream.as_ref().unwrap(),options)
            }
            Err(error)=> {
                // Exact original producer categories, before error adoption.
                let original=file_failure(error);
                Err(original)
            }
        };
        let result=match result {
            Err(error) if native_throwable_sdk::borrowed_readout(&error).map_or(false,|readout|
                readout.operations.runtime_exception)
                || native_throwable_sdk::has_catch_membership(&error,
                    native_throwable_text_abi::CatchMembership::IOException)=> {
                (|| {
                    let mut message="Unable to decode stream: ".to_utf16_vec();
                    message.extend(native_throwable_sdk::callback_failure_to_string(&error)?);
                    crate::native_log_output::error_nullable(crate::native_log_output::MAIN,
                        Some(&"BitmapFactory".to_utf16_vec()),Some(&message))?;
                    Ok(None)
                })()
            }
            result=>result,
        };
        // Original finally runs after body or catch/log failure. IOException
        // from close is ignored; other actual failures supersede the body.
        if let Some(stream)=stream {
            if let Err(error)=stream.close() {
                if !error.is_io() { return Err(file_failure(error)); }
            }
        }
        result
    }
    /// Original width field, including after recycle.
    pub fn width(&self)->i32 { self.width }
    /// Original height field, including after recycle.
    pub fn height(&self)->i32 { self.height }
    /// Original Bitmap.isMutable, including after recycle.
    pub fn is_mutable(&self) -> bool { self.mutable }
    /// Original public width read, including its recycled-object warning.
    pub fn get_width(&self)->Result<i32,CallbackFailure>{self.warn_recycled("getWidth")?;Ok(self.width)}
    /// Original public height read, with its independent warning point.
    pub fn get_height(&self)->Result<i32,CallbackFailure>{self.warn_recycled("getHeight")?;Ok(self.height)}
    /// Original getScaledWidth(int): warning/getWidth precedes this same
    /// object's density field read. Shared callers do not cache either value.
    pub fn scaled_width(&self,target:i32)->Result<i32,CallbackFailure>{
        self.warn_recycled("getWidth")?;
        Ok(scale_from_density(self.width,self.density(),target))
    }
    /// Original getScaledHeight(int), with its independent field-read point.
    pub fn scaled_height(&self,target:i32)->Result<i32,CallbackFailure>{
        self.warn_recycled("getHeight")?;
        Ok(scale_from_density(self.height,self.density(),target))
    }
    /// Same original recycled field used by Palette.Builder's validity check.
    pub fn is_recycled(&self)->bool { self.fields.lock().unwrap().recycled }
    /// Original getDensity field. It is not a new renderer density snapshot.
    pub fn density(&self)->i32 { self.density.load(Ordering::Relaxed) }
    /// Original Bitmap.setDensity on this same object; does not change global default density.
    pub fn set_density(&self,density:i32) { self.density.store(density,Ordering::Relaxed); }
    /// Original final Bitmap inherits Object.toString. The identity belongs to
    /// this complete Bitmap Arc allocation, never a native pixel/peer pointer.
    pub fn object_to_string_utf16(&self)->Result<Vec<u16>,CallbackFailure> {
        let identity=self as *const Self as usize as u32;
        let mut text=Vec::new();
        text.try_reserve_exact("android.graphics.Bitmap@".len()+8)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        text.extend("android.graphics.Bitmap@".encode_utf16());
        let first=if identity==0 { 0 } else { (31-identity.leading_zeros())/4 };
        for index in (0..=first).rev() {
            let digit=((identity>>(index*4))&15) as u16;
            text.push(if digit<10 { 48+digit } else { 97+digit-10 });
        }
        Ok(text)
    }
    fn warn_recycled(&self,method:&str)->Result<(),CallbackFailure> {
        if self.is_recycled() {
            crate::native_log_output::warning_nullable(crate::native_log_output::MAIN,
                Some(&"Bitmap".to_utf16_vec()),
                Some(&format!("Called {method}() on a recycle()'d bitmap! This is undefined behavior!")
                    .to_utf16_vec()))?;
        }
        Ok(())
    }
    /// Original native RowBytes, with the warning before native access.
    pub fn row_bytes(&self)->Result<i32,CallbackFailure> {
        self.warn_recycled("getRowBytes")?;
        let fields=self.fields.lock().unwrap();
        Ok(unsafe { native_bitmap_peer_row_bytes(fields.peer) })
    }
    /// Original getByteCount: warn/zero on recycled, otherwise int multiply.
    pub fn byte_count(&self)->Result<i32,CallbackFailure> {
        if self.is_recycled() { self.warn_recycled("getByteCount")?;return Ok(0); }
        let rows=self.row_bytes()?;
        self.warn_recycled("getHeight")?;
        Ok(rows.wrapping_mul(self.height))
    }
    /// Original getter still invokes native after a recycled warning.
    pub fn is_premultiplied(&self)->Result<bool,CallbackFailure> {
        self.warn_recycled("isPremultiplied")?;
        let fields=self.fields.lock().unwrap();
        Ok(unsafe { native_bitmap_peer_is_premultiplied(fields.peer) })
    }
    /// Original native config/Config.nativeToConfig, including legal null.
    pub fn config(&self)->Result<Option<i32>,CallbackFailure> {
        self.warn_recycled("getConfig")?;
        let fields=self.fields.lock().unwrap();
        let value=unsafe { native_bitmap_peer_config(fields.peer) };
        Ok(match value { 1|3|4|5|6|7|8=>Some(value),_=>None })
    }
    /// Original Bitmap.compress over the selected canonical BAOS OutputStream.
    /// The mature native compressor/adapter owns no copy of its byte buffer.
    /// Other OutputStream subclasses are not claimed by this concrete SDK loan.
    pub fn compress(&self,format:Option<i32>,quality:i32,stream:Option<&native_application_abi::Reference>)
        ->Result<bool,CallbackFailure>{
        self.compress_to(format, quality, stream, |stream| unsafe {
            native_core_oj::native_byte_array_output_stream::sdk_owner::borrowed(stream)
                .map(CompressOutput::ByteArray)
        })
    }

    /// Compresses into the original typed ByteArrayOutputStream.
    pub fn compress_to_byte_array(&self, format: i32, quality: i32,
        stream: &native_core_oj::native_byte_array_output_stream::ByteArrayOutputStream)
        -> Result<bool, CallbackFailure> {
        self.compress_to(Some(format), quality, Some(stream), |stream| Ok(CompressOutput::ByteArray(stream)))
    }

    /// Original Bitmap.compress on the FileOutputStream owned by TaskPersister.
    pub fn compress_to_file(&self, format: i32, quality: i32,
        stream: &native_core_oj::native_file_output_stream::FileOutputStream)
        -> Result<bool, CallbackFailure> {
        self.compress_to(Some(format), quality, Some(stream), |stream| Ok(CompressOutput::File(stream)))
    }

    /// Bitmap.compress on the same BufferedOutputStream used by the file owner.
    pub fn compress_to_buffered_file(&self, format: i32, quality: i32,
        stream: &native_core_oj::native_buffered_output_stream::BufferedOutputStream)
        -> Result<bool, CallbackFailure> {
        self.compress_to(Some(format), quality, Some(stream), |stream|
            Ok(CompressOutput::BufferedFile(stream)))
    }

    fn compress_to<'a, S>(&self, format: Option<i32>, quality: i32, stream: Option<S>,
        resolve: impl FnOnce(S) -> Result<CompressOutput<'a>, CallbackFailure>)
        -> Result<bool, CallbackFailure> {
        if self.is_recycled(){return Err(state("Can't compress a recycled bitmap"));}
        let stream=stream.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !(0..=100).contains(&quality){return Err(invalid("quality must be 0..100"));}
        crate::native_strictmode_runtime::NativeStrictMode::note_custom_slow_call("Compression of a bitmap is slow")
            .map_err(crate::native_strictmode_runtime::NativeStrictModeError::into_callback_failure)?;
        native_trace_client::trace_begin(1<<13,Some("Bitmap.compress"));
        // Java dereferences format only after traceBegin and before allocating
        // the same 4096-byte communication array. Neither failure ends tracing.
        let format=format.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut temporary=Vec::new();temporary.try_reserve_exact(4096)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        temporary.resize(4096,0_u8);
        let stream=resolve(stream)?;
        let mut output=StreamWrite{stream,failure:None};
        let wire=OutputStreamWire{context:(&mut output as *mut StreamWrite<'_>).cast(),write:write_stream,flush:flush_stream};
        let compressed={
            // The concrete CoreOj streams carry the encoder output directly.
            // No arbitrary application receiver is invoked during the peer loan.
            let fields=self.fields.lock().unwrap();
            if fields.recycled { return Err(state("Can't compress a recycled bitmap")); }
            unsafe{native_bitmap_peer_compress(fields.peer,format,quality,&wire,temporary.as_mut_ptr().cast(),temporary.len())}
        };
        if let Some(error)=output.failure{return Err(error);}
        // Original normal-only suffix, even when compression returned false.
        native_trace_client::trace_end(1<<13);Ok(compressed)
    }
    /// Original native alpha flag, read only at the caller's short-circuit point.
    pub fn has_alpha(&self)->Result<bool,CallbackFailure> {
        self.warn_recycled("hasAlpha")?;
        let fields=self.fields.lock().unwrap();
        Ok(unsafe { native_bitmap_peer_has_alpha(fields.peer) })
    }
    pub(crate) fn set_has_alpha(&self, value: bool) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock().unwrap();
        if fields.recycled { return Err(state("setHasAlpha called on a recycled bitmap")); }
        let premultiplied = self.requested_premultiplied.load(Ordering::Relaxed);
        unsafe { native_bitmap_peer_set_has_alpha(fields.peer, value, premultiplied); }
        Ok(())
    }
    /// Original hardware-mipmap hint on this same Bitmap peer, including recycled warning.
    pub fn has_mipmap(&self)->Result<bool,CallbackFailure>{
        self.warn_recycled("hasMipMap")?;
        let fields=self.fields.lock().unwrap();
        Ok(unsafe{native_bitmap_peer_has_mipmap(fields.peer)})
    }
    /// Original Bitmap.setHasMipMap recycled check followed by the mature peer mutation.
    pub fn set_has_mipmap(&self,value:bool)->Result<(),CallbackFailure>{
        if self.is_recycled(){return Err(state("setHasMipMap called on a recycled bitmap"));}
        let fields=self.fields.lock().unwrap();
        unsafe{native_bitmap_peer_set_has_mipmap(fields.peer,value);}
        Ok(())
    }
    /// Borrow the SAME HWUI peer during the complete synchronous Canvas draw.
    /// No extra peer or pixel ref is created; the object/peer lock covers return.
    /// # Safety
    /// The receiver may inspect the peer synchronously but must not retain or
    /// return its pointer, recycle/reenter this Bitmap, or invoke foreign Rust.
    pub unsafe fn with_native_peer<R>(&self,consume:impl FnOnce(*mut c_void)->R)->R {
        let fields=self.fields.lock().unwrap();
        consume(fields.peer)
    }

    pub(crate) unsafe fn with_live_peer<R>(&self, recycled: &str, consume: impl FnOnce(*mut c_void) -> R)
        -> Result<R, CallbackFailure> {
        let fields = self.fields.lock().unwrap();
        if fields.recycled {
            drop(fields);
            return Err(state(recycled));
        }
        Ok(consume(fields.peer))
    }
    /// Idempotent original recycle; immutable metadata/object remain until Drop.
    pub fn recycle(&self) { let mut fields=self.fields.lock().unwrap();
        if !fields.recycled { unsafe { native_bitmap_peer_recycle(fields.peer); } fields.recycled=true; }
    }
    /// Original getColorSpace on the same Bitmap's cached palette object.
    /// This same-Frame reader does not publish peer/layout data to an APP.
    pub fn color_space(&self)->Result<Option<Arc<HeaderColor>>,CallbackFailure> {
        let profile={ let fields=self.fields.lock().unwrap();
            if fields.recycled { return Err(state("getColorSpace called on a recycled bitmap")); }
            if fields.color_space.is_some() { return Ok(fields.color_space.clone()); }
            unsafe { native_bitmap_peer_color_profile(fields.peer) } };
        let color=crate::native_color_space::header_color(profile.kind,profile.transform,profile.parameters)
            .map(|color|color.map(Arc::new)).map_err(|e|e.into_callback_failure())?;
        self.fields.lock().unwrap().color_space=color.clone();
        Ok(color)
    }
    /// Original createScaledBitmap/filter=false. Returning the same immutable
    /// allocation on identity occurs before ColorSpace initialization.
    pub fn scaled(self:&Arc<Self>,width:i32,height:i32)->Result<Arc<Self>,CallbackFailure> {
        self.scaled_with_filter(width, height, false)
    }

    /// Original createScaledBitmap with the caller-selected Canvas sampling flag.
    pub fn scaled_with_filter(self:&Arc<Self>, width:i32, height:i32, filter:bool)
        -> Result<Arc<Self>, CallbackFailure> {
        // createBitmap checks the SOURCE width/height before recycled/identity.
        if self.width<=0 || self.height<=0 { return Err(invalid("width and height must be > 0")); }
        if self.fields.lock().unwrap().recycled { return Err(invalid("cannot use a recycled source in createBitmap")); }
        if !self.mutable && width==self.width && height==self.height { return Ok(self.clone()); }
        let _same_color_space=self.color_space()?;
        // Destination createBitmap performs this check after source ColorSpace.
        if width<=0 || height<=0 { return Err(invalid("width and height must be > 0")); }
        let fields=self.fields.lock().unwrap();
        if fields.recycled { return Err(invalid("cannot use a recycled source in createBitmap")); }
        Self::adopt(unsafe { native_bitmap_peer_scale(fields.peer,width,height,filter) },Some(self.density()))?
            .ok_or_else(||boundary("Bitmap nativeCreate returned null without allocation failure"))
    }
    /// Original getPixels full-bitmap int[] output, sRGB and unpremultiplied.
    pub fn pixels(&self)->Result<Vec<i32>,CallbackFailure> {
        let fields=self.fields.lock().unwrap();
        if fields.recycled { return Err(state("Can't call getPixels() on a recycled bitmap")); }
        let mut pixels=Vec::new();
        pixels.try_reserve_exact(self.width as usize*self.height as usize)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        pixels.resize(self.width as usize*self.height as usize,0);
        unsafe { native_bitmap_peer_get_pixels(fields.peer,pixels.as_mut_ptr()); }
        Ok(pixels)
    }
}

// Original Bitmap.scaleFromDensity: Java int overflow and integer rounding,
// not Drawable's float-based dimension scaling or an APP-local approximation.
fn scale_from_density(size:i32,source:i32,target:i32)->i32{
    if source==0||target==0||source==target{size}
    else{size.wrapping_mul(target).wrapping_add(source>>1).wrapping_div(source)}
}
