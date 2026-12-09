// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ResourcesImpl.openRawResource's original streaming Asset, retained with the
//! same AssetManager generation. No fd/whole-buffer substitute is used.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::asset_file_descriptor::{file_not_found, package_failure, resource_failure};
use native_framework_resources::ResourceAssets;
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::{caused, LocalExceptionReadout};
use std::{ffi::{c_char,c_void,CString}, sync::{Arc,Mutex}};

extern "C" {
    fn native_resource_manager_open_non_asset(manager:*const c_void,cookie:i32,path:*const c_char)->*mut c_void;
    fn native_resource_manager_asset_length(asset:*const c_void)->i64;
    // ABI-INTEROP: NativeAssetGetRemainingLength
    fn native_resource_manager_asset_remaining_length(asset:*const c_void)->i64;
    fn native_resource_manager_asset_destroy(asset:*mut c_void);
    fn native_resource_manager_asset_read(asset:*mut c_void,buffer:*mut c_void,length:usize)->i64;
    fn native_stack_trace_capture()->*mut c_void;
}
enum ReadBuffer<'a>{
    Private(&'a mut[u8]),
    #[cfg(target_os="android")]
    Shared(&'a native_core_oj::native_buffered_input_stream::ByteArray),
}
impl ReadBuffer<'_>{
    fn len(&self)->usize{match self{Self::Private(bytes)=>bytes.len(),
        #[cfg(target_os="android")]Self::Shared(bytes)=>bytes.len()as usize}}
    unsafe fn read(&mut self,asset:*mut c_void,offset:usize,count:usize)->i64{
        match self{Self::Private(bytes)=>native_resource_manager_asset_read(asset,
            bytes.as_mut_ptr().add(offset).cast(),count),
            #[cfg(target_os="android")]Self::Shared(bytes)=>bytes.with_bytes_mut(|bytes|
                native_resource_manager_asset_read(asset,bytes.as_mut_ptr().add(offset).cast(),count))}
    }
}
struct Stream { asset:*mut c_void, parent:Option<ResourceAssets>, length:i64 }
// The original Asset's cursor is protected only against safe concurrent Rust
// access; it is neither duplicated nor put in a shared stream registry.
unsafe impl Send for Stream {}

/// Original AssetInputStream object; its Asset and parent refs are released by
/// close, with final Drop providing the original finalize-close effect.
pub struct AssetInputStream { stream:Mutex<Stream> }
impl AssetInputStream {
    /// Original read(byte[]): ensureOpen, requireNonNull(b), then native read.
    /// The same Asset cursor is used; no whole-asset allocation or FD substitute.
    pub fn read(&self,bytes:Option<&mut [u8]>)->Result<i32,CallbackFailure>{
        let length=bytes.as_ref().map_or(0,|bytes|bytes.len());
        self.read_range(bytes.map(ReadBuffer::Private),0,length)
    }
    fn read_range(&self,bytes:Option<ReadBuffer<'_>>,offset:usize,count:usize)->Result<i32,CallbackFailure>{
        enum Failure{Closed,Null,Length,Bounds,Io}
        let result=(||{
            let stream=self.stream.lock().unwrap();
            if stream.asset.is_null(){return Err(Failure::Closed);}
            let mut bytes=bytes.ok_or(Failure::Null)?;
            if bytes.len()>i32::MAX as usize{return Err(Failure::Length);}
            // Original nativeAssetRead len==0 precedes every range check,
            // after Java ensureOpen and Objects.requireNonNull(b,"b").
            if count==0{return Ok(0);}
            if offset>bytes.len()||count>bytes.len()-offset{return Err(Failure::Bounds);}
            let read=unsafe{bytes.read(stream.asset,offset,count)};
            match read.cmp(&0){std::cmp::Ordering::Less=>Err(Failure::Io),std::cmp::Ordering::Equal=>Ok(-1),std::cmp::Ordering::Greater=>Ok(read as i32)}
        })();
        // Throwable construction and source release never occur under stream storage.
        result.map_err(|failure|match failure{
            Failure::Closed=>native_throwable_sdk::illegal_state_message(Some(
                &"AssetInputStream is closed".to_utf16_vec())),
            Failure::Null=>native_throwable_sdk::null_pointer_message(Some(&[98])),
            Failure::Length=>native_throwable_sdk::out_of_memory_failure(),
            Failure::Bounds=>native_throwable_sdk::index_out_of_bounds_message(Some(&[])),
            Failure::Io=>native_throwable_sdk::io_message(Some(&[])),
        })
    }
    /// Original available(), using the same Asset's current cursor.
    pub fn available(&self)->Result<i32,CallbackFailure>{
        let remaining={let stream=self.stream.lock().unwrap();
            if stream.asset.is_null(){None}else{Some(unsafe{native_resource_manager_asset_remaining_length(stream.asset)})}};
        remaining.map(|value|value.min(i64::from(i32::MAX)) as i32).ok_or_else(||
            native_throwable_sdk::illegal_state_message(Some(&"AssetInputStream is closed".to_utf16_vec())))
    }
    /// Issues another reference to this same original stream allocation.
    pub fn reference(self:&Arc<Self>)->native_application_abi::Reference{
        unsafe { native_application_abi::Reference::from_class_parts(Arc::into_raw(self.clone()).cast(),retain,release, REFERENCE_CLASS.identity()) }
    }
    /// Original AssetManager.openNonAsset(cookie,path,ACCESS_STREAMING), using
    /// the already-captured ResourcesImpl assets/value, without a second getValue.
    pub(super) fn open_non_asset(assets:ResourceAssets,cookie:i32,path:&str)
        ->Result<Self,CallbackFailure> {
        let path_c=CString::new(path).map_err(|_|CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,"resource asset path contains NUL")))?;
        let stream=unsafe {assets.with_asset_manager_monitor(|manager| {
            let asset=native_resource_manager_open_non_asset(manager,cookie,path_c.as_ptr());
            if asset.is_null(){return Err(package_failure(file_not_found(path)));}
            let length=native_resource_manager_asset_length(asset);
            Ok(Stream{asset,parent:Some(assets.clone()),length})
        })}.map_err(resource_failure)?;
        Ok(Self{stream:Mutex::new(stream)})
    }
    /// Original constructor-time Asset length, not a reread/decoded buffer size.
    pub fn length(&self)->i64 { self.stream.lock().unwrap().length }
    /// Borrows the same native Asset through the synchronous nativeDecodeAsset.
    /// The callback may not retain the raw Asset or reenter/close this stream.
    pub fn with_native_asset<T>(&self,read:impl FnOnce(*mut c_void)->T)->T {
        let stream=self.stream.lock().unwrap();
        read(stream.asset)
    }
    /// Original idempotent close: nativeAssetDestroy precedes the parent ref
    /// retirement. No delayed fd close or generation cache is introduced.
    pub fn close(&self) {
        let retired={ let mut fields=self.stream.lock().unwrap();
            let asset=std::mem::replace(&mut fields.asset,std::ptr::null_mut());
            (asset,fields.parent.take()) };
        if !retired.0.is_null() { unsafe { native_resource_manager_asset_destroy(retired.0); } }
        drop(retired.1);
    }
}
#[cfg(target_os="android")]
impl native_core_oj::native_buffered_input_stream::InputStream for AssetInputStream {
    unsafe fn read(&self,bytes:*mut u8,length:usize,offset:i32,count:i32)->Result<i32,CallbackFailure>{
        let bytes=if bytes.is_null(){None}else{Some(std::slice::from_raw_parts_mut(bytes,length))};
        // Negative values become out-of-range only after the original ensureOpen/null checks.
        self.read_range(bytes.map(ReadBuffer::Private),offset as usize,count as usize)
    }
    unsafe fn read_one(&self)->Result<i32,CallbackFailure>{
        let value={let stream=self.stream.lock().unwrap();
            if stream.asset.is_null(){None}else{
                let mut byte=0u8;
                let read=native_resource_manager_asset_read(stream.asset,(&mut byte as *mut u8).cast(),1);
                Some(if read==1{i32::from(byte)}else{-1})
            }};
        value.ok_or_else(||native_throwable_sdk::illegal_state_message(Some(
            &"AssetInputStream is closed".to_utf16_vec())))
    }
    unsafe fn read_array(&self,bytes:Option<&native_core_oj::native_buffered_input_stream::ByteArray>,
        offset:i32,count:i32)->Result<i32,CallbackFailure>{
        self.read_range(bytes.map(ReadBuffer::Shared),offset as usize,count as usize)
    }
    unsafe fn read_all(&self,bytes:Option<&native_core_oj::native_buffered_input_stream::ByteArray>)
        ->Result<i32,CallbackFailure>{
        let length=bytes.map_or(0,|bytes|bytes.len()as usize);
        // AssetInputStream performs ensureOpen/null("b") before using length.
        self.read_range(bytes.map(ReadBuffer::Shared),0,length)
    }
    fn available(&self)->Result<i32,CallbackFailure>{AssetInputStream::available(self)}
    fn close(&self)->Result<(),CallbackFailure>{AssetInputStream::close(self);Ok(())}
}
impl Drop for AssetInputStream { fn drop(&mut self) { self.close(); } }

// API: M:android.content.res.Resources#openRawResource(int)
unsafe extern "C" fn retain(raw:*const c_void){Arc::increment_strong_count(raw.cast::<AssetInputStream>());}
// API: M:android.content.res.Resources#openRawResource(int)
unsafe extern "C" fn release(raw:*const c_void){drop(Arc::from_raw(raw.cast::<AssetInputStream>()));}
/// Same-platform loan of the actual API-created stream, never a copied cursor.
/// # Safety
/// The supplied original reference remains retained through the returned borrow.
pub unsafe fn borrowed(reference:&native_application_abi::Reference)->Result<&AssetInputStream,CallbackFailure>{
    if !reference.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "AssetInputStream has another allocating issuer")));
    }
    Ok(&*reference.as_ptr().cast::<AssetInputStream>())
}
/// Original Resources.openRawResource on its retained Resources receiver.
/// # Safety
/// Handle is the same original Resources handle; output is uninitialized writable storage.
// API: M:android.content.res.Resources#openRawResource(int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_open_raw_resource(handle:*const c_void,id:u32,
    output:*mut native_application_abi::Reference)->*mut c_void{
    match reference_open_raw_resource(handle,id){
        Ok(stream)=>{output.write(Arc::new(stream).reference());std::ptr::null_mut()},
        Err(error)=>error.into_owned_handle(),
    }
}
/// Original close on the same nullable InputStream API argument.
/// # Safety
/// A non-null argument borrows a live constructor-issued stream until RETURN.
// API: M:java.io.InputStream#close()
#[no_mangle]
pub unsafe extern "C" fn native_resources_input_stream_close(reference:*const native_application_abi::Reference)
    ->*mut c_void{
    let result=reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|reference|borrowed(reference));
    match result{Ok(stream)=>{stream.close();std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}

#[cfg(all(target_os="android", not(native_framework_libcore)))]
// SAFETY: the same stream's mutex pins its Asset for synchronous native calls;
// no raw Asset escapes the borrow, and close delegates to the same idempotent owner.
unsafe impl crate::native_image_decoder::AssetInputStream for AssetInputStream {
    fn with_native_asset(&self,body:&mut dyn FnMut(*mut c_void)) {
        AssetInputStream::with_native_asset(self,body);
    }
    fn close(&self){AssetInputStream::close(self);}
}

fn caught_not_found(path:Option<&str>,id:u32,original:CallbackFailure)->CallbackFailure {
    let Some(readout)=native_throwable_sdk::borrowed_readout(&original) else { return original; };
    if readout.operations.java_error || readout.operations.thread_death { return original; }
    let Some(cause)=native_throwable_sdk::retained_cause(&original) else { return original; };
    // This overload, unlike openRawResourceFd, explicitly spells a null path.
    let message=format!("File {} from resource ID #0x{id:x}",path.unwrap_or("(null)"));
    static READOUT:LocalExceptionReadout=LocalExceptionReadout { print_no_args: None,
        describe:Some(caused::native_throwable_caused_describe_utf8),
        print_stack:Some(caused::native_throwable_caused_print),leaf_view:None,
        root_view:Some(caused::native_throwable_caused_root_view),
        get_cause:Some(caused::native_throwable_caused_get_cause),
        java_error:false,thread_death:false,runtime_exception:true,unknown_host:false,dead_system:false,
    };
    let object=unsafe { caused::native_throwable_caused_create(
        native_throwable_text_abi::Description::utf8("android.content.res.Resources$NotFoundException",Some(&message))
            .with_catch_membership(native_throwable_text_abi::CatchMembership::ResourcesNotFound),
        native_stack_trace_capture(),cause) };
    native_binder_failure_sdk::status_to_callback_failure(binder::Status::from(
        binder::StatusCode::UNKNOWN_ERROR).with_local_exception(unsafe {
            binder::LocalException::from_owned(object,(&READOUT as *const LocalExceptionReadout).cast(),
                caused::native_throwable_caused_retain,caused::native_throwable_caused_release)
        }))
}
pub(super) fn open(assets:ResourceAssets,id:u32)->Result<AssetInputStream,CallbackFailure> {
    open_with_value(assets, id).map(|(stream, _)| stream)
}

pub(super) fn open_with_value(assets: ResourceAssets, id: u32)
    -> Result<(AssetInputStream, native_framework_resources::ResolvedResourceValue), CallbackFailure>
{
    // getValue is outside the original Exception catch.
    let value=assets.resolve_resource(id,0,true).map_err(resource_failure)?;
    let path=value.string_value();
    let opened=(|| {
        let path=path.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let path_c=CString::new(path).map_err(|_|CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,"resource asset path contains NUL")))?;
        let cookie=value.with_native_value(|raw|unsafe { (*raw).cookie }).map_err(resource_failure)?;
        unsafe { assets.with_asset_manager_monitor(|manager| {
            let asset=native_resource_manager_open_non_asset(manager,cookie,path_c.as_ptr());
            if asset.is_null() { return Err(package_failure(file_not_found(path))); }
            let length=native_resource_manager_asset_length(asset);
            Ok(Stream { asset,parent:Some(assets.clone()),length })
        }) }.map_err(resource_failure)
    })();
    let stream=opened.map_err(|failure|caught_not_found(path,id,failure))?;
    Ok((AssetInputStream { stream:Mutex::new(stream) }, value))
}
/// Same-platform Resources.openRawResource on the current ResourcesImpl.
/// # Safety
/// `handle` is this owner's live retained Resources reference; null is mSystem.
pub unsafe fn reference_open_raw_resource(handle:*const c_void,id:u32)->Result<AssetInputStream,CallbackFailure> {
    let assets=super::package_resources::source(handle)?;
    open(assets,id)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
