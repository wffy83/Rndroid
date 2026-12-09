// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Immutable ZoneInfoData: original TZif reader, transition lookup and UTC offset semantics.
use crate::memory_mapped_file::Bytes;

#[derive(Debug)]
pub(crate) enum ReadError {
    Io(String),
    Bounds(String),
    IllegalState(String),
}

pub(crate) struct ZoneInfoData {
    pub(crate) id: String,
    transitions: Vec<i64>,
    types: Vec<u8>,
    offsets: Vec<i32>,
    is_dsts: Vec<u8>,
    pub(crate) raw_offset: i32,
    earliest_raw_offset: i32,
}

struct Reader<'a> { bytes: Bytes<'a>, position: i32 }
impl<'a> Reader<'a> {
    fn take(&mut self, count: i32) -> Result<Bytes<'a>, ReadError> {
        let end = self.position.wrapping_add(count);
        if self.position < 0 || count < 0 {
            return Err(ReadError::Bounds(format!("Invalid read args: position={}, byteCount={}", self.position, count)));
        }
        if end < 0 || end as usize > self.bytes.len() {
            return Err(ReadError::Bounds(format!("Read outside range: position={}, byteCount={}, length={}",
                self.position, count, self.bytes.len())));
        }
        let result = self.bytes.get(self.position as usize..end as usize)
            .expect("original checked read range");
        self.position = end;
        Ok(result)
    }
    fn skip(&mut self, count: i32) { self.position = self.position.wrapping_add(count); }
    fn int(&mut self) -> Result<i32, ReadError> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().expect("four bytes")))
    }
    fn byte(&mut self) -> Result<u8, ReadError> {
        Ok(u8::from_le_bytes(self.take(1)?.try_into().expect("one byte")))
    }
    fn header(&mut self, id: &str) -> Result<(), ReadError> {
        let magic = self.int()?;
        if magic != 0x545a6966 {
            return Err(ReadError::Io(format!("Timezone id={id} has an invalid header={magic}")));
        }
        let version = self.byte()?;
        if version != b'2' && version != b'3' {
            let character = char::from_u32((version as i8 as i32 as u32) & 0xffff).unwrap();
            return Err(ReadError::Io(format!("Timezone id={id} has an invalid format version='{character}' ({})", version as i8)));
        }
        Ok(())
    }
}

impl ZoneInfoData {
    pub(crate) fn read(id: &str, bytes: Bytes<'_>, position: i32) -> Result<Self, ReadError> {
        let mut reader = Reader { bytes, position };
        reader.header(id)?;
        reader.skip(15);
        let gmt_count = reader.int()?;
        let std_count = reader.int()?;
        let leap_count = reader.int()?;
        let time_count = reader.int()?;
        let type_count = reader.int()?;
        let char_count = reader.int()?;
        // The superseded 32-bit section has only the original minimal validation. Skips retain
        // NioBufferIterator's signed wrapping arithmetic; bounds are checked on actual reads.
        reader.skip(time_count.wrapping_mul(5));
        reader.skip(type_count.wrapping_mul(6));
        reader.skip(char_count);
        reader.skip(leap_count.wrapping_mul(8));
        reader.skip(std_count.wrapping_add(gmt_count));
        reader.header(id)?;
        reader.skip(27);
        let time_count = reader.int()?;
        if !(0..=2000).contains(&time_count) {
            return Err(ReadError::Io(format!("Timezone id={id} has an invalid number of transitions={time_count}")));
        }
        let type_count = reader.int()?;
        if type_count < 1 {
            return Err(ReadError::Io(format!("ZoneInfo requires at least one type to be provided for each timezone but could not find one for '{id}'")));
        }
        if type_count > 256 {
            return Err(ReadError::Io(format!("Timezone with id {id} has too many types={type_count}")));
        }
        reader.skip(4);
        let mut transitions = Vec::with_capacity(time_count as usize);
        for chunk in reader.take(time_count * 8)?.chunks_exact(8) {
            let time = i64::from_be_bytes(chunk.try_into().expect("eight bytes"));
            if let Some(previous) = transitions.last() {
                if time <= *previous {
                    return Err(ReadError::Io(format!("{id} transition at {} is not sorted correctly, is {time}, previous is {previous}", transitions.len())));
                }
            }
            transitions.push(time);
        }
        let types = reader.take(time_count)?.to_vec();
        for (index, &value) in types.iter().enumerate() {
            if value as i32 >= type_count {
                return Err(ReadError::Io(format!("{id} type at {index} is not < {type_count}, is {value}")));
            }
        }
        let mut offsets = Vec::with_capacity(type_count as usize);
        let mut is_dsts = Vec::with_capacity(type_count as usize);
        for index in 0..type_count {
            offsets.push(reader.int()?);
            let is_dst = reader.byte()?;
            if is_dst > 1 {
                return Err(ReadError::Io(format!("{id} dst at {index} is not 0 or 1, is {}", is_dst as i8)));
            }
            is_dsts.push(is_dst);
            reader.skip(1);
        }
        let raw_seconds = if transitions.is_empty() { offsets[0] } else {
            let standard = types.iter().rev().find(|&&kind| is_dsts[kind as usize] == 0)
                .ok_or_else(|| ReadError::IllegalState(format!("ZoneInfo requires at least one non-DST transition to be provided for each timezone that has at least one transition but could not find one for '{id}'")))?;
            offsets[*standard as usize]
        };
        let earliest = is_dsts.iter().position(|&value| value == 0)
            .map_or(raw_seconds, |index| offsets[index]);
        for offset in &mut offsets { *offset = offset.wrapping_sub(raw_seconds); }
        Ok(Self { id: id.to_owned(), transitions, types, offsets, is_dsts,
            raw_offset: raw_seconds.wrapping_mul(1000), earliest_raw_offset: earliest.wrapping_mul(1000) })
    }

    fn transition(&self, seconds: i64) -> Option<usize> {
        match self.transitions.binary_search(&seconds) {
            Ok(index) => Some(index), Err(index) => index.checked_sub(1),
        }
    }

    pub(crate) fn offsets(&self, millis: i64) -> (i32, i32, i32, bool) {
        // Preserve the original Java arithmetic even at signed-long extrema.
        let seconds = if millis < 0 { millis.wrapping_sub(999) / 1000 } else { millis / 1000 };
        let Some(index) = self.transition(seconds) else {
            return (self.earliest_raw_offset, self.earliest_raw_offset, 0, false);
        };
        let kind = self.types[index] as usize;
        let total = self.raw_offset.wrapping_add(self.offsets[kind].wrapping_mul(1000));
        if self.is_dsts[kind] == 0 { return (total, total, 0, false); }
        let mut raw = -1;
        for &kind in self.types[..index].iter().rev() {
            if self.is_dsts[kind as usize] == 0 {
                raw = self.raw_offset.wrapping_add(self.offsets[kind as usize].wrapping_mul(1000));
                break;
            }
        }
        if raw == -1 { raw = self.earliest_raw_offset; }
        (total, raw, total.wrapping_sub(raw), true)
    }

    pub(crate) fn latest_dst_savings(&self, millis: i64) -> Option<i32> {
        let dst = self.types.iter().rposition(|&kind| self.is_dsts[kind as usize] != 0)?;
        let seconds = if millis > 0 { millis.wrapping_add(999) / 1000 } else { millis / 1000 };
        if self.transitions[dst] < seconds { return None; }
        let standard = self.types.iter().rposition(|&kind| self.is_dsts[kind as usize] == 0)
            .expect("reader requires a standard transition whenever transitions exist");
        Some(self.offsets[self.types[dst] as usize]
            .wrapping_sub(self.offsets[self.types[standard] as usize]).wrapping_mul(1000))
    }
}
