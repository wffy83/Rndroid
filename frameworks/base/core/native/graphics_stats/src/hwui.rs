// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Language-only replacements for GraphicsStatsService's original JNI calls.
//! The mature HWUI ProfileData/file/protobuf/puller implementation is unchanged.
use super::{GraphicsStatsService,Result,boundary};
use std::{ffi::c_void,sync::Arc};
extern "C"{
    fn native_graphics_stats_ashmem_size()->i32;
    fn native_graphics_stats_init(context:*const c_void,
        pull:unsafe extern "C" fn(*const c_void,bool,*mut c_void)->bool,
        release:unsafe extern "C" fn(*const c_void));
    fn native_graphics_stats_save(path:*const u8,path_length:usize,package:*const u8,package_length:usize,
        version:i64,start:i64,end:i64,data:*const u8,length:usize);
    fn native_graphics_stats_dump_create(fd:i32,proto:bool)->*mut c_void;
    fn native_graphics_stats_dump_buffer(dump:*mut c_void,path:*const u8,path_length:usize,
        package:*const u8,package_length:usize,version:i64,start:i64,end:i64,data:*const u8,length:usize);
    fn native_graphics_stats_dump_file(dump:*mut c_void,path:*const u8,length:usize);
    fn native_graphics_stats_dump_finish_memory(dump:*mut c_void,data:*mut c_void,last_full_day:bool);
}
pub(super) fn ashmem_size()->i32{unsafe{native_graphics_stats_ashmem_size()}}
pub(super) unsafe fn init(service:Arc<GraphicsStatsService>){
    native_graphics_stats_init(Arc::into_raw(service).cast(),pull,release_service);
}
// ABI-INTEROP: nativeDestructor
unsafe extern "C" fn release_service(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<GraphicsStatsService>()) });
}
// ABI-INTEROP: graphicsStatsPullCallback
unsafe extern "C" fn pull(service:*const c_void,last_full_day:bool,data:*mut c_void)->bool{
    let service=&*service.cast::<GraphicsStatsService>();
    match service.pull_graphics_stats(last_full_day,data){
        Ok(())=>true,
        Err(error)=>{
            // Original JNI ExceptionDescribe/ExceptionClear, not an uncaught
            // exception on the stats pull thread or a fabricated PULL_SUCCESS.
            let stream=crate::native_system_output::OutputLease::acquire(true);
            if !stream.is_null(){
                if let Some(readout)=native_throwable_sdk::borrowed_readout(&error){
                    let target=crate::native_throwable_text::native_throwable_print_stream_target(stream.as_raw());
                    let completion=native_throwable_print_abi::native_throwable_print_exception(readout,&target);
                    if !matches!(completion,native_throwable_print_abi::CallResult::Complete){
                        // ExceptionClear also retires a secondary print failure.
                        // The shared output reader owns primary AND suppressed
                        // payloads through their complete foreign release RETURN.
                        drop(native_throwable_sdk::callback_failure_from_print_completion(completion));
                    }
                }
            }
            false
        }
    }
}
fn encoded(units:&[u16])->Result<Vec<u8>>{
    // Reached paths and package names are original validated scalar names.
    // Do not silently substitute replacement characters for an invalid String.
    String::from_utf16(units).map(String::into_bytes)
        .map_err(|_|boundary("GraphicsStats JNI String conversion for malformed UTF-16 is unpaired"))
}
pub(super) fn save(path:&[u16],info:&super::buffers::BufferInfo,data:&[u8])->Result<()>{
    let path=encoded(path)?;let package=encoded(&info.package)?;
    unsafe{native_graphics_stats_save(path.as_ptr(),path.len(),package.as_ptr(),package.len(),
        info.version,info.start,info.end.load(std::sync::atomic::Ordering::Relaxed),data.as_ptr(),data.len());}Ok(())
}
pub(super) struct Dump(*mut c_void);
impl Dump{
    pub(super) fn new(fd:i32,proto:bool)->Self{Self(unsafe{native_graphics_stats_dump_create(fd,proto)})}
    pub(super) fn buffer(&self,path:&[u16],data:&super::buffers::HistoricalBuffer)->Result<()>{
        let path=encoded(path)?;let package=encoded(&data.info.package)?;
        unsafe{native_graphics_stats_dump_buffer(self.0,path.as_ptr(),path.len(),package.as_ptr(),package.len(),
            data.info.version,data.info.start,data.info.end.load(std::sync::atomic::Ordering::Relaxed),
            data.data.as_ptr(),data.data.len());}Ok(())
    }
    pub(super) fn file(&self,path:&[u16])->Result<()>{
        let path=encoded(path)?;unsafe{native_graphics_stats_dump_file(self.0,path.as_ptr(),path.len());}Ok(())
    }
    pub(super) unsafe fn finish_memory(self,data:*mut c_void,last_full_day:bool){
        native_graphics_stats_dump_finish_memory(self.0,data,last_full_day);
    }
}
// Dump has no implicit finish: its original caller's explicit finally chooses
// text/proto versus in-memory finish, including an exception from the body.
