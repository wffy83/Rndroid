// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/MemoryFile.java
//   Copyright (C) 2008 The Android Open Source Project
// frameworks/base/core/jni/android_os_MemoryFile.cpp
//   Copyright (C) 2008 The Android Open Source Project

//! Complete android.os.MemoryFile.java and its two original stream classes.
//! SharedMemory/FD/NIO/ashmem retain their original owners. There is no second mapping,
//! descriptor table or GC mechanism. Streams retain their same outer MemoryFile.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::native_direct_buffer::MappedByteBuffer;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use crate::native_shared_memory::{SharedMemory, SharedMemoryDescriptor};
use native_utf16::EncodeUtf16 as _;
use std::{
    ffi::c_void,
    sync::{
        atomic::{AtomicBool, AtomicI32, Ordering},
        Arc, Mutex,
    },
};
type Array=native_core_oj::native_buffered_input_stream::ByteArray;
type Result<T> = std::result::Result<T, CallbackFailure>;
/// Original unused private diagnostic tag; no mutable reader or writer exists.
pub const TAG: &str = "MemoryFile";
extern "C" {
    fn native_memory_file_pin(fd: i32, pin: bool, purged: *mut bool) -> bool;
    fn native_memory_file_size(fd: i32, error: *mut i32) -> i32;
}
fn io(message: Option<&str>) -> CallbackFailure {
    native_throwable_sdk::io_message(message.map(str::to_utf16_vec).as_deref())
}
fn ctor<T>(
    value: std::result::Result<T, native_core_oj::native_throwable_sdk::ConstructorResult>,
) -> Result<T> {
    value.map_err(|error| unsafe {
        native_core_oj::native_throwable_sdk::constructor_failure(error)
    })
}
fn allocate_byte() -> Result<Box<[u8]>> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(1)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    bytes.push(0);
    Ok(bytes.into_boxed_slice())
}
/// Original MemoryFile instance.
///
/// Holding table: shared / member / same SharedMemory, canonical FD and Closer / last outer hold.
/// mapping / member / same original DirectByteBuffer view / successful deactivate or retirement.
/// monitor / member / original synchronized allowPurging monitor / same outer lifetime.
/// The short mapping mutex protects only the nullable field; native access never holds it.
/// As for DirectByteBuffer, callers serialize reads/writes and every alias against deactivate
/// or close. Those unsafe entry contracts replace Java's undefined concurrent buffer access;
/// no global handle, extra all-instance operation lock or new cleanup thread is introduced.
pub struct MemoryFile {
    shared: Arc<SharedMemory>,
    mapping: Mutex<Option<MappedByteBuffer>>,
    allow_purging: AtomicBool,
    monitor: Monitor,
}
impl MemoryFile {
    /// Original create then mapReadWrite; only the actual ErrnoException catch rethrows IO.
    /// Failed Native construction retires its partially acquired members through their owners.
    pub fn new(name: Option<&[u16]>, length: i32) -> Result<Arc<Self>> {
        fn original<T>(
            value: std::result::Result<T, crate::native_shared_memory::MemoryError>,
        ) -> Result<T> {
            value.map_err(|error| match error.rethrow_as_io() {
                Some(original) => original,
                None => error.into_callback_failure(),
            })
        }
        let shared = original(SharedMemory::create(name, length))?;
        let mapping = original(shared.map_read_write())?;
        Ok(Arc::new(Self {
            shared,
            mapping: Mutex::new(Some(mapping)),
            allow_purging: AtomicBool::new(false),
            monitor: Monitor::new(),
        }))
    }
    fn mapping(&self) -> Option<MappedByteBuffer> {
        self.mapping
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
    /// Original deactivate before SharedMemory.close; a failed unmap skips FD close.
    /// # Safety
    /// Caller excludes every concurrent read/write/stream access and mapping alias use.
    pub unsafe fn close(&self) -> Result<()> {
        self.deactivate()?;
        self.shared.close()
    }
    /// Original unmap first, nullable mapping commit only on normal return.
    /// # Safety
    /// Same serialized unmap contract as close; no active access may race this call.
    pub unsafe fn deactivate(&self) -> Result<()> {
        if let Some(mapping) = self.mapping() {
            SharedMemory::unmap(Some((&mapping).into()))?;
            let retired = self
                .mapping
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            drop(retired);
        }
        Ok(())
    }
    fn check_active(&self) -> Result<()> {
        let active = self
            .mapping
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some();
        if active {
            Ok(())
        } else {
            Err(io(Some("MemoryFile has been deactivated")))
        }
    }
    fn pin(&self, pin: bool) -> Result<bool> {
        let descriptor = self.shared.get_file_descriptor();
        let mut purged = false;
        if unsafe { native_memory_file_pin(descriptor.get_int(), pin, &mut purged) } {
            Ok(purged)
        } else {
            Err(io(None))
        }
    }
    fn begin_access(&self) -> Result<()> {
        self.check_active()?;
        if self.allow_purging.load(Ordering::Relaxed) && self.pin(true)? {
            return Err(io(Some("MemoryFile has been purged")));
        }
        Ok(())
    }
    fn end_access(&self) -> Result<()> {
        if self.allow_purging.load(Ordering::Relaxed) {
            self.pin(false)?;
        }
        Ok(())
    }
    /// Original length delegates to SharedMemory.getSize, including its closed exception.
    pub fn length(&self) -> Result<i32> {
        self.shared.get_size()
    }
    /// Original plain boolean read, independent of active/closed status.
    pub fn is_purging_allowed(&self) -> bool {
        self.allow_purging.load(Ordering::Relaxed)
    }
    /// Original same-instance monitor; call pin before committing mAllowPurging.
    pub fn allow_purging(&self, allow: bool) -> Result<bool> {
        let _monitor = self.monitor.enter();
        let old = self.allow_purging.load(Ordering::Relaxed);
        if old != allow {
            self.pin(!allow)?;
            self.allow_purging.store(allow, Ordering::Relaxed);
        }
        Ok(old)
    }
    /// New original inner stream, retaining this same outer object.
    pub fn get_input_stream(self: &Arc<Self>) -> MemoryInputStream {
        MemoryInputStream {
            file: self.clone(),
            mark: AtomicI32::new(0),
            offset: AtomicI32::new(0),
            single: Mutex::new(None),
        }
    }
    /// New original inner stream with its own offset and lazily allocated byte[1].
    pub fn get_output_stream(self: &Arc<Self>) -> MemoryOutputStream {
        MemoryOutputStream {
            file: self.clone(),
            offset: AtomicI32::new(0),
            single: Mutex::new(None),
        }
    }
    /// Original beginAccess → position → bulk get → finally endAccess, without early bounds.
    /// # Safety
    /// buffer is null or exclusive writable storage of array_length bytes, whose length is a
    /// Java array length (<= i32::MAX). Caller serializes mapping accesses and excludes unmap.
    pub unsafe fn read_bytes(
        &self,
        buffer: *mut u8,
        array_length: usize,
        source: i32,
        dest: i32,
        count: i32,
    ) -> Result<i32> {
        self.begin_access()?;
        let body = (|| {
            let mapping = self
                .mapping()
                .expect("serialized active MemoryFile mapping");
            ctor(mapping.position_original(source))?;
            ctor(mapping.get_array(buffer, array_length, dest, count))?;
            Ok(count)
        })();
        self.end_access()?;
        body
    }
    /// Original beginAccess → position → bulk put → finally endAccess.
    /// # Safety
    /// buffer is null or borrowed for array_length bytes (<= i32::MAX), without aliasing the
    /// destination mapping. All same-mapping access and close/deactivate is serialized.
    pub unsafe fn write_bytes(
        &self,
        buffer: *const u8,
        array_length: usize,
        source: i32,
        dest: i32,
        count: i32,
    ) -> Result<()> {
        self.begin_access()?;
        let body = (|| {
            let mapping = self
                .mapping()
                .expect("serialized active MemoryFile mapping");
            ctor(mapping.position_original(dest))?;
            ctor(mapping.put_array(buffer, array_length, source, count))
        })();
        self.end_access()?;
        body
    }
    // Same original readBytes/writeBytes bodies. The Core buffer does all original
    // checks before taking its primitive-only array loan; finally endAccess is outside it.
    unsafe fn read_array(&self,buffer:Option<&Array>,source:i32,dest:i32,count:i32)->Result<i32>{
        self.begin_access()?;
        let body=(||{
            let mapping=self.mapping().expect("serialized active MemoryFile mapping");
            ctor(mapping.position_original(source))?;
            ctor(mapping.get_shared_array(buffer,dest,count))?;Ok(count)
        })();self.end_access()?;body
    }
    unsafe fn write_array(&self,buffer:Option<&Array>,source:i32,dest:i32,count:i32)->Result<()>{
        self.begin_access()?;
        let body=(||{
            let mapping=self.mapping().expect("serialized active MemoryFile mapping");
            ctor(mapping.position_original(dest))?;
            ctor(mapping.put_shared_array(buffer,source,count))
        })();self.end_access()?;body
    }
    /// Same canonical descriptor and SharedMemory Closer capability; no dup and no active check.
    pub fn get_file_descriptor(&self) -> SharedMemoryDescriptor {
        self.shared.get_file_descriptor()
    }
    /// Original native_get_size accepts any canonical FD (null maps to -1 in JNI), including
    /// valid non-ashmem descriptors, for which ENOTTY is the ordinary -1 result.
    /// # Safety
    /// descriptor is null or a retained canonical Core FD; its actual owner/cap spans this call.
    pub unsafe fn get_size(descriptor: *const c_void) -> Result<i32> {
        let fd = if descriptor.is_null() {
            -1
        } else {
            native_core_oj::native_file_descriptor::native_file_descriptor_get(descriptor)
        };
        let mut error = 0;
        let size = native_memory_file_size(fd, &mut error);
        if error == 0 {
            return Ok(size);
        }
        // Same platformStrError POSIX/Android branch and 80-byte buffer as jniThrowIOException.
        let mut bytes: [std::ffi::c_char; 80] = [0; 80];
        if libc::strerror_r(error, bytes.as_mut_ptr(), bytes.len()) != 0 {
            return Err(io(Some(&format!("errno {error}"))));
        }
        let message = std::ffi::CStr::from_ptr(bytes.as_ptr())
            .to_str()
            .expect("Bionic strerror messages are ASCII");
        Err(io(Some(message)))
    }
}
/// Original MemoryInputStream. file / external hold / same outer instance / stream retirement.
/// single / member / original private lazy byte[1], never escaped / same stream retirement.
/// Offset/mark atomics only make the original unsynchronized scalar state memory safe; stream
/// read callers still serialize this stream, its single-byte buffer and the outer mapping.
pub struct MemoryInputStream {
    file: Arc<MemoryFile>,
    mark: AtomicI32,
    offset: AtomicI32,
    single: Mutex<Option<Box<[u8]>>>,
}
impl MemoryInputStream {
    /// Original available makes the same two getSize calls on its non-EOF path.
    pub fn available(&self) -> Result<i32> {
        if self.offset.load(Ordering::Relaxed) >= self.file.length()? {
            return Ok(0);
        }
        Ok(self
            .file
            .length()?
            .wrapping_sub(self.offset.load(Ordering::Relaxed)))
    }
    /// Original constant capability.
    pub fn mark_supported(&self) -> bool {
        true
    }
    /// readlimit is ignored by this original stream.
    pub fn mark(&self, _readlimit: i32) {
        self.mark
            .store(self.offset.load(Ordering::Relaxed), Ordering::Relaxed);
    }
    /// Original reset does not validate the current file state.
    pub fn reset(&self) {
        self.offset
            .store(self.mark.load(Ordering::Relaxed), Ordering::Relaxed);
    }
    /// Original read preserves its signed-byte return quirk rather than masking to 0xff.
    /// # Safety
    /// Serialize this stream's reads and the underlying mapping, including close/deactivate.
    pub unsafe fn read_one(&self) -> Result<i32> {
        let unallocated = self
            .single
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_none();
        if unallocated {
            let byte = allocate_byte()?;
            *self
                .single
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(byte);
        }
        let pointer = {
            let mut single = self
                .single
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            single.as_mut().unwrap().as_mut_ptr()
        };
        let read = self.read(pointer, 1, 0, 1)?;
        if read != 1 {
            Ok(-1)
        } else {
            Ok(i32::from(pointer.read() as i8))
        }
    }
    /// Original bulk read: precheck before available/count reduction; zero count returns -1.
    /// # Safety
    /// Same array and serialization contract as MemoryFile.read_bytes.
    pub unsafe fn read(
        &self,
        buffer: *mut u8,
        length: usize,
        offset: i32,
        mut count: i32,
    ) -> Result<i32> {
        let invalid = if offset < 0 || count < 0 {
            true
        } else {
            if buffer.is_null() {
                return Err(native_throwable_sdk::null_pointer_message(Some(
                    &"Attempt to get length of null array".to_utf16_vec(),
                )));
            }
            offset.wrapping_add(count) > length as i32
        };
        if invalid {
            return Err(native_throwable_sdk::index_out_of_bounds_message(None));
        }
        count = count.min(self.available()?);
        if count < 1 {
            return Ok(-1);
        }
        let read = self.file.read_bytes(
            buffer,
            length,
            self.offset.load(Ordering::Relaxed),
            offset,
            count,
        )?;
        if read > 0 {
            self.offset.fetch_add(read, Ordering::Relaxed);
        }
        Ok(read)
    }
    /// Original signed skip, including negative n and Java long-to-int compound-assignment.
    pub fn skip(&self, mut count: i64) -> Result<i64> {
        if i64::from(self.offset.load(Ordering::Relaxed)).wrapping_add(count)
            > i64::from(self.file.length()?)
        {
            count = i64::from(
                self.file
                    .length()?
                    .wrapping_sub(self.offset.load(Ordering::Relaxed)),
            );
        }
        self.offset.fetch_add(count as i32, Ordering::Relaxed);
        Ok(count)
    }
    /// Inherited InputStream.close has no effect on the outer MemoryFile.
    pub fn close(&self) -> Result<()> {
        Ok(())
    }
}
impl native_core_oj::native_buffered_input_stream::InputStream for MemoryInputStream {
    unsafe fn read(&self, bytes: *mut u8, length: usize, offset: i32, count: i32) -> Result<i32> {
        MemoryInputStream::read(self, bytes, length, offset, count)
    }
    unsafe fn read_one(&self)->Result<i32>{MemoryInputStream::read_one(self)}
    unsafe fn read_array(&self,buffer:Option<&Array>,offset:i32,mut count:i32)->Result<i32>{
        let invalid=if offset<0||count<0{true}else{
            let buffer=buffer.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
                &"Attempt to get length of null array".to_utf16_vec())))?;
            offset.wrapping_add(count)>buffer.len()
        };
        if invalid{return Err(native_throwable_sdk::index_out_of_bounds_message(None))}
        count=count.min(self.available()?);if count<1{return Ok(-1)}
        let read=self.file.read_array(buffer,self.offset.load(Ordering::Relaxed),offset,count)?;
        if read>0{self.offset.fetch_add(read,Ordering::Relaxed);}Ok(read)
    }
    fn available(&self) -> Result<i32> {
        MemoryInputStream::available(self)
    }
    unsafe fn skip(&self, count: i64) -> Result<i64> {
        MemoryInputStream::skip(self, count)
    }
    fn close(&self) -> Result<()> {
        MemoryInputStream::close(self)
    }
}
/// Original MemoryOutputStream. file / external hold / same outer instance / stream retirement.
/// single / member / original private lazy byte[1] / same stream retirement.
pub struct MemoryOutputStream {
    file: Arc<MemoryFile>,
    offset: AtomicI32,
    single: Mutex<Option<Box<[u8]>>>,
}
impl MemoryOutputStream {
    /// Original writeBytes first, then offset advancement only on success.
    /// # Safety
    /// Same array/mapping contract as MemoryFile.write_bytes; serialize this stream's calls.
    pub unsafe fn write(
        &self,
        buffer: *const u8,
        length: usize,
        offset: i32,
        count: i32,
    ) -> Result<()> {
        self.file.write_bytes(
            buffer,
            length,
            offset,
            self.offset.load(Ordering::Relaxed),
            count,
        )?;
        self.offset.fetch_add(count, Ordering::Relaxed);
        Ok(())
    }
    /// Original int narrowing through the same lazy byte[1] and bulk write override.
    /// # Safety
    /// Same serialization contract as write.
    pub unsafe fn write_one(&self, byte: i32) -> Result<()> {
        let unallocated = self
            .single
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_none();
        if unallocated {
            let byte = allocate_byte()?;
            *self
                .single
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(byte);
        }
        let pointer = {
            let mut single = self
                .single
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            single.as_mut().unwrap().as_mut_ptr()
        };
        pointer.write(byte as u8);
        self.write(pointer, 1, 0, 1)
    }
    /// Inherited OutputStream.flush has no effect.
    pub fn flush(&self) -> Result<()> {
        Ok(())
    }
    /// Inherited OutputStream.close does not close the outer MemoryFile.
    pub fn close(&self) -> Result<()> {
        Ok(())
    }
}

impl native_core_oj::native_buffered_output_stream::OutputStream for MemoryOutputStream{
    unsafe fn write_one(&self,value:i32)->Result<()>{MemoryOutputStream::write_one(self,value)}
    unsafe fn write_array(&self,buffer:Option<&Array>,offset:i32,count:i32)->Result<()>{
        self.file.write_array(buffer,offset,self.offset.load(Ordering::Relaxed),count)?;
        self.offset.fetch_add(count,Ordering::Relaxed);Ok(())
    }
    unsafe fn flush(&self)->Result<()>{MemoryOutputStream::flush(self)}
    unsafe fn close(&self)->Result<()>{MemoryOutputStream::close(self)}
}
