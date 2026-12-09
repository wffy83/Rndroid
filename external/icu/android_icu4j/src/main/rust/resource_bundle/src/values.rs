// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUResourceBundleImpl's resource operations, private to the bundle owner.
//! A view borrows the WholeBundle reader; it does not own a second reader/cache or
//! resolve aliases. The enclosing bundle node supplies container, parent and requested.

use native_icu_resource_reader_abi as reader;
use std::{ffi::c_void, marker::PhantomData};

#[derive(Debug)]
pub(super) enum Error {
    TypeMismatch,
    IndexOutOfBounds,
    NumberFormat(Vec<u16>),
    InvalidFormat,
    UnknownType,
    Reader { code: i32, detail: i32 },
    Allocation,
}

fn value(query: reader::Query) -> Result<i32, Error> {
    match query.code {
        0 => Ok(query.value),
        1 => Err(Error::TypeMismatch),
        code => Err(Error::Reader {
            code,
            detail: query.detail,
        }),
    }
}

// Synchronous reader callbacks never retain either pointer. Allocation failure is
// returned after the callback instead of unwinding through the C ABI.
unsafe extern "C" fn collect<T: Copy>(context: *mut c_void, data: *const T, length: usize) {
    let result = &mut *context.cast::<Result<Vec<T>, Error>>();
    if let Ok(output) = result {
        if output.try_reserve(length).is_err() {
            *result = Err(Error::Allocation);
        } else {
            output.extend_from_slice(std::slice::from_raw_parts(data, length));
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct View<'reader> {
    reader: *const c_void,
    resource: i32,
    _borrow: PhantomData<&'reader c_void>,
}

pub(super) struct Child<'reader> {
    pub key: Vec<u16>,
    pub view: View<'reader>,
}

impl<'reader> View<'reader> {
    /// Caller retains the original WholeBundle reader for the entire borrow,
    /// including all views derived from it. This does not transfer a reference.
    pub unsafe fn root(reader: *const c_void) -> Result<Self, Error> {
        let view = Self::new(reader, reader::native_icu_resource_reader_root(reader));
        if view.kind() != 2 {
            return Err(Error::InvalidFormat);
        }
        view.size()?; // ResourceTable constructor obtains the actual reader table.
        Ok(view)
    }

    // The enclosing node retains the reader; callers must not give a view a
    // lifetime longer than that node's retained reference.
    pub(super) unsafe fn from_word(reader: *const c_void, resource: i32) -> Self {
        Self::new(reader, resource)
    }

    pub fn word(&self) -> i32 {
        self.resource
    }

    fn new(reader: *const c_void, resource: i32) -> Self {
        Self {
            reader,
            resource,
            _borrow: PhantomData,
        }
    }

    pub fn no_fallback(&self) -> bool {
        unsafe { reader::native_icu_resource_reader_no_fallback(self.reader) }
    }

    pub fn kind(&self) -> i32 {
        match (self.resource as u32) >> 28 {
            4 | 5 => 2,
            6 => 0,
            9 => 8,
            kind => kind as i32,
        }
    }

    pub fn size(&self) -> Result<i32, Error> {
        if matches!(self.kind(), 2 | 8) {
            value(unsafe { reader::native_icu_resource_reader_size(self.reader, self.resource) })
        } else {
            Ok(1) // Integer vectors, binary and strings are scalar resources.
        }
    }

    pub fn int(&self) -> Result<i32, Error> {
        if self.kind() != 7 {
            return Err(Error::TypeMismatch);
        }
        Ok(self.resource.wrapping_shl(4) >> 4)
    }

    pub fn string(&self) -> Result<Vec<u16>, Error> {
        self.text(false)
    }

    /// Only getAliasedResource consumes this; normal getString rejects ALIAS.
    pub fn alias(&self) -> Result<Vec<u16>, Error> {
        self.text(true)
    }

    fn text(&self, alias: bool) -> Result<Vec<u16>, Error> {
        let mut output = Ok(Vec::new());
        value(unsafe {
            reader::native_icu_resource_reader_string(
                self.reader,
                self.resource,
                alias,
                (&mut output as *mut Result<Vec<u16>, Error>).cast(),
                collect::<u16>,
            )
        })?;
        output
    }

    pub fn vector(&self) -> Result<Vec<i32>, Error> {
        let mut output = Ok(Vec::new());
        value(unsafe {
            reader::native_icu_resource_reader_vector(
                self.reader,
                self.resource,
                (&mut output as *mut Result<Vec<i32>, Error>).cast(),
                collect::<i32>,
            )
        })?;
        output
    }

    /// Original byte[] overload used by OlsonTimeZone; not a ByteBuffer API substitute.
    pub fn binary(&self) -> Result<Vec<u8>, Error> {
        let mut output = Ok(Vec::new());
        value(unsafe {
            reader::native_icu_resource_reader_binary(
                self.reader,
                self.resource,
                (&mut output as *mut Result<Vec<u8>, Error>).cast(),
                collect::<u8>,
            )
        })?;
        output
    }

    fn item(&self, index: i32) -> Result<Self, Error> {
        let word = value(unsafe {
            reader::native_icu_resource_reader_item(self.reader, self.resource, index)
        })?;
        if word == -1 {
            return Err(Error::IndexOutOfBounds);
        }
        Ok(Self::new(self.reader, word))
    }

    /// ResourceTable.findString does not resolve aliases, and returns null both
    /// for a missing key and for a present non-string (%%ALIAS and %%Parent).
    pub fn find_string(&self, key: &[u16]) -> Result<Option<Vec<u16>>, Error> {
        let word = value(unsafe {
            reader::native_icu_resource_reader_find(
                self.reader,
                self.resource,
                key.as_ptr(),
                key.len(),
            )
        })?;
        if word == -1 {
            return Ok(None);
        }
        let child = Self::new(self.reader, word);
        if child.kind() != 0 {
            return Ok(None);
        }
        child.string().map(Some)
    }

    /// ResourceArray.getStringArray deliberately rejects non-string members,
    /// including aliases, instead of applying the ordinary child resolution path.
    pub fn string_array(&self) -> Result<Vec<Vec<u16>>, Error> {
        if self.kind() != 8 {
            return Err(Error::TypeMismatch);
        }
        let length = self.size()?;
        let mut strings = Vec::new();
        strings
            .try_reserve(length as usize)
            .map_err(|_| Error::Allocation)?;
        for index in 0..length {
            strings.push(self.item(index)?.string()?);
        }
        Ok(strings)
    }

    /// handleGet result before createBundleObject. A present ALIAS is explicitly
    /// returned to the bundle resolver, never exposed as a resolved public resource.
    pub fn child_key(&self, key: &[u16]) -> Result<Option<Child<'reader>>, Error> {
        let child = match self.kind() {
            2 => {
                let word = value(unsafe {
                    reader::native_icu_resource_reader_find(
                        self.reader,
                        self.resource,
                        key.as_ptr(),
                        key.len(),
                    )
                })?;
                if word == -1 {
                    return Ok(None);
                }
                Self::new(self.reader, word)
            }
            8 => {
                let index = native_decimal_parse::i32_from_utf16(key)
                    .ok_or_else(|| Error::NumberFormat(key.to_vec()))?;
                self.item(index)?
            }
            _ => return Ok(None),
        };
        Ok(Some(Child {
            key: key.to_vec(),
            view: child,
        }))
    }

    /// Reader.Container.getResource used by the optimized string-path lookup.
    /// An out-of-range array slot is RES_BOGUS here, not ResourceArray.handleGet's exception.
    pub fn path_child(&self, key: &[u16]) -> Result<Option<Child<'reader>>, Error> {
        let word = match self.kind() {
            2 => value(unsafe {
                reader::native_icu_resource_reader_find(
                    self.reader,
                    self.resource,
                    key.as_ptr(),
                    key.len(),
                )
            })?,
            8 => {
                let index = native_decimal_parse::i32_from_utf16(key)
                    .ok_or_else(|| Error::NumberFormat(key.to_vec()))?;
                value(unsafe {
                    reader::native_icu_resource_reader_item(self.reader, self.resource, index)
                })?
            }
            _ => return Ok(None),
        };
        Ok(if word == -1 {
            None
        } else {
            Some(Child {
                key: key.to_vec(),
                view: Self::new(self.reader, word),
            })
        })
    }

    pub fn child_index(&self, index: i32) -> Result<Option<Child<'reader>>, Error> {
        let key = match self.kind() {
            2 => {
                let mut output = Ok(Vec::new());
                let found = value(unsafe {
                    reader::native_icu_resource_reader_key(
                        self.reader,
                        self.resource,
                        index,
                        (&mut output as *mut Result<Vec<u16>, Error>).cast(),
                        collect::<u16>,
                    )
                })?;
                if found == -1 {
                    return Err(Error::IndexOutOfBounds);
                }
                output?
            }
            8 => index.to_string().encode_utf16().collect(),
            _ => return Ok(None),
        };
        Ok(Some(Child {
            key,
            view: self.item(index)?,
        }))
    }

    /// Original createBundleObject constructor work, after the enclosing owner
    /// has handled ALIAS. ResourceString reads eagerly; containers decode their
    /// table/array metadata eagerly, whereas binary/vector/int are lazy scalars.
    pub fn construct(&self) -> Result<Option<Vec<u16>>, Error> {
        match self.kind() {
            0 => self.string().map(Some),
            2 | 8 => {
                self.size()?;
                Ok(None)
            }
            1 | 7 | 14 => Ok(None),
            _ => Err(Error::UnknownType),
        }
    }
}
