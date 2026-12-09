// Copyright (C) 2026 The Android Open Source Project
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy at http://www.apache.org/licenses/LICENSE-2.0
// Unless required by applicable law or agreed to in writing, software distributed under
// the License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF
// ANY KIND, either express or implied. See the License for the specific language
// governing permissions and limitations under the License.

//! Android ProtoOutputStream operations required by reached persisted schemas.
//! Uses the existing shared C++ EncodedBuffer/encoder; retains Java's single-field omission,
//! sign extension and repeated empty-object policy. FD output uses the original shared FOS.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_proto_output;

use std::ffi::c_void;
use std::ptr::NonNull;

extern "C" {
    fn native_proto_output_create() -> *mut c_void;
    fn native_proto_output_destroy(raw: *mut c_void);
    fn native_proto_output_signed(raw: *mut c_void, field: u32, value: i64) -> bool;
    fn native_proto_output_unsigned32(raw: *mut c_void, field: u32, value: i32) -> bool;
    fn native_proto_output_float32(raw: *mut c_void, field: u32, value: f32) -> bool;
    fn native_proto_output_string(
        raw: *mut c_void,
        field: u32,
        bytes: *const u8,
        len: usize,
    ) -> bool;
    fn native_proto_output_repeated_string(
        raw: *mut c_void,
        field: u32,
        bytes: *const u8,
        len: usize,
    ) -> bool;
    fn native_proto_output_position(raw: *mut c_void) -> usize;
    fn native_proto_output_depth(raw: *mut c_void) -> u32;
    fn native_proto_output_start_repeated(raw: *mut c_void, field: u32) -> u64;
    fn native_proto_output_start_single(raw: *mut c_void, field: u32) -> u64;
    fn native_proto_output_end(raw: *mut c_void, token: u64);
    fn native_proto_output_empty_message(raw: *mut c_void, field: u32) -> bool;
    fn native_proto_output_bytes(
        raw: *mut c_void,
        context: *mut c_void,
        append: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
    ) -> bool;
}

/// Failure is not a successful empty protobuf, and is not an IOException to be swallowed
/// by the logger's disk-error catch. The caller retains the typed cause.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// Allocation failed while acquiring/copying the output buffer.
    Allocation,
    /// The encoder rejected an incomplete/corrupt write sequence.
    Encoding,
}
impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Allocation => "ProtoOutputStream allocation failed",
            Self::Encoding => "ProtoOutputStream encoding failed",
        })
    }
}
impl std::error::Error for Error {}
fn accepted(success: bool) -> Result<(), Error> {
    if success {
        Ok(())
    } else {
        Err(Error::Encoding)
    }
}

/// One original ProtoOutputStream instance; no state is shared with other stream instances.
pub struct Output(NonNull<c_void>);
impl Output {
    /// Same opaque C++ instance for this original owner's platform write subunit.
    /// # Safety
    /// The pointer is borrowed only for a synchronous original protoutil language
    /// boundary call. Retain this Output through RETURN, do not retain the pointer
    /// or concurrently access/drop the C++ object, and do not transfer ownership.
    pub unsafe fn native_backend(&mut self) -> *mut c_void { self.0.as_ptr() }
    /// Creates a fresh original C++ encoder.
    pub fn new() -> Result<Self, Error> {
        NonNull::new(unsafe { native_proto_output_create() })
            .map(Self)
            .ok_or(Error::Allocation)
    }
    /// Single int32: omit zero, encode a negative value as a ten-byte sign-extended varint.
    pub fn int32(&mut self, field: u32, value: i32) -> Result<(), Error> {
        self.int64(field, i64::from(value))
    }
    /// Single int64; Java writeInt64Impl omits zero.
    pub fn int64(&mut self, field: u32, value: i64) -> Result<(), Error> {
        if value == 0 {
            return Ok(());
        }
        accepted(unsafe { native_proto_output_signed(self.0.as_ptr(), field, value) })
    }
    /// Repeated int64 preserves zero entries, as used by SyncStatusInfo's indexed times.
    pub fn repeated_int64(&mut self, field: u32, value: i64) -> Result<(), Error> {
        accepted(unsafe { native_proto_output_signed(self.0.as_ptr(), field, value) })
    }
    /// Java String.getBytes("UTF-8") for retained UTF-16 Parcel strings. CharsetEncoder
    /// owns malformed-surrogate replacement, including its '?' replacement byte.
    pub fn string_utf16(&mut self, field: u32, value: &[u16]) -> Result<(), Error> {
        if value.is_empty() { return Ok(()); }
        let mut encoder = crate::native_charset_encoder::Encoder::new(c"UTF-8")
            .map_err(|_| Error::Encoding)?;
        let mut position = 0;
        let bytes = unsafe { encoder.encode_all(value.as_ptr(),
            i32::try_from(value.len()).map_err(|_| Error::Allocation)?, &mut position) }
            .map_err(|error| match error {
                crate::native_charset_encoder::ConversionError::Allocation(_) => Error::Allocation,
                _ => Error::Encoding,
            })?;
        accepted(unsafe { native_proto_output_string(self.0.as_ptr(), field, bytes.as_ptr(), bytes.len()) })
    }
    /// Single uint32: omit zero; negative Java int values retain their five-byte unsigned
    /// varint representation, distinct from the ten-byte signed-int32 path.
    pub fn uint32(&mut self, field: u32, value: i32) -> Result<(), Error> {
        if value == 0 {
            return Ok(());
        }
        accepted(unsafe { native_proto_output_unsigned32(self.0.as_ptr(), field, value) })
    }
    /// Single float: the shared C++ bridge applies Java's zero omission and canonical NaN.
    pub fn float32(&mut self, field: u32, value: f32) -> Result<(), Error> {
        accepted(unsafe { native_proto_output_float32(self.0.as_ptr(), field, value) })
    }
    /// Single bool: Java `writeBoolImpl` omits false and writes true as varint one.
    /// The field's bool type is fixed by the caller's generated protobuf schema.
    pub fn boolean(&mut self, field: u32, value: bool) -> Result<(), Error> {
        if !value { return Ok(()); }
        accepted(unsafe { native_proto_output_signed(self.0.as_ptr(), field, 1) })
    }
    /// Single string, already in the HAL's Native UTF-8 representation. Embedded NUL is data.
    /// Empty strings are omitted just like null/empty Java strings. No default locale involved.
    pub fn string(&mut self, field: u32, value: &str) -> Result<(), Error> {
        if value.is_empty() {
            return Ok(());
        }
        accepted(unsafe {
            native_proto_output_string(self.0.as_ptr(), field, value.as_ptr(), value.len())
        })
    }
    /// Repeated string keeps even an empty element, preserving indexed token tables.
    pub fn repeated_string(&mut self, field: u32, value: &str) -> Result<(), Error> {
        accepted(unsafe {
            native_proto_output_repeated_string(
                self.0.as_ptr(), field, value.as_ptr(), value.len())
        })
    }
    /// Balanced repeated submessage. An empty element is retained, including nested empties.
    pub fn repeated(
        &mut self,
        field: u32,
        write: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.object(field, true, write)
    }
    /// Balanced single submessage. Java omits an empty single object on end, unlike a
    /// repeated object; the original C++ encoder has exactly that single-object policy.
    pub fn message(
        &mut self,
        field: u32,
        write: impl FnOnce(&mut Self) -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.object(field, false, write)
    }
    /// Same single/repeated begin/write/end implementation, allowing this
    /// owner's platform overloads to retain their actual typed write failure.
    /// A failed write leaves its original open object and committed prefix;
    /// there is deliberately no finally-end or rollback on that path.
    pub fn object<E: From<Error>>(&mut self, field: u32, repeated: bool,
        write: impl FnOnce(&mut Self) -> Result<(), E>) -> Result<(), E> {
        let before = unsafe { native_proto_output_position(self.0.as_ptr()) };
        let token = unsafe { if repeated { native_proto_output_start_repeated(self.0.as_ptr(), field) }
            else { native_proto_output_start_single(self.0.as_ptr(), field) } };
        if token == 0 {
            return Err(Error::Encoding.into());
        }
        write(self)?;
        unsafe { native_proto_output_end(self.0.as_ptr(), token) };
        if repeated && unsafe { native_proto_output_position(self.0.as_ptr()) } == before {
            accepted(unsafe { native_proto_output_empty_message(self.0.as_ptr(), field) })?;
        }
        Ok(())
    }
    /// Original getRawSize: raw EncodedBuffer size before getBytes compacts, encoded
    /// size afterwards. This reads the same C++ object, without a bytes snapshot.
    pub fn raw_size(&self) -> i32 {
        unsafe { native_proto_output_position(self.0.as_ptr()) as i32 }
    }
    /// Original open-message count, read from this same encoder.
    pub fn depth(&self) -> u32 { unsafe { native_proto_output_depth(self.0.as_ptr()) } }
    /// Original getBytes compacts in place and leaves the same stream alive.
    pub fn get_bytes(&mut self) -> Result<Vec<u8>, Error> {
        if self.depth() != 0 { return Err(Error::Encoding); }
        struct Copy {
            bytes: Vec<u8>,
            allocation_failed: bool,
        }
        unsafe extern "C" fn append(raw: *mut c_void, bytes: *const u8, length: usize) -> bool {
            let output = &mut *raw.cast::<Copy>();
            if output.bytes.try_reserve(length).is_err() {
                output.allocation_failed = true;
                return false;
            }
            output
                .bytes
                .extend_from_slice(std::slice::from_raw_parts(bytes, length));
            true
        }
        let mut output = Copy {
            bytes: Vec::new(),
            allocation_failed: false,
        };
        let result = unsafe {
            native_proto_output_bytes(self.0.as_ptr(), (&mut output as *mut Copy).cast(), append)
        };
        if output.allocation_failed {
            return Err(Error::Allocation);
        }
        accepted(result)?;
        Ok(output.bytes)
    }
}
impl Output {
    /// Existing consuming convenience; serialization still uses the same owner.
    pub fn bytes(mut self) -> Result<Vec<u8>, Error> { self.get_bytes() }
}
// The encoder has no thread affinity. Its exclusive Rust owner may move threads;
// shared callers, including TraceBuffer, must serialize access to the same encoder.
unsafe impl Send for Output {}
impl Drop for Output {
    fn drop(&mut self) {
        unsafe {
            native_proto_output_destroy(self.0.as_ptr());
        }
    }
}

/// Consuming file-output form: balanced writes followed by one flush, borrowing the original fd.
/// - output / owned original encoder / same buffered proto fields / flush or drop.
/// - stream / shared original FOS / same descriptor and cursor / flush or drop;
///   the caller retains its explicit close duty.
pub struct FileOutput {
    output: Output,
    stream: FileStream,
}
#[cfg(target_os = "android")]
use native_core_oj::native_file_output_stream::FileOutputStream as FileStream;
#[cfg(not(target_os = "android"))]
use native_file_output_stream_client::FileOutputStream as FileStream;
impl FileOutput {
    /// ProtoOutputStream(OutputStream) retains the exact supplied FileOutputStream;
    /// it does not construct a second stream around that object's descriptor.
    pub fn from_stream(stream: &FileStream) -> Result<Self, Error> {
        Ok(Self { output: Output::new()?, stream: stream.clone() })
    }
    /// # Safety
    /// `descriptor` must be null or a live shared FileDescriptor borrowed during construction.
    pub unsafe fn new(descriptor: *const c_void) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        // Java constructor argument evaluation acquires FileOutputStream before ProtoOutput.
        let stream = FileStream::borrowed_descriptor(descriptor)?;
        Ok(Self { output: Output::new()?, stream })
    }
    /// The same in-memory encoder used by ProtoStreamUtils.
    pub fn output(&mut self) -> &mut Output { &mut self.output }
    /// Compact and write once. FileOutputStream.flush is a no-op, NOT fsync.
    pub fn flush(self) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let bytes = self.output.bytes()?;
        if let Err(error) = self.stream.write(&bytes) {
            if error.is_io() { return Err(Box::new(FlushError(error))); }
            return Err(error.into());
        }
        Ok(())
    }
}
#[cfg(target_os = "android")]
use native_core_oj::native_file_output_stream::Error as FileFailure;
#[cfg(not(target_os = "android"))]
use native_file_output_stream_client::Error as FileFailure;
/// Original RuntimeException wrapper with the owned IOException cause.
#[derive(Debug)]
pub struct FlushError(pub FileFailure);
impl std::fmt::Display for FlushError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Error flushing proto to stream")
    }
}
impl std::error::Error for FlushError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.0) }
}

#[cfg(test)]
mod input;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_persisted_wire_defaults_signed_values_and_repeated_empty() {
        // ProtoOutputStream.java writeInt32Impl/writeInt64Impl/writeStringImpl and
        // endObjectImpl: these differ from the pre-existing C++ public write policy.
        let mut out = Output::new().unwrap();
        out.int32(1, 0).unwrap();
        out.int64(2, 0).unwrap();
        out.string(3, "").unwrap();
        assert_eq!(out.bytes().unwrap(), []);
        let mut out = Output::new().unwrap();
        out.int32(1, -1).unwrap();
        out.int64(2, i64::MIN).unwrap();
        out.string(3, "a\0é").unwrap();
        assert_eq!(
            out.bytes().unwrap(),
            [
                0x08, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x01, 0x10, 0x80, 0x80,
                0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x01, 0x1a, 0x04, b'a', 0, 0xc3, 0xa9,
            ]
        );
        let mut out = Output::new().unwrap();
        out.repeated(1, |out| out.int32(1, 0)).unwrap();
        out.repeated(1, |out| out.repeated(3, |_| Ok(()))).unwrap();
        assert_eq!(out.bytes().unwrap(), [0x0a, 0, 0x0a, 2, 0x1a, 0]);

        // Cross original EncodedBuffer pages, without a single-page copy assumption.
        let value = "x".repeat(16384);
        let mut out = Output::new().unwrap();
        out.string(1, &value).unwrap();
        let data = out.bytes().unwrap();
        assert_eq!(&data[..4], &[0x0a, 0x80, 0x80, 1]);
        assert_eq!(&data[4..], value.as_bytes());

        // Original ProtoInputStreamIncompleteValueTest: malformed data is an unchecked
        // ProtoParseException, not an IOException/empty successful record.
        let mut input = input::Input::from_stream_bytes(&[0x08, 0xff]).unwrap();
        assert_eq!(input.next_field().unwrap(), 1);
        assert!(matches!(input.read_int(1), Err(input::Error::Parse(_))));
        let mut input = input::Input::from_stream_bytes(&[0x11, 1, 0, 0, 0, 0, 0, 0]).unwrap();
        assert_eq!(input.next_field().unwrap(), 2);
        assert!(matches!(input.current_field_to_string(), Err(input::Error::Parse(_))));
        let mut input = input::Input::from_stream_bytes(&[0x2a, 5, 0, 1, 2, 3]).unwrap();
        assert_eq!(input.next_field().unwrap(), 5);
        assert!(matches!(input.current_field_to_string(), Err(input::Error::Parse(_))));

        // Original nextField/start/end, packed int and ProtoUtils diagnostic consumption.
        let mut input = input::Input::from_stream_bytes(&[0x12, 2, 0x08, 9]).unwrap();
        assert_eq!(input.next_field().unwrap(), 2);
        assert_eq!(input.field_number(), 2);
        let token = input.start(2).unwrap();
        assert_eq!(input.next_field().unwrap(), 1);
        assert_eq!(input.read_int(1).unwrap(), 9);
        assert_eq!(input.next_field().unwrap(), -1);
        input.end(token).unwrap();
        assert_eq!(input.next_field().unwrap(), -1);
        let mut input = input::Input::from_stream_bytes(&[0x0a, 2, 1, 2]).unwrap();
        assert_eq!(input.next_field().unwrap(), 1);
        assert_eq!(input.read_int(1).unwrap(), 1);
        assert_eq!(input.next_field().unwrap(), 1);
        assert_eq!(input.read_int(1).unwrap(), 2);
        assert_eq!(input.next_field().unwrap(), -1);
        let mut input = input::Input::from_stream_bytes(&[0x0d, 7, 0, 0, 0, 0x10, 9]).unwrap();
        assert_eq!(input.next_field().unwrap(), 1);
        assert!(input.read_int(1).unwrap_err().is_wire_mismatch());
        assert_eq!(input.current_field_to_string().unwrap(),
            "Offset : 0x1\nField Number : 0x1\nWire Type : fixed32\nField Value : 0x7");
        assert_eq!(input.next_field().unwrap(), 2);
        assert_eq!(input.read_long(2).unwrap(), 9);
        let mut input = input::Input::from_stream_bytes(&data).unwrap();
        assert_eq!(input.next_field().unwrap(), 1);
        assert!(input.current_field_to_string().unwrap().starts_with(
            "Offset : 0x1\nField Number : 0x1\nWire Type : length delimited\nField Bytes : [120, 120"));
        assert_eq!(input.next_field().unwrap(), -1);

        // ProtoOutputStream(FileDescriptor) borrows identity: flush writes, does not fsync or
        // close the caller's descriptor. IOException is wrapped with its original cause.
        use std::io::{Read, Write};
        use std::os::unix::{io::AsRawFd, net::UnixStream};
        let (mut writer, mut reader) = UnixStream::pair().unwrap();
        let descriptor = unsafe { native_file_descriptor_abi::native_file_descriptor_create(writer.as_raw_fd()) };
        let mut output = unsafe { FileOutput::new(descriptor) }.unwrap();
        unsafe { native_file_descriptor_abi::native_file_descriptor_release_reference(descriptor); }
        output.output().int32(1, 42).unwrap();
        output.flush().unwrap();
        writer.write_all(&[0x55]).unwrap();
        let mut actual = [0; 3];
        reader.read_exact(&mut actual).unwrap();
        assert_eq!(actual, [0x08, 42, 0x55]);
        let invalid = unsafe { native_file_descriptor_abi::native_file_descriptor_create(-1) };
        let mut output = unsafe { FileOutput::new(invalid) }.unwrap();
        unsafe { native_file_descriptor_abi::native_file_descriptor_release_reference(invalid); }
        output.output().int32(1, 42).unwrap();
        let error = output.flush().unwrap_err();
        assert!(error.downcast_ref::<FlushError>().unwrap().0.is_io());
    }

    #[test]
    fn configuration_float_uint32_and_single_message_wire() {
        // ProtoOutputStream.java writeFloatImpl/writeUInt32Impl/endObjectImpl(single):
        // signed zero and an empty single message disappear; NaN is canonicalized;
        // a negative Java int passed to uint32 is a five-byte varint, not ten.
        let mut out = Output::new().unwrap();
        out.float32(1, -0.0).unwrap();
        out.float32(1, f32::from_bits(0x7fa0_1234)).unwrap();
        out.uint32(2, -1).unwrap();
        out.message(3, |_| Ok(())).unwrap();
        out.message(4, |out| out.uint32(1, -1)).unwrap();
        assert_eq!(out.bytes().unwrap(), [
            0x0d, 0, 0, 0xc0, 0x7f,
            0x10, 0xff, 0xff, 0xff, 0xff, 0x0f,
            0x22, 6, 0x08, 0xff, 0xff, 0xff, 0xff, 0x0f,
        ]);

        let mut input = input::Input::from_stream_bytes(&[0x0d, 0, 0, 0x80, 0x3f]).unwrap();
        assert_eq!(input.next_field().unwrap(), 1);
        assert_eq!(input.read_float(1).unwrap(), 1.0);
    }
}
