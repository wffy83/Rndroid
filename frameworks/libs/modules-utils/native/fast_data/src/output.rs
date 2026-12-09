// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/libs/modules-utils/java/com/android/modules/utils/FastDataOutput.java.
use super::*;

/// buffer / member / original fixed pending byte storage / drain or owner end.
/// string_refs / member / same stream's UTF-16 value-to-wire reference map /
/// successful release, setOutput, or owner end.
/// codec / member / original UTF override / owner end.
/// The stream stays in its original caller when this state is embedded in the
/// BinaryXml writer; FastDataOutput below holds it for standalone consumers.
pub struct OutputBuffer<C = ModifiedUtf8> {
    buffer: ByteArray,
    position: usize,
    string_refs: HashMap<Vec<u16>, u16>,
    codec: C,
}
impl OutputBuffer {
    /// Constructs the original per-stream buffer with the standard codec.
    pub fn new(buffer_size: usize) -> io::Result<Self> {
        Self::with_codec(buffer_size, ModifiedUtf8)
    }
}
impl<C: UtfCodec> OutputBuffer<C> {
    /// Constructs the same original buffer with its UTF override.
    pub fn with_codec(buffer_size: usize, codec: C) -> io::Result<Self> {
        if buffer_size < 8 {
            return Err(error(Failure::IllegalArgument));
        }
        Ok(Self {
            buffer: array(buffer_size)?,
            position: 0,
            string_refs: HashMap::new(),
            codec,
        })
    }
    /// Native diagnostics copy requested explicitly by the existing test caller.
    pub fn pending_bytes(&self) -> Vec<u8> {
        self.buffer
            .with_bytes(|bytes| bytes[..self.position].to_vec())
    }
    /// Original release leaves binding/string refs intact on lingering data.
    pub fn release(&mut self) -> io::Result<()> {
        if self.position > 0 {
            return Err(error(Failure::IllegalState(
                "Lingering data, call flush() before releasing.",
            )));
        }
        self.string_refs.clear();
        Ok(())
    }
    fn reset(&mut self) {
        self.position = 0;
        self.string_refs.clear();
    }
    /// One original write of the same entire fixed array and pending prefix.
    pub fn drain(&mut self, output: &mut (impl Output + ?Sized)) -> io::Result<()> {
        if self.position > 0 {
            output.write_array(Some(&self.buffer), 0, self.position as i32)?;
            self.position = 0;
        }
        Ok(())
    }
    /// Original flush: drain first, then the actual receiver's virtual flush.
    pub fn flush(&mut self, output: &mut (impl Output + ?Sized)) -> io::Result<()> {
        self.drain(output)?;
        output.flush()
    }
    /// Original write(byte[]) reads length before entering the ranged overload.
    pub fn write(
        &mut self,
        output: &mut (impl Output + ?Sized),
        bytes: &ByteArray,
    ) -> io::Result<()> {
        self.write_range(output, Some(bytes), 0, bytes.len())
    }
    /// Original write(byte[],off,len): large delegation receives the caller's
    /// actual array and unchecked range after drain, just as OutputStream does.
    pub fn write_range(
        &mut self,
        output: &mut (impl Output + ?Sized),
        bytes: Option<&ByteArray>,
        offset: i32,
        length: i32,
    ) -> io::Result<()> {
        if self.buffer.len() < length {
            self.drain(output)?;
            output.write_array(bytes, offset, length)
        } else {
            if self.buffer.len() - (self.position as i32) < length {
                self.drain(output)?;
            }
            let bytes = bytes.ok_or_else(|| error(Failure::NullPointer))?;
            arraycopy(
                Some(&self.buffer),
                self.position as i32,
                bytes,
                offset,
                length,
            )?;
            self.position += length as usize;
            Ok(())
        }
    }
    fn scalar(&mut self, output: &mut (impl Output + ?Sized), value: &[u8]) -> io::Result<()> {
        if self.buffer.len() as usize - self.position < value.len() {
            self.drain(output)?;
        }
        self.buffer.with_bytes_mut(|bytes| {
            bytes[self.position..self.position + value.len()].copy_from_slice(value)
        });
        self.position += value.len();
        Ok(())
    }
    /// Original writeUtf operation on this stream's buffer and reference state.
    pub fn write_utf(
        &mut self,
        output: &mut (impl Output + ?Sized),
        value: Option<&[u16]>,
    ) -> io::Result<()> {
        let value = value.ok_or_else(|| error(Failure::NullPointer))?;
        if self.codec.is_art() {
            // The ART override may drain BEFORE discovering an overlong value.
            if self.buffer.len() as usize - self.position < 2 + value.len() {
                self.drain(output)?;
            }
            let signed = self
                .buffer
                .with_bytes_mut(|bytes| self.codec.encode(value, bytes, self.position + 2))?;
            if i64::from(signed).abs() > MAX_UNSIGNED_SHORT as i64 {
                return Err(error(Failure::EncodedStringTooLong(i64::from(signed))));
            }
            if signed >= 0 {
                self.write_short(output, signed)?;
                self.position += signed as usize;
                Ok(())
            } else {
                let length = -signed as usize;
                let temporary = array(length + 1)?;
                temporary.with_bytes_mut(|bytes| self.codec.encode(value, bytes, 0))?;
                self.write_short(output, length as i32)?;
                self.write_range(output, Some(&temporary), 0, length as i32)
            }
        } else {
            let length = self.codec.count_bytes(value);
            // FastDataOutput counts and rejects BEFORE drain/write side effects.
            if length > MAX_UNSIGNED_SHORT {
                return Err(error(Failure::EncodedStringTooLong(length as i64)));
            }
            if self.buffer.len() as usize >= 2 + length {
                if self.buffer.len() as usize - self.position < 2 + length {
                    self.drain(output)?;
                }
                self.write_short(output, length as i32)?;
                self.buffer
                    .with_bytes_mut(|bytes| self.codec.encode(value, bytes, self.position))?;
                self.position += length;
                Ok(())
            } else {
                let temporary = array(length + 1)?;
                temporary.with_bytes_mut(|bytes| self.codec.encode(value, bytes, 0))?;
                self.write_short(output, length as i32)?;
                self.write_range(output, Some(&temporary), 0, length as i32)
            }
        }
    }
    /// Original writeInternedUtf operation on this stream's buffer and reference state.
    pub fn write_interned_utf(
        &mut self,
        output: &mut (impl Output + ?Sized),
        value: Option<&[u16]>,
    ) -> io::Result<()> {
        // HashMap.get(null) misses, then AOSP commits the sentinel before writeUTF
        // dereferences the string. Keep that prefix on the null/error path.
        if let Some(reference) = value.and_then(|value| self.string_refs.get(value)).copied() {
            return self.write_short(output, reference as i32);
        }
        self.write_short(output, MAX_UNSIGNED_SHORT as i32)?;
        self.write_utf(output, value)?;
        if self.string_refs.len() < MAX_UNSIGNED_SHORT {
            self.string_refs
                .try_reserve(1)
                .map_err(|_| error(Failure::OutOfMemory))?;
            // Invariant: write_utf succeeded, so the original nullable input is present.
            if let Some(value) = value {
                let mut copy = Vec::new();
                copy.try_reserve_exact(value.len())
                    .map_err(|_| error(Failure::OutOfMemory))?;
                copy.extend_from_slice(value);
                self.string_refs.insert(copy, self.string_refs.len() as u16);
            }
        }
        Ok(())
    }
    /// Original writeBoolean operation on this stream's buffer and reference state.
    pub fn write_boolean(
        &mut self,
        output: &mut (impl Output + ?Sized),
        value: bool,
    ) -> io::Result<()> {
        self.write_byte(output, i32::from(value))
    }
    /// Original writeByte operation on this stream's buffer and reference state.
    pub fn write_byte(
        &mut self,
        output: &mut (impl Output + ?Sized),
        value: i32,
    ) -> io::Result<()> {
        self.scalar(output, &[value as u8])
    }
    /// Original writeShort operation on this stream's buffer and reference state.
    pub fn write_short(
        &mut self,
        output: &mut (impl Output + ?Sized),
        value: i32,
    ) -> io::Result<()> {
        self.scalar(output, &(value as u16).to_be_bytes())
    }
    /// Original writeChar operation on this stream's buffer and reference state.
    pub fn write_char(
        &mut self,
        output: &mut (impl Output + ?Sized),
        value: i32,
    ) -> io::Result<()> {
        self.write_short(output, value)
    }
    /// Original writeInt operation on this stream's buffer and reference state.
    pub fn write_int(&mut self, output: &mut (impl Output + ?Sized), value: i32) -> io::Result<()> {
        self.scalar(output, &value.to_be_bytes())
    }
    /// Original writeLong operation on this stream's buffer and reference state.
    pub fn write_long(
        &mut self,
        output: &mut (impl Output + ?Sized),
        value: i64,
    ) -> io::Result<()> {
        self.scalar(output, &value.to_be_bytes())
    }
    /// Original writeFloat operation on this stream's buffer and reference state.
    pub fn write_float(
        &mut self,
        output: &mut (impl Output + ?Sized),
        value: f32,
    ) -> io::Result<()> {
        self.write_int(
            output,
            if value.is_nan() {
                0x7fc00000
            } else {
                value.to_bits()
            } as i32,
        )
    }
    /// Original writeDouble operation on this stream's buffer and reference state.
    pub fn write_double(
        &mut self,
        output: &mut (impl Output + ?Sized),
        value: f64,
    ) -> io::Result<()> {
        self.write_long(
            output,
            if value.is_nan() {
                0x7ff8000000000000
            } else {
                value.to_bits()
            } as i64,
        )
    }
    /// Original writeBytes operation on this stream's buffer and reference state.
    pub fn write_bytes(&mut self, _value: Option<&[u16]>) -> io::Result<()> {
        Err(error(Failure::Unsupported))
    }
    /// Original writeChars operation on this stream's buffer and reference state.
    pub fn write_chars(&mut self, _value: Option<&[u16]>) -> io::Result<()> {
        Err(error(Failure::Unsupported))
    }
}

/// output / member / same original stream or its real borrowed alias / successful
/// close, release, or owner end; Drop never invokes virtual close/flush.
/// state / member / FastDataOutput buffer and intern map / owner end.
pub struct FastDataOutput<W, C = ModifiedUtf8> {
    output: Option<W>,
    state: OutputBuffer<C>,
}
impl<W: Output> FastDataOutput<W> {
    /// Constructs the original per-stream buffer with the standard codec.
    pub fn new(output: W, buffer_size: usize) -> io::Result<Self> {
        Self::with_codec(output, buffer_size, ModifiedUtf8)
    }
    /// Original obtain operation on this stream's buffer and reference state.
    pub fn obtain(output: W) -> io::Result<Self> {
        Self::new(output, DEFAULT_BUFFER_SIZE)
    }
}
macro_rules! scalar {
    ($name:ident, $ty:ty) => {
        /// Original scalar write to the same buffered output.
        pub fn $name(&mut self, value: $ty) -> io::Result<()> {
            self.state.$name(
                self.output
                    .as_mut()
                    .ok_or_else(|| error(Failure::NullPointer))?,
                value,
            )
        }
    };
}
impl<W: Output, C: UtfCodec> FastDataOutput<W, C> {
    /// Constructs the same original buffer with its UTF override.
    pub fn with_codec(output: W, buffer_size: usize, codec: C) -> io::Result<Self> {
        Self::with_optional_codec(Some(output), buffer_size, codec)
    }
    /// Original nullable constructor order: validate/allocate buffer before
    /// setOutput dereferences its original output argument.
    pub fn with_optional_codec(
        output: Option<W>,
        buffer_size: usize,
        codec: C,
    ) -> io::Result<Self> {
        let state = OutputBuffer::with_codec(buffer_size, codec)?;
        let output = output.ok_or_else(|| error(Failure::NullPointer))?;
        Ok(Self {
            output: Some(output),
            state,
        })
    }
    /// Original release operation on this stream's buffer and reference state.
    pub fn release(&mut self) -> io::Result<Option<W>> {
        self.state.release()?;
        Ok(self.output.take())
    }
    /// Original setOutput operation on this stream's buffer and reference state.
    pub fn set_output(&mut self, output: W) -> io::Result<()> {
        if self.output.is_some() {
            return Err(error(Failure::IllegalState(
                "setOutput() called before calling release()",
            )));
        }
        self.output = Some(output);
        self.state.reset();
        Ok(())
    }
    /// Original virtual close before release; no implicit flush occurs.
    pub fn close(&mut self) -> io::Result<()> {
        self.output
            .as_mut()
            .ok_or_else(|| error(Failure::NullPointer))?
            .close()?;
        // Lingering data fails AFTER the actual stream was closed.
        self.release()?;
        Ok(())
    }
    /// Original drain operation on this stream's buffer and reference state.
    pub fn drain(&mut self) -> io::Result<()> {
        self.state.drain(
            self.output
                .as_mut()
                .ok_or_else(|| error(Failure::NullPointer))?,
        )
    }
    /// Original flush operation on this stream's buffer and reference state.
    pub fn flush(&mut self) -> io::Result<()> {
        self.state.flush(
            self.output
                .as_mut()
                .ok_or_else(|| error(Failure::NullPointer))?,
        )
    }
    /// Original write operation on this stream's buffer and reference state.
    pub fn write(&mut self, bytes: &ByteArray) -> io::Result<()> {
        self.state.write(
            self.output
                .as_mut()
                .ok_or_else(|| error(Failure::NullPointer))?,
            bytes,
        )
    }
    /// Original write(byte[], off, len) operation.
    pub fn write_range(
        &mut self,
        bytes: Option<&ByteArray>,
        offset: i32,
        length: i32,
    ) -> io::Result<()> {
        self.state.write_range(
            self.output
                .as_mut()
                .ok_or_else(|| error(Failure::NullPointer))?,
            bytes,
            offset,
            length,
        )
    }
    scalar!(write_boolean, bool);
    scalar!(write_byte, i32);
    scalar!(write_short, i32);
    scalar!(write_char, i32);
    scalar!(write_int, i32);
    scalar!(write_long, i64);
    scalar!(write_float, f32);
    scalar!(write_double, f64);
    scalar!(write_utf, Option<&[u16]>);
    scalar!(write_interned_utf, Option<&[u16]>);
    /// Original writeBytes always throws, without accessing the stream or string.
    pub fn write_bytes(&mut self, value: Option<&[u16]>) -> io::Result<()> {
        self.state.write_bytes(value)
    }
    /// Original writeChars always throws, without accessing the stream or string.
    pub fn write_chars(&mut self, value: Option<&[u16]>) -> io::Result<()> {
        self.state.write_chars(value)
    }
}
