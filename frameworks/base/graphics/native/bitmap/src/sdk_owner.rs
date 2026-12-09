// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Bitmap.java
// Copyright (C) 2006 The Android Open Source Project

//! Actual Bitmap SDK issuance. A Reference denotes the whole original Bitmap
//! Arc, never its HWUI peer, a dimensions snapshot, or another owner's layout.
use crate::native_bitmap::Bitmap;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc,Mutex}};

/// # Safety
/// The Bitmap reference is originally issued and the shader output is exclusive.
// API: C:android.graphics.BitmapShader#<init>(android.graphics.Bitmap,android.graphics.Shader.TileMode,android.graphics.Shader.TileMode)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_shader_sdk_new(bitmap: *const Reference, x: i32, y: i32,
    output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let bitmap = bitmap.as_ref().map(|value| Bitmap::from_borrowed_reference(value)).transpose()?;
        #[cfg(not(native_framework_libcore))]
        let bitmap = bitmap.map(|bitmap| bitmap as crate::native_graphics_shader::ShaderBitmapSource);
        let (_, shader) = crate::native_graphics_shader::BitmapShader::new(bitmap, x, y)?;
        output.write(crate::native_graphics_shader::sdk::reference(shader));
        Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original Bitmap.prepareToDraw on the canonical allocating Bitmap.
/// # Safety
/// Canonical bitmap reference remains live through its same native peer operation.
// API: M:android.graphics.Bitmap#prepareToDraw()
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_prepare_to_draw(reference:*const Reference)->*mut c_void{
    call(reference,|bitmap|bitmap.prepare_to_draw())
}

/// Original getConfig, retaining the original nativeToConfig legal null and
/// recycled-warning order. No constructor inference is substituted for a read.
/// # Safety
/// Canonical Bitmap reference and exclusive writable output storage.
// API: M:android.graphics.Bitmap#getConfig()
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_config(bitmap:*const Reference,present:*mut bool,output:*mut i32)->*mut c_void{
    let result=(||{
        let bitmap=Bitmap::from_borrowed_reference(bitmap.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let config=bitmap.config()?;present.write(config.is_some());if let Some(config)=config{output.write(config);}Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original compress API with the selected same canonical BAOS stream. The
/// owner preserves checks, StrictMode/trace and the mature native compressor.
/// # Safety
/// Canonical Bitmap and nullable original stream references remain live and
/// serialized through the synchronous native/stream borrow and failure return.
// API: M:android.graphics.Bitmap#compress(android.graphics.Bitmap.CompressFormat,int,java.io.OutputStream)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_compress(bitmap:*const Reference,format_present:bool,format:i32,
    quality:i32,stream:*const Reference,output:*mut bool)->*mut c_void{
    let result=(||{
        let bitmap=Bitmap::from_borrowed_reference(bitmap.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(bitmap.compress(format_present.then_some(format),quality,stream.as_ref())?);Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

// API: C:android.graphics.BitmapFactory.Options#<init>()
unsafe extern "C" fn retain_options(data:*const c_void) {
    Arc::increment_strong_count(data.cast::<Mutex<crate::native_bitmap::DecodeOptions>>());
}
// API: C:android.graphics.BitmapFactory.Options#<init>()
unsafe extern "C" fn release_options(data:*const c_void) {
    drop(Arc::from_raw(data.cast::<Mutex<crate::native_bitmap::DecodeOptions>>()));
}
unsafe fn options(reference:&Reference)->Result<Arc<Mutex<crate::native_bitmap::DecodeOptions>>,CallbackFailure> {
    if !reference.has_class(OPTIONS_REFERENCE_CLASS.identity()) {
        return Err(crate::native_bitmap::boundary("BitmapFactory.Options capability has the wrong issuer"));
    }
    Arc::increment_strong_count(reference.as_ptr().cast::<Mutex<crate::native_bitmap::DecodeOptions>>());
    Ok(Arc::from_raw(reference.as_ptr().cast::<Mutex<crate::native_bitmap::DecodeOptions>>()))
}
/// Original freshly initialized Options object in the allocating Frame owner.
/// # Safety
/// output is exclusive uninitialized Reference storage.
// API: C:android.graphics.BitmapFactory.Options#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_factory_options_sdk_new(output:*mut Reference) {
    output.write(unsafe { Reference::from_class_parts( Arc::into_raw(Arc::new(Mutex::new(crate::native_bitmap::DecodeOptions::default()))).cast(),
        retain_options,release_options, OPTIONS_REFERENCE_CLASS.identity()) });
}
/// Same Options field write, without copying the Options object into the APP.
/// # Safety
/// reference is a live Options capability; config is a nullable original enum value.
// API: F:android.graphics.BitmapFactory.Options#inPreferredConfig
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_factory_options_sdk_preferred_config(reference:*const Reference,
    present:bool,config:i32)->*mut c_void {
    let result=(||{
        let reference=reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let options=options(reference)?;
        options.lock().unwrap().in_preferred_config=present.then_some(config);
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original Options overload on the same original byte[] and Options receiver.
/// # Safety
/// Input arrays/Options remain borrowed and serialized through this synchronous API.
// API: M:android.graphics.BitmapFactory#decodeByteArray(byte[],int,int,android.graphics.BitmapFactory.Options)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_decode_bytes_options(data:*const u8,count:usize,
    data_present:bool,offset:i32,length:i32,options_reference:*const Reference,
    present:*mut bool,output:*mut Reference)->*mut c_void {
    let result=(||{
        let data=if !data_present {None}else if count==0{Some(&[][..])}
            else{Some(std::slice::from_raw_parts(data,count))};
        let bitmap=if let Some(reference)=options_reference.as_ref(){
            let options=options(reference)?;
            let mut fields=options.lock().unwrap();
            Bitmap::decode_byte_array_with_options(data,offset,length,&mut fields)?
        }else{Bitmap::decode_byte_array(data,offset,length)?};
        present.write(bitmap.is_some());
        if let Some(bitmap)=bitmap{output.write(bitmap.as_reference());}
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original copy result, including legal allocation-null and nullable Config.
/// # Safety
/// Source is a live Bitmap-issued capability; outputs are exclusive.
// API: M:android.graphics.Bitmap#copy(android.graphics.Bitmap.Config,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_copy(source:*const Reference,config_present:bool,
    config:i32,mutable:bool,present:*mut bool,output:*mut Reference)->*mut c_void {
    call(source,|source|{
        let bitmap=source.copy(config_present.then_some(config),mutable)?;
        present.write(bitmap.is_some());
        if let Some(bitmap)=bitmap{output.write(bitmap.as_reference());}
        Ok(())
    })
}
/// Original ByteBuffer argument; never reinterprets it as a bitmap-owned byte[].
/// # Safety
/// Buffer's original backing array is borrowed by its SDK through return.
// API: M:android.graphics.Bitmap#copyPixelsFromBuffer(java.nio.Buffer)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_copy_pixels_from_buffer(source:*const Reference,
    buffer:*const native_direct_buffer_abi::HeapReference)->*mut c_void {
    call(source,|source|source.copy_pixels_from_buffer(buffer.as_ref()))
}
/// Original output Buffer argument, with the same exclusive backing-array loan.
/// # Safety
/// Buffer originates in WritableByteBuffer and remains exclusively borrowed through return.
// API: M:android.graphics.Bitmap#copyPixelsToBuffer(java.nio.Buffer)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_copy_pixels_to_buffer(source:*const Reference,
    buffer:*const native_direct_buffer_abi::HeapReference)->*mut c_void{
    call(source,|source|source.copy_pixels_to_buffer(buffer.as_ref()))
}
/// Original color fill on this same bitmap.
/// # Safety
/// source is a live Bitmap issuer's reference.
// API: M:android.graphics.Bitmap#eraseColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_erase_color(source:*const Reference,color:i32)->*mut c_void{
    call(source,|source|source.erase_color(color))
}
/// Original getPixel coordinates and same native peer.
/// # Safety
/// source is live and output is writable uninitialized int storage.
// API: M:android.graphics.Bitmap#getPixel(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_get_pixel(source:*const Reference,x:i32,y:i32,
    output:*mut i32)->*mut c_void{
    call(source,|source|{output.write(source.pixel(x,y)?);Ok(())})
}

// API: M:android.graphics.Bitmap#getByteCount()
unsafe extern "C" fn retain_bitmap(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Bitmap>());
}
// API: M:android.graphics.Bitmap#getByteCount()
unsafe extern "C" fn release_bitmap(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Bitmap>()));
}
impl Bitmap {
    /// Issues one original allocation lease, with this owner's real operations.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts( Arc::into_raw(self.clone()).cast(),
            retain_bitmap, release_bitmap, BITMAP_REFERENCE_CLASS.identity()) }
    }
    /// Retains this owner's SAME Bitmap after checking the constructor issuer.
    /// # Safety
    /// reference is a live borrowed SDK lease throughout this synchronous call.
    /// The operations prove its owner; the caller must not forge its data field.
    pub unsafe fn from_borrowed_reference(reference: &Reference)
        -> Result<Arc<Self>, CallbackFailure> {
        if !reference.has_class(BITMAP_REFERENCE_CLASS.identity()) {
            return Err(crate::native_bitmap::boundary("Bitmap Reference was not issued by its original owner"));
        }
        Arc::increment_strong_count(reference.as_ptr().cast::<Self>());
        Ok(Arc::from_raw(reference.as_ptr().cast::<Self>()))
    }
}
unsafe fn call(reference: *const Reference,
    body: impl FnOnce(Arc<Bitmap>) -> Result<(), CallbackFailure>) -> *mut c_void {
    let result = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|reference| Bitmap::from_borrowed_reference(reference)).and_then(body);
    result.map_or_else(CallbackFailure::into_owned_handle, |()| std::ptr::null_mut())
}

/// Original selected software extractAlpha, returning the real Bitmap object
/// and optional caller offsets; no fake alpha pixels or inferred OOME class.
/// # Safety
/// Source/Paint/array remain live and serialized for this synchronous graphics API.
// API: M:android.graphics.Bitmap#extractAlpha(android.graphics.Paint,int[])
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_extract_alpha(source:*const Reference,paint:*const c_void,
    offsets:*mut i32,length:usize,present:bool,output:*mut Reference)->*mut c_void{
    let result=(||{
        let source=Bitmap::from_borrowed_reference(source.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let offsets=if !present{None}else if length==0{Some(&mut[][..])}else{
            Some(std::slice::from_raw_parts_mut(offsets,length))};
        let bitmap=source.extract_alpha(paint,offsets)?;
        output.write(bitmap.as_reference());Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original mutable Bitmap.createBitmap(width,height,Config) overload.
/// # Safety
/// Config is a nullable original enum projection; output is writable/uninitialized.
// API: M:android.graphics.Bitmap#createBitmap(int,int,android.graphics.Bitmap.Config)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_create(width:i32,height:i32,config_present:bool,
    config:i32,output:*mut Reference)->*mut c_void {
    match Bitmap::create(width,height,config_present.then_some(config)) {
        Ok(bitmap)=> { output.write(bitmap.as_reference());std::ptr::null_mut() },
        Err(error)=>error.into_owned_handle(),
    }
}

/// Original null-Options byte-array decoder; keeps null data distinct from []
/// and leaves output unread on either legal null or original failure.
/// # Safety
/// Data is borrowed for this synchronous call; both output slots are exclusive.
// API: M:android.graphics.BitmapFactory#decodeByteArray(byte[],int,int)
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_decode_bytes(data:*const u8,count:usize,
    data_present:bool,offset:i32,length:i32,present:*mut bool,output:*mut Reference)->*mut c_void {
    let data=if !data_present { None } else if count==0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(data,count)) };
    match Bitmap::decode_byte_array(data,offset,length) {
        Ok(bitmap)=> {
            present.write(bitmap.is_some());
            if let Some(bitmap)=bitmap { output.write(bitmap.as_reference()); }
            std::ptr::null_mut()
        },
        Err(error)=>error.into_owned_handle(),
    }
}
// API: M:android.graphics.Bitmap#getWidth()
/// Original getWidth, including its recycled-object warning.
/// # Safety
/// reference is live and Bitmap-issued; output is writable through return.
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_width(reference: *const Reference, output: *mut i32)
    -> *mut c_void {
    call(reference, |bitmap| { bitmap.warn_recycled("getWidth")?; output.write(bitmap.width); Ok(()) })
}
/// Original Bitmap.getDensity reads the same mutable density field, without
/// a recycled check or a Drawable-density substitution.
/// # Safety
/// reference/output are paired original API loans through this call.
// API: M:android.graphics.Bitmap#getDensity()
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_density(reference:*const Reference,output:*mut i32)->*mut c_void{
    call(reference,|bitmap|{output.write(bitmap.density());Ok(())})
}
// API: M:android.graphics.Bitmap#getHeight()
/// Original getHeight on the same allocating Bitmap.
/// # Safety
/// reference is live and Bitmap-issued; output is writable through return.
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_height(reference: *const Reference, output: *mut i32)
    -> *mut c_void {
    call(reference, |bitmap| { bitmap.warn_recycled("getHeight")?; output.write(bitmap.height); Ok(()) })
}
// API: M:android.graphics.Bitmap#isRecycled()
/// Original Bitmap.isRecycled field read.
/// # Safety
/// reference is live and Bitmap-issued; output is writable through return.
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_is_recycled(reference: *const Reference,
    output: *mut bool) -> *mut c_void {
    call(reference, |bitmap| { output.write(bitmap.is_recycled()); Ok(()) })
}
// API: M:android.graphics.Bitmap#getByteCount()
/// Original Bitmap.getByteCount and recycled warning/zero branch.
/// # Safety
/// reference is live and Bitmap-issued; output is writable through return.
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_byte_count(reference: *const Reference,
    output: *mut i32) -> *mut c_void {
    call(reference, |bitmap| { output.write(bitmap.byte_count()?); Ok(()) })
}
// API: M:android.graphics.Bitmap#recycle()
/// Original explicit recycle of this same Bitmap, not final-reference destruction.
/// # Safety
/// reference is live and Bitmap-issued during this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_recycle(reference: *const Reference) -> *mut c_void {
    call(reference, |bitmap| { bitmap.recycle(); Ok(()) })
}
// API: M:android.graphics.Bitmap#createScaledBitmap(android.graphics.Bitmap,int,int,boolean)
/// Original selected createScaledBitmap(filter=false) allocation/identity return.
/// # Safety
/// reference is live and Bitmap-issued; output is uninitialized writable storage.
#[no_mangle]
pub unsafe extern "C" fn native_bitmap_sdk_create_scaled(reference: *const Reference,
    width: i32, height: i32, filter: bool, output: *mut Reference) -> *mut c_void {
    call(reference, |bitmap| {
        let scaled = bitmap.scaled_with_filter(width, height, filter)?;
        output.write(scaled.as_reference());
        Ok(())
    })
}

static BITMAP_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static OPTIONS_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
