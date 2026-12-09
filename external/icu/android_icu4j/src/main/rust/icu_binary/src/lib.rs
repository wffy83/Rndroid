// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.icu.impl.ICUBinary readHeader and DatPackageReader's required lookup path.
//! Storage is borrowed from the owning data-file mapping; there is no copied package/cache.
use std::cmp::Ordering;
pub mod mapped;


/// Distinguishes readHeader IOException from buffer/index failures, which validate does not catch.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// Original header authentication failure; may make a package unusable.
    Header(String),
    /// Original buffer index/position/limit failure. Never an absent item.
    Bounds,
    /// Original shared ByteBuffer failure, not an IOException caught by validate.
    Buffer(i32),
}

/// Header-selected byte order and payload position, plus the original version bytes.
#[derive(Clone, Copy, Debug)]
pub struct Header {
    /// Position after readHeader; item offsets are relative to this position.
    pub size: usize,
    /// ICU's flag, independent of the host byte order.
    pub big_endian: bool,
    /// Resource/package format version.
    pub format_version: [u8; 4],
    /// Original data version in network byte order.
    pub data_version: u32,
}

/// ICUBinary's byte access surface. Implementations must retain the original buffer's
/// bounds and mutation semantics; no package copy or immutable mmap reference is required.
pub trait Bytes {
    /// Original ByteBuffer.capacity.
    fn capacity(&self) -> usize;
    /// Absolute byte reads against the original limit, without changing position.
    fn read(&self, offset: usize, output: &mut [u8]) -> Result<(), Error>;
    /// Original readHeader sets order before it checks the data-info size.
    fn order(&self, _big_endian: bool) {}
    /// Original readHeader publishes the payload position before reading dataVersion.
    fn position(&self, position: usize) -> Result<(), Error> { self.read(position, &mut []) }
}
impl Bytes for [u8] {
    fn capacity(&self) -> usize { self.len() }
    fn read(&self, offset: usize, output: &mut [u8]) -> Result<(), Error> {
        let end = offset.checked_add(output.len()).ok_or(Error::Bounds)?;
        output.copy_from_slice(self.get(offset..end).ok_or(Error::Bounds)?); Ok(())
    }
}
impl Bytes for Vec<u8> {
    fn capacity(&self) -> usize { self.len() }
    fn read(&self, offset: usize, output: &mut [u8]) -> Result<(), Error> { self.as_slice().read(offset, output) }
}
fn range<const N: usize>(data: &(impl Bytes + ?Sized), offset: usize) -> Result<[u8; N], Error> {
    let mut bytes = [0; N]; data.read(offset, &mut bytes)?; Ok(bytes)
}
fn u16_at(data: &(impl Bytes + ?Sized), at: usize, big: bool) -> Result<u16, Error> {
    let bytes = range(data, at)?;
    Ok(if big { u16::from_be_bytes(bytes) } else { u16::from_le_bytes(bytes) })
}
fn i32_at(data: &(impl Bytes + ?Sized), at: usize, big: bool) -> Result<i32, Error> {
    let bytes = range(data, at)?;
    Ok(if big { i32::from_be_bytes(bytes) } else { i32::from_le_bytes(bytes) })
}

/// Original ICUBinary.readHeader. The format owner supplies its version predicate.
pub fn read_header(data: &(impl Bytes + ?Sized), format: [u8; 4], acceptable: impl FnOnce([u8; 4]) -> bool)
    -> Result<Header, Error> {
    if range::<2>(data, 2)? != [0xda, 0x27] {
        return Err(Error::Header("ICU data file error: Not an ICU data file".into()));
    }
    let flags = range::<3>(data, 8)?;
    if flags[0] > 1 || flags[1] != 0 || flags[2] != 2 {
        return Err(Error::Header("ICU data file error: Header authentication failed, please check if you have a valid ICU data file".into()));
    }
    let big = flags[0] != 0;
    data.order(big);
    let size = u16_at(data, 0, big)? as usize;
    let info_size = u16_at(data, 4, big)? as usize;
    if info_size < 20 || size < info_size + 4 {
        return Err(Error::Header("Internal Error: Header size error".into()));
    }
    let version: [u8; 4] = range(data, 16)?;
    let actual = range::<4>(data, 12)?;
    if actual != format || !acceptable(version) {
        return Err(Error::Header(format!(
            "ICU data file error: Header authentication failed, please check if you have a valid ICU data file; data format {:02x}{:02x}{:02x}{:02x}, format version {}.{}.{}.{}",
            actual[0], actual[1], actual[2], actual[3], version[0], version[1], version[2], version[3])));
    }
    // ByteBuffer.position(headerSize) is checked before fetching dataVersion.
    data.position(size)?;
    let data_version = u32::from_be_bytes(range(data, 20)?);
    Ok(Header { size, big_endian: big, format_version: version, data_version })
}

/// A validated view of the original CmnD table of contents. Does not own/open a file.
pub struct Package<'a, B: Bytes + ?Sized = [u8]> { bytes: &'a B, base: usize, big: bool, prefix_length: usize }
impl<'a, B: Bytes + ?Sized> Package<'a, B> {
    /// DatPackageReader.validate. Header IOException returns None; indexing failures propagate.
    /// package_name is ICUData.PACKAGE_NAME, including its final b/l platform marker.
    pub fn open(bytes: &'a B, package_name: &[u8]) -> Result<Option<Self>, Error> {
        let header = match read_header(bytes, *b"CmnD", |v| v[0] == 1) {
            Ok(header) => header,
            Err(Error::Header(_)) => return Ok(None),
            Err(error) => return Err(error),
        };
        let count = i32_at(bytes, header.size, header.big_endian)?;
        if count <= 0 { return Ok(None); }
        // Preserve the original Java int arithmetic. Offset dereferences remain checked below.
        let minimum = (header.size as i32).wrapping_add(4).wrapping_add(count.wrapping_mul(24));
        if minimum as i64 > bytes.capacity() as i64 { return Ok(None); }
        let package = Self::from_validated(bytes, header.size, header.big_endian, package_name.len());
        if !package.has_prefix(0, package_name)? || !package.has_prefix(count as usize - 1, package_name)? {
            return Ok(None);
        }
        Ok(Some(package))
    }
    /// Original PackageDataFile retains the validated ByteBuffer; query its existing payload
    /// position/order instead of re-reading the header or caching the mutable table count.
    pub fn from_validated(bytes: &'a B, position: usize, big_endian: bool, package_name_length: usize) -> Self {
        Self { bytes, base: position, big: big_endian, prefix_length: package_name_length + 1 }
    }
    fn count(&self) -> Result<i32, Error> { i32_at(self.bytes, self.base, self.big) }
    fn entry_position(&self, index: usize, field: usize) -> Result<i32, Error> {
        let at = (self.base as i32).wrapping_add(4).wrapping_add((index as i32).wrapping_mul(8))
            .wrapping_add(field as i32);
        let at = usize::try_from(at).map_err(|_| Error::Bounds)?;
        Ok((self.base as i32).wrapping_add(i32_at(self.bytes, at, self.big)?))
    }
    fn entry(&self, index: usize, field: usize) -> Result<usize, Error> {
        usize::try_from(self.entry_position(index, field)?).map_err(|_| Error::Bounds)
    }
    fn has_prefix(&self, index: usize, name: &[u8]) -> Result<bool, Error> {
        let length = name.len().checked_sub(1).ok_or(Error::Bounds)?;
        let start = self.entry(index, 0)?;
        // Match the original first/last package-name check, accepting b OR l.
        for (i, byte) in name[..length].iter().enumerate() {
            if range::<1>(self.bytes, start + i)?[0] != *byte { return Ok(false); }
        }
        let end = range::<2>(self.bytes, start + length)?;
        Ok((end[0] == b'b' || end[0] == b'l') && end[1] == b'/')
    }
    /// Original getDataOffset returns a Java int, including a corrupt negative offset.
    /// The actual consumer must pass it to position/limit at their original call sites.
    pub fn data_position(&self, index: usize) -> Result<i32, Error> {
        if index as i32 == self.count()? { Ok(self.bytes.capacity() as i32) }
        else { self.entry_position(index, 4) }
    }
    fn compare(&self, key: &[u16], offset: usize) -> Result<Ordering, Error> {
        let mut i = 0;
        loop {
            // Java ByteBuffer.get returns a signed byte. Keys in shipped data are ASCII.
            let byte = range::<1>(self.bytes, offset.checked_add(i).ok_or(Error::Bounds)?)?[0] as i8;
            if byte == 0 { return Ok(if i == key.len() { Ordering::Equal } else { Ordering::Greater }); }
            if i == key.len() { return Ok(Ordering::Less); }
            let order = (key[i] as i32).cmp(&(byte as i32));
            if order != Ordering::Equal { return Ok(order); }
            i += 1;
        }
    }
    /// Original binarySearch only. Do not read data offsets before the caller duplicates
    /// the buffer: duplicate allocation/access errors precede position/limit processing.
    pub fn find_index(&self, key: &[u16]) -> Result<Option<usize>, Error> {
        let index = self.search(key)?;
        Ok(if index >= 0 { Some(index as usize) } else { None })
    }
    fn search(&self, key: &[u16]) -> Result<i32, Error> {
        let (mut start, mut limit) = (0, self.count()?);
        while start < limit {
            let mid = start + (limit - start) / 2;
            let name = self.entry(mid as usize, 0)?.checked_add(self.prefix_length).ok_or(Error::Bounds)?;
            match self.compare(key, name)? {
                Ordering::Less => limit = mid,
                Ordering::Greater => start = mid + 1,
                Ordering::Equal => return Ok(mid),
            }
        }
        Ok(!start)
    }
    /// DatPackageReader.addBaseNamesInFolder, preserving signed byte comparisons,
    /// the binary-search insertion point, subfolder skipping and original suffix test.
    pub fn base_names(&self, folder: &[u16], suffix: &[u16], mut receive: impl FnMut(&[u16])) -> Result<(), Error> {
        let found = self.search(folder)?;
        let mut index = if found < 0 { !found } else { found };
        let count = self.count()?;
        let mut name = Vec::new();
        while index < count {
            let mut offset = self.entry(index as usize, 0)?.checked_add(self.prefix_length).ok_or(Error::Bounds)?;
            if !folder.is_empty() {
                for unit in folder {
                    let byte = range::<1>(self.bytes, offset)?[0] as i8;
                    offset += 1;
                    if byte as i32 != *unit as i32 { return Ok(()); }
                }
                if range::<1>(self.bytes, offset)?[0] != b'/' { return Ok(()); }
                offset += 1;
            }
            name.clear();
            let mut subfolder = false;
            loop {
                let byte = range::<1>(self.bytes, offset)?[0] as i8;
                offset += 1;
                if byte == 0 { break; }
                if byte == b'/' as i8 { subfolder = true; break; }
                name.push(byte as u16);
            }
            if !subfolder && name.len() >= suffix.len() {
                let limit = name.len() - suffix.len();
                // Original lastIndexOf(suffix, nameLimit) >= 0 is NOT endsWith.
                if suffix.is_empty() || name.windows(suffix.len()).any(|w| w == suffix) {
                    receive(&name[..limit]);
                }
            }
            index += 1;
        }
        Ok(())
    }
    /// Immutable format/test input convenience. Actual ByteBuffer consumers use find_index
    /// and interleave data_position with the original duplicate/position/limit calls.
    pub fn get_span(&self, key: &[u16]) -> Result<Option<std::ops::Range<usize>>, Error> {
        let index = match self.find_index(key)? { Some(index) => index, None => return Ok(None) };
        let first = usize::try_from(self.data_position(index)?).map_err(|_| Error::Bounds)?;
        self.bytes.read(first, &mut [])?;
        let last = usize::try_from(self.data_position(index + 1)?).map_err(|_| Error::Bounds)?;
        if last > self.bytes.capacity() { return Err(Error::Bounds); }
        Ok(Some(first.min(last)..last))
    }
}

impl<'a> Package<'a, [u8]> {
    /// Borrow an immutable heap/test input only. Mapped consumers use the original view calls.
    pub fn get(&self, key: &[u16]) -> Result<Option<&'a [u8]>, Error> {
        self.get_span(key).map(|span| span.map(|span| &self.bytes[span]))
    }
}
impl<'a> Package<'a, Vec<u8>> {
    /// Immutable Vec input convenience; never used to copy mapped package storage.
    pub fn get(&self, key: &[u16]) -> Result<Option<&'a [u8]>, Error> {
        self.get_span(key).map(|span| span.map(|span| &self.bytes[span]))
    }
}
