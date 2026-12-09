// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Bitmap.java
// Copyright (C) 2006 The Android Open Source Project

//! Thin Bitmap API client. All fields, pixels, recycled state and scaling live
//! on the original shared Frame Bitmap/HWUI allocation.
use native_application_abi::{Reference, SharedReference};
use native_graphics_shader_client::{Shader, TileMode};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
extern "C" {
    fn native_bitmap_sdk_create(width:i32,height:i32,config_present:bool,
        config:i32,output:*mut Reference)->*mut c_void;
    fn native_bitmap_sdk_decode_bytes(data:*const u8,count:usize,data_present:bool,
        offset:i32,length:i32,present:*mut bool,output:*mut Reference)->*mut c_void;
    fn native_bitmap_sdk_width(bitmap: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_bitmap_sdk_height(bitmap: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_bitmap_sdk_is_recycled(bitmap: *const Reference, output: *mut bool) -> *mut c_void;
    fn native_bitmap_sdk_byte_count(bitmap: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_bitmap_sdk_recycle(bitmap: *const Reference) -> *mut c_void;
    fn native_bitmap_sdk_create_scaled(bitmap: *const Reference, width: i32, height: i32,
        filter: bool, output: *mut Reference) -> *mut c_void;
    fn native_bitmap_shader_sdk_new(bitmap: *const Reference, x: i32, y: i32,
        output: *mut Reference) -> *mut c_void;
}
fn result(original: *mut c_void) -> Result<(), CallbackFailure> {
    if original.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}
#[derive(Clone)]
/// One owned allocating-Frame Bitmap reference; clones retain the same object.
pub struct Bitmap(SharedReference);
/// Original immutable Config enum values, not another bitmap/config authority.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
#[repr(i32)]
pub enum Config {
    /// One alpha byte per pixel.
    Alpha8=1,
    /// Original RGB_565 config.
    Rgb565=3,
    /// Deprecated config, converted by original native allocator to ARGB_8888.
    Argb4444=4,
    /// Original ARGB_8888 config.
    Argb8888=5,
    /// Original RGBA_F16 config.
    RgbaF16=6,
    /// Original immutable-only HARDWARE config (rejected by this mutable overload).
    Hardware=7,
    /// Original RGBA_1010102 config.
    Rgba1010102=8,
}
/// Original native format enum values; this component's actual consumer uses
/// PNG. All encoding remains in the existing native Bitmap compressor.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
#[repr(i32)]
pub enum CompressFormat{
    /// Original JPEG value.
    Jpeg=0,
    /// Original PNG value.
    Png=1,
    /// Original deprecated WEBP value.
    Webp=2,
    /// Original explicit lossy WEBP value.
    WebpLossy=3,
    /// Original explicit lossless WEBP value.
    WebpLossless=4,
}
/// Same allocating Frame BitmapFactory.Options, not an APP-local input snapshot.
#[derive(Clone)]
pub struct BitmapFactoryOptions(Reference);
impl BitmapFactoryOptions {
    /// Original constructor/default fields (including ARGB_8888 preferred config).
    pub fn new()->Self {
        extern "C" { fn native_bitmap_factory_options_sdk_new(output:*mut Reference); }
        let mut output=MaybeUninit::uninit();
        unsafe{native_bitmap_factory_options_sdk_new(output.as_mut_ptr());Self(output.assume_init())}
    }
    /// Original nullable Options.inPreferredConfig field assignment.
    pub fn set_preferred_config(&self,config:Option<Config>)->Result<(),CallbackFailure> {
        extern "C" { fn native_bitmap_factory_options_sdk_preferred_config(reference:*const Reference,
            present:bool,config:i32)->*mut c_void; }
        result(unsafe{native_bitmap_factory_options_sdk_preferred_config(&self.0,config.is_some(),
            config.map_or(0,|config|config as i32))})
    }
}
impl Default for BitmapFactoryOptions { fn default()->Self{Self::new()} }
impl Bitmap {
    /// Original BitmapShader constructor over the same nullable Bitmap argument.
    pub fn shader(bitmap: Option<&Self>, x: TileMode, y: TileMode) -> Result<Shader, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let bitmap = bitmap.map_or(std::ptr::null(), |value| value.0.as_reference());
        // The typed constructor writes one owned Shader on success.
        unsafe {
            result(native_bitmap_shader_sdk_new(bitmap, x as i32, y as i32, output.as_mut_ptr()))?;
            Ok(Shader::from_reference(output.assume_init()))
        }
    }

    /// Original checkRecycled followed by mature HWUI prepareToDraw on this same peer.
    pub fn prepare_to_draw(&self)->Result<(),CallbackFailure>{
        extern "C"{fn native_bitmap_sdk_prepare_to_draw(bitmap:*const Reference)->*mut c_void;}
        result(unsafe{native_bitmap_sdk_prepare_to_draw(self.0.as_reference())})
    }
    /// Original nullable getConfig on this SAME Bitmap/native peer.
    pub fn config(&self)->Result<Option<Config>,CallbackFailure>{
        extern "C"{fn native_bitmap_sdk_config(bitmap:*const Reference,present:*mut bool,output:*mut i32)->*mut c_void;}
        let mut present=false;let mut output=0;
        result(unsafe{native_bitmap_sdk_config(self.0.as_reference(),&mut present,&mut output)})?;
        if !present{return Ok(None);}
        let config=match output{1=>Config::Alpha8,3=>Config::Rgb565,4=>Config::Argb4444,5=>Config::Argb8888,
            6=>Config::RgbaF16,7=>Config::Hardware,8=>Config::Rgba1010102,_=>return Err(CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::InvalidData,"Bitmap returned an unpaired original Config value")))};
        Ok(Some(config))
    }
    /// Original compress API's selected canonical ByteArrayOutputStream loan.
    /// Null format/stream, false compression and owned Throwable stay distinct.
    /// Other OutputStream subclasses are not projected as this concrete object.
    pub fn compress(&self,format:Option<CompressFormat>,quality:i32,
        stream:Option<&native_byte_array_output_stream_client::ByteArrayOutputStream>)->Result<bool,CallbackFailure>{
        extern "C"{fn native_bitmap_sdk_compress(bitmap:*const Reference,format_present:bool,format:i32,
            quality:i32,stream:*const Reference,output:*mut bool)->*mut c_void;}
        let mut output=false;result(unsafe{native_bitmap_sdk_compress(self.0.as_reference(),format.is_some(),
            format.map_or(0,|format|format as i32),quality,stream.map_or(std::ptr::null(),|stream|stream.as_reference()),&mut output)})?;
        Ok(output)
    }
    /// Original mutable Bitmap density, not the hosting Drawable's density.
    pub fn density(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_bitmap_sdk_density(bitmap:*const Reference,output:*mut i32)->*mut c_void;}
        let mut output=0;result(unsafe{native_bitmap_sdk_density(self.0.as_reference(),&mut output)})?;Ok(output)
    }
    /// Original selected Options overload, preserving the same Options object's outputs.
    pub fn decode_byte_array_with_options(data:Option<&[u8]>,offset:i32,length:i32,
        options:Option<&BitmapFactoryOptions>)->Result<Option<Self>,CallbackFailure> {
        extern "C"{fn native_bitmap_sdk_decode_bytes_options(data:*const u8,count:usize,
            data_present:bool,offset:i32,length:i32,options:*const Reference,present:*mut bool,
            output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();let mut present=false;
        result(unsafe{native_bitmap_sdk_decode_bytes_options(data.map_or(std::ptr::null(),<[u8]>::as_ptr),
            data.map_or(0,<[u8]>::len),data.is_some(),offset,length,
            options.map_or(std::ptr::null(),|options|&options.0),&mut present,output.as_mut_ptr())})?;
        Ok(present.then(||unsafe { Self::from_owned_reference(output.assume_init()) }))
    }
    /// Same Bitmap.copy and original nullable allocation result.
    pub fn copy(&self,config:Option<Config>,mutable:bool)->Result<Option<Self>,CallbackFailure> {
        extern "C"{fn native_bitmap_sdk_copy(source:*const Reference,config_present:bool,
            config:i32,mutable:bool,present:*mut bool,output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();let mut present=false;
        result(unsafe{native_bitmap_sdk_copy(self.0.as_reference(),config.is_some(),config.map_or(0,|config|config as i32),
            mutable,&mut present,output.as_mut_ptr())})?;
        Ok(present.then(||unsafe { Self::from_owned_reference(output.assume_init()) }))
    }
    /// The original ByteBuffer receiver remains borrowed until native memcpy and
    /// the original position update return. No raw bytes bypass its owner.
    pub fn copy_pixels_from_buffer(&self,buffer:Option<&native_byte_buffer_sdk::ByteBuffer<'_>>)
        ->Result<(),CallbackFailure> {
        extern "C"{fn native_bitmap_sdk_copy_pixels_from_buffer(source:*const Reference,
            buffer:*const native_direct_buffer_abi::HeapReference)->*mut c_void;}
        result(unsafe{native_bitmap_sdk_copy_pixels_from_buffer(self.0.as_reference(),
            buffer.map_or(std::ptr::null(),|buffer|buffer.as_reference()))})
    }
    /// Original copyPixelsToBuffer, writing the SAME wrapped byte[] and moving
    /// its position only after the native copy returns successfully.
    pub fn copy_pixels_to_buffer(&self,buffer:Option<&mut native_byte_buffer_sdk::WritableByteBuffer<'_>>)
        ->Result<(),CallbackFailure>{
        extern "C"{fn native_bitmap_sdk_copy_pixels_to_buffer(source:*const Reference,
            buffer:*const native_direct_buffer_abi::HeapReference)->*mut c_void;}
        result(unsafe{native_bitmap_sdk_copy_pixels_to_buffer(self.0.as_reference(),
            buffer.map_or(std::ptr::null(),|buffer|buffer.as_reference()))})
    }
    /// Original mutable bitmap eraseColor(int).
    pub fn erase_color(&self,color:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_bitmap_sdk_erase_color(source:*const Reference,color:i32)->*mut c_void;}
        result(unsafe{native_bitmap_sdk_erase_color(self.0.as_reference(),color)})
    }
    /// Original validated single-pixel sRGB read.
    pub fn pixel(&self,x:i32,y:i32)->Result<i32,CallbackFailure>{
        extern "C"{fn native_bitmap_sdk_get_pixel(source:*const Reference,x:i32,y:i32,
            output:*mut i32)->*mut c_void;}
        let mut output=0;result(unsafe{native_bitmap_sdk_get_pixel(self.0.as_reference(),x,y,&mut output)})?;Ok(output)
    }
    /// Original software extractAlpha, borrowing Paint and writing optional offsets.
    pub fn extract_alpha(&self, paint: Option<&native_graphics_paint_client::Paint>,
        offsets: Option<&mut [i32]>) -> Result<Self, CallbackFailure> {
        extern "C"{fn native_bitmap_sdk_extract_alpha(source:*const Reference,paint:*const c_void,
            offsets:*mut i32,length:usize,present:bool,output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        let (pointer, length, present) = offsets.map_or((std::ptr::null_mut(), 0, false),
            |value| (value.as_mut_ptr(), value.len(), true));
        let paint = paint.map_or(std::ptr::null(), |paint| paint.as_borrowed_native_handle());
        // The Bitmap/Paint owners serialize native access. Offsets are written
        // only within the given slice, and success transfers one Bitmap reference.
        unsafe {
            result(native_bitmap_sdk_extract_alpha(self.0.as_reference(), paint, pointer,
                length, present, output.as_mut_ptr()))?;
            Ok(Self::from_owned_reference(output.assume_init()))
        }
    }
    /// Original BitmapFactory.decodeByteArray with null Options and legal null result.
    pub fn decode_byte_array(data:Option<&[u8]>,offset:i32,length:i32)
        ->Result<Option<Self>,CallbackFailure> {
        let mut output=MaybeUninit::uninit();
        let mut present=false;
        result(unsafe { native_bitmap_sdk_decode_bytes(data.map_or(std::ptr::null(),<[u8]>::as_ptr),
            data.map_or(0,<[u8]>::len),data.is_some(),offset,length,&mut present,output.as_mut_ptr()) })?;
        Ok(present.then(||unsafe { Self::from_owned_reference(output.assume_init()) }))
    }
    /// Calls the original shared mutable Bitmap constructor, including nullable Config.
    pub fn create(width:i32,height:i32,config:Option<Config>)->Result<Self,CallbackFailure> {
        let mut output=MaybeUninit::uninit();
        result(unsafe { native_bitmap_sdk_create(width,height,config.is_some(),
            config.map_or(0,|value|value as i32),output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }
    /// # Safety
    /// This is exactly one owned Reference issued by the original Bitmap owner;
    /// it has not been consumed and its resident operations remain loaded.
    pub unsafe fn from_owned_reference(reference: Reference) -> Self {
        // The allocating Framework keeps the synchronized peer in one Arc<Bitmap>.
        Self(unsafe { SharedReference::from_owned(reference) })
    }
    /// Same allocating-owner object capability for synchronous Canvas drawing.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Original getWidth, including the recycled-object warning before return.
    pub fn width(&self) -> Result<i32, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        result(unsafe { native_bitmap_sdk_width(self.0.as_reference(), output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
    /// Original getHeight on the same Bitmap, not cached dimensions in the APP.
    pub fn height(&self) -> Result<i32, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        result(unsafe { native_bitmap_sdk_height(self.0.as_reference(), output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
    /// Original live recycled flag on the allocating owner's object.
    pub fn is_recycled(&self) -> Result<bool, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        result(unsafe { native_bitmap_sdk_is_recycled(self.0.as_reference(), output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
    /// Original getByteCount warning and same native rowBytes/height query.
    pub fn byte_count(&self) -> Result<i32, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        result(unsafe { native_bitmap_sdk_byte_count(self.0.as_reference(), output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }
    /// Original recycle; releasing this SDK reference is a distinct operation.
    pub fn recycle(&self) -> Result<(), CallbackFailure> {
        result(unsafe { native_bitmap_sdk_recycle(self.0.as_reference()) })
    }
    /// Original scaling with the caller's filter flag, including the identity return.
    pub fn scaled(&self, width: i32, height: i32, filter: bool) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        result(unsafe { native_bitmap_sdk_create_scaled(self.0.as_reference(), width, height, filter,
            output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }
}
