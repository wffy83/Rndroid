// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/libs/modules-utils/java/com/android/modules/utils/FastDataInput.java.
use super::*;

/// input / member / same original stream or borrowed stream alias / successful
/// close, release, or this Native owner's end (no implicit virtual close).
/// buffer / member / original fixed byte buffer / owner end.
/// string_refs / member / actual interned UTF-16 aliases / replacement or owner
/// end; as in AOSP, release resets the count but leaves backing slots intact.
/// codec / member / original UTF override / owner end.
pub struct FastDataInput<R, C = ModifiedUtf8> {
    input: Option<R>,
    buffer: ByteArray,
    position: usize,
    limit: usize,
    string_refs: Vec<Option<SharedString>>,
    string_ref_count: usize,
    codec: C,
}
impl<R: Input> FastDataInput<R> {
    /// Constructs the original per-stream buffer with the standard codec.
    pub fn new(input: R, buffer_size: usize) -> io::Result<Self> {
        Self::with_codec(input, buffer_size, ModifiedUtf8)
    }
    /// Original obtain operation on this stream's buffer and reference state.
    pub fn obtain(input: R) -> io::Result<Self> {
        Self::new(input, DEFAULT_BUFFER_SIZE)
    }
}
impl<R: Input, C: UtfCodec> FastDataInput<R, C> {
    /// Constructs the same original buffer with its UTF override.
    pub fn with_codec(input: R, buffer_size: usize, codec: C) -> io::Result<Self> {
        if buffer_size < 8 {
            return Err(error(Failure::IllegalArgument));
        }
        Ok(Self {
            input: Some(input),
            buffer: array(buffer_size)?,
            position: 0,
            limit: 0,
            string_refs: vec![None; 32],
            string_ref_count: 0,
            codec,
        })
    }
    /// Detaches the actual stream without invoking its close operation.
    pub fn release(&mut self) -> Option<R> {
        let input = self.input.take();
        self.position = 0;
        self.limit = 0;
        self.string_ref_count = 0;
        input
    }
    /// Original setInput operation on this stream's buffer and reference state.
    pub fn set_input(&mut self, input: R) -> io::Result<()> {
        if self.input.is_some() {
            return Err(error(Failure::IllegalState(
                "setInput() called before calling release()",
            )));
        }
        self.input = Some(input);
        self.position = 0;
        self.limit = 0;
        self.string_ref_count = 0;
        Ok(())
    }
    /// Original virtual close before release. A close failure retains the
    /// receiver, buffer positions and intern-reference count unchanged.
    pub fn close(&mut self) -> io::Result<()> {
        self.input
            .as_mut()
            .ok_or_else(|| error(Failure::NullPointer))?
            .close()?;
        self.release();
        Ok(())
    }
    fn fill(&mut self, need: usize) -> io::Result<()> {
        let remain = self.limit - self.position;
        arraycopy(
            Some(&self.buffer),
            0,
            &self.buffer,
            self.position as i32,
            remain as i32,
        )?;
        self.position = 0;
        self.limit = remain;
        while self.limit < need {
            // The same complete allocation is passed each time, with the live
            // original offset/capacity. No primitive loan spans virtual read.
            let count = self
                .input
                .as_mut()
                .ok_or_else(|| error(Failure::NullPointer))?
                .read_array(
                    Some(&self.buffer),
                    self.limit as i32,
                    self.buffer.len() - self.limit as i32,
                )?;
            if count == -1 {
                return Err(error(Failure::Eof));
            }
            self.limit += count as usize;
        }
        Ok(())
    }
    /// Original readFully(byte[]) evaluates length before its ranged overload.
    pub fn read_fully(&mut self, output: &ByteArray) -> io::Result<()> {
        self.read_fully_range(Some(output), 0, output.len())
    }
    /// Original readFully(byte[],off,len). The small-buffer fill precedes
    /// arraycopy validation; large direct calls keep the actual target alias.
    pub fn read_fully_range(
        &mut self,
        output: Option<&ByteArray>,
        mut offset: i32,
        mut length: i32,
    ) -> io::Result<()> {
        if self.buffer.len() >= length {
            if length >= 0 && self.limit - self.position < length as usize {
                self.fill(length as usize)?;
            }
            arraycopy(output, offset, &self.buffer, self.position as i32, length)?;
            self.position += length as usize;
        } else {
            let remain = (self.limit - self.position) as i32;
            arraycopy(output, offset, &self.buffer, self.position as i32, remain)?;
            self.position += remain as usize;
            offset = offset.wrapping_add(remain);
            length = length.wrapping_sub(remain);
            while length > 0 {
                let count = self
                    .input
                    .as_mut()
                    .ok_or_else(|| error(Failure::NullPointer))?
                    .read_array(output, offset, length)?;
                if count == -1 {
                    return Err(error(Failure::Eof));
                }
                offset = offset.wrapping_add(count);
                length = length.wrapping_sub(count);
            }
        }
        Ok(())
    }
    /// Original readUtf operation on this stream's buffer and reference state.
    pub fn read_utf(&mut self) -> io::Result<SharedString> {
        let length = self.read_unsigned_short()? as usize;
        if self.buffer.len() as usize > length {
            if self.limit - self.position < length {
                self.fill(length)?;
            }
            let value = self
                .buffer
                .with_bytes_mut(|bytes| self.codec.decode(&mut bytes[self.position..], length))?;
            // Decode failure must not consume the small-buffer payload.
            self.position += length;
            Ok(value)
        } else {
            let temporary = array(length + 1)?;
            self.read_fully_range(Some(&temporary), 0, length as i32)?;
            temporary.with_bytes_mut(|bytes| self.codec.decode(bytes, length))
        }
    }
    /// Returns the same backing Arc for a reference. AOSP's uninitialized in-range
    /// string slot is null; an out-of-bounds wire index remains a bounds error.
    pub fn read_interned_utf(&mut self) -> io::Result<Option<SharedString>> {
        let reference = self.read_unsigned_short()? as usize;
        if reference != MAX_UNSIGNED_SHORT {
            return self
                .string_refs
                .get(reference)
                .cloned()
                .ok_or_else(|| error(Failure::Bounds));
        }
        let value = self.read_utf()?;
        if self.string_ref_count < MAX_UNSIGNED_SHORT {
            if self.string_ref_count == self.string_refs.len() {
                let length = self.string_ref_count + (self.string_ref_count >> 1);
                self.string_refs
                    .try_reserve_exact(length - self.string_refs.len())
                    .map_err(|_| error(Failure::OutOfMemory))?;
                self.string_refs.resize(length, None);
            }
            self.string_refs[self.string_ref_count] = Some(value.clone());
            self.string_ref_count += 1;
        }
        Ok(Some(value))
    }
    /// Original peekByte operation on this stream's buffer and reference state.
    pub fn peek_byte(&mut self) -> io::Result<i8> {
        if self.limit - self.position < 1 {
            self.fill(1)?;
        }
        Ok(self
            .buffer
            .get(self.position as i32)
            .map_err(|_| error(Failure::Bounds))? as i8)
    }
    /// Original readByte operation on this stream's buffer and reference state.
    pub fn read_byte(&mut self) -> io::Result<i8> {
        let value = self.peek_byte()?;
        self.position += 1;
        Ok(value)
    }
    /// Original readUnsignedByte operation on this stream's buffer and reference state.
    pub fn read_unsigned_byte(&mut self) -> io::Result<u8> {
        self.read_byte().map(|value| value as u8)
    }
    /// Original readBoolean operation on this stream's buffer and reference state.
    pub fn read_boolean(&mut self) -> io::Result<bool> {
        self.read_byte().map(|value| value != 0)
    }
    fn scalar<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        if self.limit - self.position < N {
            self.fill(N)?;
        }
        let mut value = [0; N];
        self.buffer
            .with_bytes(|bytes| value.copy_from_slice(&bytes[self.position..self.position + N]));
        self.position += N;
        Ok(value)
    }
    /// Original readShort operation on this stream's buffer and reference state.
    pub fn read_short(&mut self) -> io::Result<i16> {
        self.scalar().map(i16::from_be_bytes)
    }
    /// Original readUnsignedShort operation on this stream's buffer and reference state.
    pub fn read_unsigned_short(&mut self) -> io::Result<u16> {
        self.scalar().map(u16::from_be_bytes)
    }
    /// Original readChar operation on this stream's buffer and reference state.
    pub fn read_char(&mut self) -> io::Result<u16> {
        self.read_unsigned_short()
    }
    /// Original readInt operation on this stream's buffer and reference state.
    pub fn read_int(&mut self) -> io::Result<i32> {
        self.scalar().map(i32::from_be_bytes)
    }
    /// Original readLong operation on this stream's buffer and reference state.
    pub fn read_long(&mut self) -> io::Result<i64> {
        self.scalar().map(i64::from_be_bytes)
    }
    /// Original readFloat operation on this stream's buffer and reference state.
    pub fn read_float(&mut self) -> io::Result<f32> {
        self.read_int().map(|value| f32::from_bits(value as u32))
    }
    /// Original readDouble operation on this stream's buffer and reference state.
    pub fn read_double(&mut self) -> io::Result<f64> {
        self.read_long().map(|value| f64::from_bits(value as u64))
    }
    /// Original skipBytes operation on this stream's buffer and reference state.
    pub fn skip_bytes(&mut self, _count: i32) -> io::Result<i32> {
        Err(error(Failure::Unsupported))
    }
    /// Original readLine operation on this stream's buffer and reference state.
    pub fn read_line(&mut self) -> io::Result<SharedString> {
        Err(error(Failure::Unsupported))
    }
}

pub(in crate::native_fast_data) fn checked_range(
    capacity: usize,
    offset: i32,
    length: i32,
) -> io::Result<std::ops::Range<usize>> {
    if offset < 0
        || length < 0
        || offset as usize > capacity
        || length as usize > capacity - offset as usize
    {
        return Err(error(Failure::Bounds));
    }
    Ok(offset as usize..offset as usize + length as usize)
}
