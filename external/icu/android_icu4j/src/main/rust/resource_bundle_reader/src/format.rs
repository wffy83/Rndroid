// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUResourceBundleReader's ResB layout and selected immutable resource values.
use native_direct_buffer_abi as buffer;
use native_icu_binary_format::mapped::MappedBytes;
use std::{collections::TryReserveError, ffi::c_void};

// ICUResourceBundle's internal tags (distinct from public UResourceBundle.TABLE = 2).
const TABLE32: u32 = 4;
const TABLE16: u32 = 5;
const ARRAY16: u32 = 9;

#[derive(Debug)]
pub enum Error {
    Header(String),
    Buffer(i32),
    Invalid(&'static str),
    Allocation(TryReserveError),
}
impl From<native_icu_binary_format::Error> for Error {
    fn from(value: native_icu_binary_format::Error) -> Self { match value {
        native_icu_binary_format::Error::Header(text) => Self::Header(text),
        native_icu_binary_format::Error::Bounds => Self::Buffer(2),
        native_icu_binary_format::Error::Buffer(code) => Self::Buffer(code),
    } }
}
pub fn reserve<T>(value: &mut Vec<T>, count: usize) -> Result<(), Error> {
    value.try_reserve_exact(count).map_err(Error::Allocation)
}
pub fn check(code: i32) -> Result<(), Error> {
    if code == 0 { Ok(()) } else { Err(Error::Buffer(code)) }
}
pub unsafe fn state(bytes: *const c_void) -> buffer::State {
    let mut value = std::mem::MaybeUninit::uninit();
    buffer::native_direct_buffer_state(bytes, value.as_mut_ptr()); value.assume_init()
}
pub unsafe fn header(input: *const c_void) -> Result<u32, Error> {
    let bytes = MappedBytes::borrow(input);
    let header = native_icu_binary_format::read_header(&bytes, *b"ResB", |v|
        (v[0] == 1 && v[1] >= 1) || (2..=3).contains(&v[0]))?;
    Ok(header.data_version)
}
pub struct Layout {
    pub bytes: *const c_void,
    pub root: i32,
    pub version: u32,
    pub keys: Vec<u8>,
    pub local_key_limit: i32,
    pub units_start: i32,
    pub units_length: i32,
    pub pool_limit: i32,
    pub pool_limit16: i32,
    pub flags: i32,
    pub checksum: i32,
    big: bool,
}
impl Layout {
    pub unsafe fn parse(bytes: *const c_void, version: u32, major: u8) -> Result<Self, Error> {
        let mut layout = Self { bytes, root: 0, version, keys: Vec::new(), local_key_limit: 0,
            units_start: -1, units_length: 1, pool_limit: 0, pool_limit16: 0, flags: 0,
            checksum: 0, big: state(bytes).big_endian };
        layout.root = layout.int(0)?;
        let indexes0 = layout.index(0)?;
        let count = indexes0 & 255;
        if count <= 4 { return Err(Error::Invalid("not enough indexes")); }
        let data_length = state(bytes).limit;
        if data_length < (1 + count).wrapping_shl(2)
            || data_length < layout.index(3)?.wrapping_shl(2) {
            return Err(Error::Invalid("not enough bytes"));
        }
        if major >= 3 { layout.pool_limit = ((indexes0 as u32) >> 8) as i32; }
        if count > 5 {
            layout.flags = layout.index(5)?;
            layout.pool_limit |= (layout.flags & 0xf000) << 12;
            layout.pool_limit16 = ((layout.flags as u32) >> 16) as i32;
        }
        let keys_bottom = 1 + count;
        let keys_top = layout.index(1)?;
        if keys_top > keys_bottom {
            let (start, length) = if layout.flags & 2 != 0 {
                (keys_bottom.wrapping_shl(2), (keys_top - keys_bottom).wrapping_shl(2))
            } else {
                layout.local_key_limit = keys_top.wrapping_shl(2);
                (0, layout.local_key_limit)
            };
            if length < 0 { return Err(Error::Invalid("negative key array length")); }
            reserve(&mut layout.keys, length as usize)?;
            layout.keys.resize(length as usize, 0);
            if start != 0 { check(buffer::native_direct_buffer_position(bytes, start))?; }
            check(buffer::native_direct_buffer_read(bytes, start, layout.keys.as_mut_ptr(), length))?;
            check(buffer::native_direct_buffer_position(bytes, start.wrapping_add(length)))?;
        }
        if count > 6 {
            let top = layout.index(6)?;
            if top > keys_top {
                let start = keys_top.wrapping_shl(2);
                check(buffer::native_direct_buffer_position(bytes, start))?;
                let length = (top - keys_top).wrapping_mul(2);
                if length < 0 || length > (state(bytes).limit - start) / 2 { return Err(Error::Buffer(4)); }
                layout.units_start = start;
                layout.units_length = length;
            }
        }
        if count > 7 { layout.checksum = layout.index(7)?; }
        check(buffer::native_direct_buffer_position(bytes, 0))?;
        Ok(layout)
    }
    fn index(&self, index: i32) -> Result<i32, Error> { self.int((index + 1).wrapping_shl(2)) }
    pub fn int(&self, offset: i32) -> Result<i32, Error> {
        let mut bytes = [0; 4];
        unsafe { check(buffer::native_direct_buffer_read(self.bytes, offset, bytes.as_mut_ptr(), 4))?; }
        Ok(if self.big { i32::from_be_bytes(bytes) } else { i32::from_le_bytes(bytes) })
    }
    fn char(&self, offset: i32) -> Result<u16, Error> {
        let mut bytes = [0; 2];
        unsafe { check(buffer::native_direct_buffer_read(self.bytes, offset, bytes.as_mut_ptr(), 2))?; }
        Ok(if self.big { u16::from_be_bytes(bytes) } else { u16::from_le_bytes(bytes) })
    }
    pub fn unit(&self, offset: i32) -> Result<u16, Error> {
        if offset < 0 || offset >= self.units_length { return Err(Error::Buffer(2)); }
        if self.units_start < 0 { return Ok(0); } // Original EMPTY_16_BIT_UNITS (one NUL).
        self.char(self.units_start.wrapping_add(offset.wrapping_mul(2)))
    }
    pub fn string32(&self, resource: i32) -> Result<Vec<u16>, Error> {
        let offset = (resource & 0x0fffffff).wrapping_shl(2);
        let length = self.int(offset)?;
        if length < 0 { return Err(Error::Invalid("negative string length")); }
        let mut value = Vec::new(); reserve(&mut value, length as usize)?;
        for i in 0..length { value.push(self.char(offset.wrapping_add(4).wrapping_add(i.wrapping_mul(2)))?); }
        Ok(value)
    }
    pub fn string_v2(&self, resource: i32) -> Result<Vec<u16>, Error> {
        let mut offset = resource & 0x0fffffff;
        let first = self.unit(offset)?;
        let mut value = Vec::new();
        if first & 0xfc00 != 0xdc00 {
            let mut next = first;
            while next != 0 {
                reserve(&mut value, 1)?; value.push(next);
                offset = offset.wrapping_add(1); next = self.unit(offset)?;
            }
        } else {
            let length = if first < 0xdfef { offset += 1; (first & 0x3ff) as i32 }
            else if first < 0xdfff {
                let length = (((first - 0xdfef) as i32) << 16) | self.unit(offset + 1)? as i32;
                offset += 2; length
            } else {
                let length = ((self.unit(offset + 1)? as i32) << 16) | self.unit(offset + 2)? as i32;
                offset += 3; length
            };
            if length < 0 { return Err(Error::Invalid("negative string length")); }
            reserve(&mut value, length as usize)?;
            for i in 0..length { value.push(self.unit(offset.wrapping_add(i))?); }
        }
        Ok(value)
    }
    pub fn vector(&self, resource: i32) -> Result<Vec<i32>, Error> {
        let offset = resource & 0x0fffffff;
        if offset == 0 { return Ok(Vec::new()); }
        let offset = offset.wrapping_shl(2);
        let length = self.int(offset)?;
        if length < 0 { return Err(Error::Invalid("negative vector length")); }
        let mut value = Vec::new(); reserve(&mut value, length as usize)?;
        for i in 0..length { value.push(self.int(offset.wrapping_add(4).wrapping_add(i.wrapping_mul(4)))?); }
        Ok(value)
    }
    pub fn binary(&self, resource: i32) -> Result<Vec<u8>, Error> {
        let offset = resource & 0x0fffffff;
        if offset == 0 { return Ok(Vec::new()); }
        let offset = offset.wrapping_shl(2);
        let length = self.int(offset)?;
        if length < 0 { return Err(Error::Invalid("negative binary length")); }
        let mut value = Vec::new(); reserve(&mut value, length as usize)?; value.resize(length as usize, 0);
        unsafe { check(buffer::native_direct_buffer_read(self.bytes, offset.wrapping_add(4), value.as_mut_ptr(), length))?; }
        Ok(value)
    }
    pub fn container(&self, resource: i32) -> Result<Container, Error> {
        let kind = (resource as u32) >> 28;
        let offset = resource & 0x0fffffff;
        let mut result = Container { size: 0, items: 0, keys: Vec::new(), keys32: kind == TABLE32,
            items16: kind == TABLE16 || kind == ARRAY16 };
        if offset == 0 { return Ok(result); }
        let byte_offset = offset.wrapping_shl(2);
        result.size = match kind {
            2 => self.char(byte_offset)? as i32,
            TABLE16 | ARRAY16 => self.unit(offset)? as i32,
            TABLE32 | 8 => self.int(byte_offset)?,
            _ => return Err(Error::Invalid("not a container")),
        };
        if matches!(kind, 2 | 4 | 5) {
            // getTable32KeyOffsets returns empty for a non-positive declared length.
            if result.size < 0 { result.size = 0; }
            reserve(&mut result.keys, result.size as usize)?;
            for i in 0..result.size { result.keys.push(match kind {
                2 => self.char(byte_offset.wrapping_add(2).wrapping_add(i.wrapping_mul(2)))? as i32,
                TABLE16 => self.unit(offset + 1 + i)? as i32,
                _ => self.int(byte_offset.wrapping_add(4).wrapping_add(i.wrapping_mul(4)))?,
            }); }
        }
        result.items = match kind {
            2 => byte_offset.wrapping_add(2 * ((result.size + 2) & !1)),
            TABLE16 => offset + 1 + result.size,
            TABLE32 => byte_offset.wrapping_add(4i32.wrapping_mul(1 + result.size)),
            8 => byte_offset.wrapping_add(4),
            _ => offset + 1,
        };
        Ok(result)
    }
}
pub struct Container {
    pub size: i32,
    pub items: i32,
    pub keys: Vec<i32>,
    pub keys32: bool,
    pub items16: bool,
}
impl Container {
    pub fn item(&self, layout: &Layout, index: i32) -> Result<i32, Error> {
        if index < 0 || index >= self.size { return Ok(-1); }
        if !self.items16 { return layout.int(self.items.wrapping_add(index.wrapping_mul(4))); }
        let mut value = layout.unit(self.items.wrapping_add(index))? as i32;
        if value >= layout.pool_limit16 {
            value = value.wrapping_sub(layout.pool_limit16).wrapping_add(layout.pool_limit);
        }
        Ok((6 << 28) | value)
    }
}
