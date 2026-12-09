// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! libcore.io.Streams' original Reader readFully loop and finally-close boundary.
use native_handler_runtime::CallbackFailure;

/// Original Streams.readSingleByte(InputStream), passing the SAME newly
/// allocated byte[1] to the actual virtual read, without an element loan across it.
/// Any result other than -1 returns that byte, including a zero-read result.
pub fn read_single_byte(read:impl FnOnce(&crate::native_byte_array_storage::ByteArray)->Result<i32,CallbackFailure>)
    ->Result<i32,CallbackFailure>{
    let buffer=crate::native_byte_array_storage::ByteArray::new(1)
        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    let result=read(&buffer)?;
    Ok(if result!=-1{buffer.with_bytes(|bytes|i32::from(bytes[0]))}else{-1})
}

/// The original Reader virtual calls consumed by this utility. No stream state
/// or cursor resides in Streams; each actual Reader implements its own methods.
pub trait Reader {
    /// Original bulk character read, returning -1 only at end of input.
    fn read(&mut self, output: &mut [u16]) -> Result<i32, CallbackFailure>;
    /// Original explicit close, including its thrown completion.
    fn close(&mut self) -> Result<(), CallbackFailure>;
}

/// Original readFully(Reader): 1024-char reads, StringWriter content, and finally
/// close even on read/allocation failure. A finally failure replaces that outcome.
pub fn read_fully(reader: &mut impl Reader) -> Result<Vec<u16>, CallbackFailure> {
    let result = (|| {
        let mut output = Vec::new();
        let mut buffer = [0u16; 1024];
        loop {
            let count = reader.read(&mut buffer)?;
            if count == -1 { return Ok(output); }
            let length = usize::try_from(count).ok().filter(|&length| length <= buffer.len())
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            output.try_reserve(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            output.extend_from_slice(&buffer[..length]);
        }
    })();
    reader.close()?;
    result
}
