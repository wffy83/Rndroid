// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! EventLog.Event: native record storage and all original byte-buffer operations.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use crate::native_event_log::error::{Error, Failure, Fault};
use crate::native_byte_array_storage::ByteArray;
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex};

/// Actual event payload. The Java instanceof/boxed Object representation is replaced by
/// these finite Native values; arbitrary foreign objects cannot masquerade as event values.
#[derive(Clone, Debug)]
pub enum Value {
    /// Signed event int.
    Int32(i32),
    /// Signed event long.
    Int64(i64),
    /// Raw event float; equality follows Float.equals, including NaNs and signed zero.
    Float32(f32),
    /// Immutable UTF-16 data produced by the canonical Core decoder.
    String(Arc<Vec<u16>>),
    /// Original nullable recursive list entries (null encodes zero bytes).
    List(Vec<Option<Value>>),
}
impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Int32(a),Self::Int32(b)) => a==b,
            (Self::Int64(a),Self::Int64(b)) => a==b,
            (Self::Float32(a),Self::Float32(b)) => (a.is_nan() && b.is_nan()) || a.to_bits()==b.to_bits(),
            (Self::String(a),Self::String(b)) => a==b,
            (Self::List(a),Self::List(b)) => a==b,
            _ => false,
        }
    }
}
struct State {
    limit: i32,
    position: i32,
    last_error: Option<Arc<Failure>>,
}
/// One original Event. ByteArray clones retain the actual fixed mutable input array;
/// getBytes alone copies it. Independent Event projections retain independent cursor/error
/// fields, just as distinct ByteBuffers wrapping the same byte[] do.
/// Holding table:
/// - bytes / shared owning / original mutable record data / last array or Event holder.
/// - state.last_error / owned / same caught Native failure and capture / clear, replace or Event drop.
/// - gate / this owner / original getData serialization and synchronous WTF reentry / Event drop.
/// No field/array loan spans codec/error construction, output or a handler callback.
pub struct Event {
    bytes: ByteArray,
    state: Mutex<State>,
    gate: ReentrantMutex<()>,
}
enum OpError { Fault(Fault), Fatal(Error) }
impl From<Fault> for OpError { fn from(value: Fault) -> Self { Self::Fault(value) } }
impl From<Error> for OpError { fn from(value: Error) -> Self { Self::Fatal(value) } }

impl Event {
    /// Original Event(byte[]) / fromBytes: retain the same nonnull array, never a snapshot.
    pub fn from_bytes(bytes: Option<ByteArray>) -> Result<Self, Error> {
        let bytes = bytes.ok_or_else(|| Error::fault(Fault::Null))?;
        let limit = bytes.len();
        Ok(Self { bytes, state: Mutex::new(State { limit, position: 0, last_error: None }),
            gate: ReentrantMutex::new(()) })
    }
    fn absolute<const N: usize>(&self, index: i32) -> Result<[u8;N], Fault> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if index < 0 || index > state.limit - N as i32 {
            return Err(Fault::Bounds { index, count: N as i32, limit: state.limit });
        }
        Ok(self.bytes.with_bytes(|bytes| bytes[index as usize..index as usize+N]
            .try_into().expect("checked original absolute range")))
    }
    fn relative<const N: usize>(&self) -> Result<[u8;N], Fault> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if N as i32 > state.limit - state.position { return Err(Fault::Underflow); }
        let start = state.position as usize;
        let bytes = self.bytes.with_bytes(|bytes| bytes[start..start+N].try_into()
            .expect("checked original relative range"));
        state.position += N as i32;
        Ok(bytes)
    }
    fn header_size(&self) -> Result<i32, Fault> {
        let size = i16::from_ne_bytes(self.absolute::<2>(2)?) as i32;
        Ok(if size == 0 { 20 } else { size })
    }
    fn set_limit(&self, limit: i32) -> Result<(), Fault> {
        if limit < 0 || limit > self.bytes.len() {
            return Err(Fault::Limit { value: limit, capacity: self.bytes.len() });
        }
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.limit = limit;
        if state.position > limit { state.position = limit; }
        Ok(())
    }
    fn set_position(&self, position: i32) -> Result<(), Fault> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if position < 0 || position > state.limit {
            return Err(Fault::Position { value: position, limit: state.limit });
        }
        state.position = position;
        Ok(())
    }
    /// Original absolute process-id read, using this buffer's current limit.
    pub fn process_id(&self) -> Result<i32, Error> {
        self.absolute::<4>(4).map(i32::from_ne_bytes).map_err(Error::fault)
    }
    /// Original UID read: only a field outside the current buffer limit yields -1.
    pub fn uid(&self) -> i32 {
        self.absolute::<4>(24).map(i32::from_ne_bytes).unwrap_or(-1)
    }
    /// Original absolute thread-id read.
    pub fn thread_id(&self) -> Result<i32, Error> {
        self.absolute::<4>(8).map(i32::from_ne_bytes).map_err(Error::fault)
    }
    /// Original signed seconds/nanos arithmetic, including Java long wrapping.
    pub fn time_nanos(&self) -> Result<i64, Error> {
        let seconds = i32::from_ne_bytes(self.absolute::<4>(12).map_err(Error::fault)?);
        let nanos = i32::from_ne_bytes(self.absolute::<4>(16).map_err(Error::fault)?);
        Ok(i64::from(seconds).wrapping_mul(1_000_000_000).wrapping_add(i64::from(nanos)))
    }
    /// Original absolute tag at the native/v1 header boundary.
    pub fn tag(&self) -> Result<i32, Error> {
        let offset = self.header_size().map_err(Error::fault)?;
        self.absolute::<4>(offset).map(i32::from_ne_bytes).map_err(Error::fault)
    }
    fn begin_data(&self) -> Result<bool, Fault> {
        let offset = self.header_size()?;
        let length = i16::from_ne_bytes(self.absolute::<2>(0)?) as i32;
        let limit = offset.wrapping_add(length);
        self.set_limit(limit)?;
        let position = offset.wrapping_add(4);
        if position >= limit { return Ok(false); }
        self.set_position(position)?;
        Ok(true)
    }
    /// Original synchronized decode. Only illegal-payload/underflow facts enter WTF;
    /// codec/OOM/getTag/printing/handler failures escape without publishing lastError.
    pub fn get_data(&self) -> Result<Option<Value>, Error> {
        let _gate = self.gate.lock();
        let result = match self.begin_data() {
            Ok(false) => return Ok(None), Ok(true) => self.decode(),
            Err(fault) => Err(OpError::Fault(fault)),
        };
        match result {
            Ok(value) => Ok(Some(value)),
            Err(OpError::Fatal(error)) => Err(error),
            Err(OpError::Fault(fault)) if fault.caught_by_get_data() => {
                let failure = Failure::capture(fault)?;
                // getTag is evaluated before Log.wtf, even for a malformed header.
                let tag = self.tag()?;
                let prefix = if matches!(fault, Fault::Underflow) {
                    "Truncated entry payload" } else { "Illegal entry payload" };
                crate::native_log_wtf::wtf_native(crate::native_log_wtf::MAIN, "EventLog",
                    &format!("{prefix}: tag={tag}"), failure.diagnostic()?)
                    .map_err(Error::Printing)?;
                let retired = self.state.lock().unwrap_or_else(|e| e.into_inner())
                    .last_error.replace(failure);
                drop(retired);
                Ok(None)
            }
            Err(OpError::Fault(fault)) => Err(Error::fault(fault)),
        }
    }

    fn decode(&self) -> Result<Value, OpError> {
        let kind = self.relative::<1>()?[0] as i8;
        Ok(match kind {
            0 => Value::Int32(i32::from_ne_bytes(self.relative::<4>()?)),
            1 => Value::Int64(i64::from_ne_bytes(self.relative::<8>()?)),
            4 => Value::Float32(f32::from_bits(u32::from_ne_bytes(self.relative::<4>()?))),
            2 => {
                let length = i32::from_ne_bytes(self.relative::<4>()?);
                let start = self.state.lock().unwrap_or_else(|e| e.into_inner()).position;
                self.set_position(start.wrapping_add(length))?;
                // String's original array range check follows the committed position.
                if length < 0 || start > self.bytes.len() - length {
                    return Err(Fault::Bounds { index: start, count: length, limit: self.bytes.len() }.into());
                }
                let bytes = self.bytes.with_bytes(|bytes| {
                    let mut copy = Vec::new();
                    copy.try_reserve_exact(length as usize).map_err(|_| Error::Allocation)?;
                    copy.extend_from_slice(&bytes[start as usize..(start+length) as usize]);
                    Ok::<_,Error>(copy)
                })?;
                // The temporary byte loan has ended before Core can allocate/construct a
                // failure. This is the String constructor's input value, not Event storage.
                let units = native_core_libart::native_string_factory_owner::from_utf8_bytes(Some(&bytes))
                    .map_err(Error::Core)?;
                Value::String(Arc::new(units))
            }
            3 => {
                let length = usize::from(self.relative::<1>()?[0]);
                let mut values = Vec::new();
                values.try_reserve_exact(length).map_err(|_| Error::Allocation)?;
                for _ in 0..length { values.push(Some(self.decode()?)); }
                Value::List(values)
            }
            value => return Err(Fault::UnknownType(value).into()),
        })
    }
    /// Copies metadata/tag and replaces only the encoded payload; the old record is unchanged.
    pub fn with_new_data(&self, value: Option<&Value>) -> Result<Self, Error> {
        let payload = encode(value)?;
        if payload.len() > 65535 - 4 { return Err(Error::fault(Fault::PayloadTooLong)); }
        let header = self.header_size().map_err(Error::fault)?;
        let size = header.wrapping_add(4).wrapping_add(payload.len() as i32);
        let bytes = ByteArray::new(size).map_err(Error::array)?;
        bytes.copy_from(0, Some(&self.bytes), 0, header.wrapping_add(4))
            .map_err(|fault| Error::fault(Fault::Copy(fault)))?;
        let count = payload.len() as i32;
        let payload = ByteArray::from_vec(payload).map_err(Error::array)?;
        bytes.copy_from(header.wrapping_add(4), Some(&payload), 0, count)
            .map_err(|fault| Error::fault(Fault::Copy(fault)))?;
        let result = Self::from_bytes(Some(bytes))?;
        // Original absolute putShort validates the new buffer after construction.
        if result.bytes.len()<2 {return Err(Error::fault(Fault::Bounds{index:0,count:2,limit:result.bytes.len()}));}
        result.bytes.with_bytes_mut(|bytes| bytes[..2].copy_from_slice(&((count+4) as i16).to_ne_bytes()));
        Ok(result)
    }
    /// Original defensive byte-array copy, independent of current cursor/limit.
    pub fn get_bytes(&self) -> Result<Vec<u8>, Error> { self.bytes.to_vec().map_err(Error::array) }
    /// Same last caught diagnostic, not a newly constructed error or copied stack.
    pub fn last_error(&self) -> Option<Arc<Failure>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).last_error.clone()
    }
    /// Clears only lastError; record bytes and buffer state are retained.
    pub fn clear_error(&self) {
        let retired = self.state.lock().unwrap_or_else(|e| e.into_inner()).last_error.take();
        drop(retired);
    }
    /// Byte-value equality; distinct buffers wrapping the same array remain equal.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| self.bytes.content_equals(&other.bytes))
    }
    /// Original Arrays.hashCode(byte[]) over signed bytes with wrapping int arithmetic.
    pub fn hash_code(&self) -> i32 {
        self.bytes.with_bytes(|bytes| bytes.iter().fold(1i32,
            |hash, byte| hash.wrapping_mul(31).wrapping_add(i32::from(*byte as i8))))
    }
}
fn append(output: &mut Vec<u8>, bytes: &[u8]) -> Result<(), Error> {
    output.try_reserve(bytes.len()).map_err(|_| Error::Allocation)?;
    output.extend_from_slice(bytes); Ok(())
}
fn encode(value: Option<&Value>) -> Result<Vec<u8>, Error> {
    let mut output = Vec::new();
    let Some(value) = value else { return Ok(output); };
    match value {
        Value::Int32(value) => { append(&mut output,&[0])?; append(&mut output,&value.to_ne_bytes())?; }
        Value::Int64(value) => { append(&mut output,&[1])?; append(&mut output,&value.to_ne_bytes())?; }
        Value::Float32(value) => { append(&mut output,&[4])?; append(&mut output,&value.to_bits().to_ne_bytes())?; }
        Value::String(value) => {
            let bytes = native_core_oj::native_java_lang_string::get_bytes_utf8(value).map_err(Error::Core)?;
            append(&mut output,&[2])?; append(&mut output,&(bytes.len() as i32).to_ne_bytes())?;
            append(&mut output,&bytes)?;
        }
        Value::List(values) => {
            if values.len() > 255 { return Err(Error::fault(Fault::ArrayTooLong)); }
            // Encode each child before the combined list allocation, in the original order.
            let mut parts = Vec::new();
            parts.try_reserve_exact(values.len()).map_err(|_| Error::Allocation)?;
            let mut total = 0i32;
            for value in values { let bytes = encode(value.as_ref())?;
                total = total.wrapping_add(bytes.len() as i32); parts.push(bytes); }
            let capacity = total.wrapping_add(2);
            if capacity < 0 { return Err(Error::fault(Fault::NegativeArray(capacity))); }
            output.try_reserve_exact(capacity as usize).map_err(|_| Error::Allocation)?;
            if capacity<2{return Err(Error::fault(Fault::Overflow));}
            output.extend_from_slice(&[3,values.len() as u8]);
            for bytes in parts {
                if bytes.len()>capacity as usize-output.len(){return Err(Error::fault(Fault::Overflow));}
                output.extend_from_slice(&bytes);
            }
        }
    }
    Ok(output)
}
