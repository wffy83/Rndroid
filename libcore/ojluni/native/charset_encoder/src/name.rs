// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Private Charset.forName(...).newEncoder() supply needed by the original XML serializer.
//! ICU's same metadata/engine is reused. The original private lookup caches retain
//! immutable name metadata in this sole CoreOj owner; no Java class model, default
//! state, SPI, or Native provider registry is created.
use super::{Encoder, Error};
use native_icu_charset_factory::{lookup, LookupError};
use crate::native_throwable_sdk_owner as owner;
use std::{
    collections::HashMap,
    ffi::{c_char, CString},
    sync::{Arc, Mutex, OnceLock, RwLock},
};

/// Actual forName failure branch, separate from constructor failure of that exception.
#[derive(Debug)]
pub enum NameError {
    /// Successfully constructed IllegalCharsetNameException from the original checkName.
    IllegalName(Error),
    /// Successfully constructed UnsupportedCharsetException after lookup and name checks.
    Unsupported(Error),
    /// Null-name, allocation, ICU, encoder construction, or failed exception construction.
    Other(Error),
}
impl NameError {
    /// Preserves the same actual thrown object/completion.
    pub fn into_error(self) -> Error {
        match self {
            Self::IllegalName(error) | Self::Unsupported(error) | Self::Other(error) => error,
        }
    }
}
extern "C" {
    fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(
        input: *const u16,
        length: usize,
        output: *mut c_char,
    ) -> usize;
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
}
fn encoded(name: &[u16]) -> Result<CString, Error> {
    let count = unsafe { native_platform_string_encoded_length(name.as_ptr(), name.len()) };
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(count.checked_add(1).ok_or_else(Error::allocation)?)
        .map_err(|_| Error::allocation())?;
    bytes.resize(count + 1, 0);
    unsafe {
        native_platform_string_encode(name.as_ptr(), name.len(), bytes.as_mut_ptr().cast());
    }
    Ok(CString::from_vec_with_nul(bytes)
        .expect("original ART codec encodes embedded zero, then one terminal zero"))
}
fn decoded(mut bytes: Vec<u8>) -> Result<Vec<u16>, Error> {
    bytes.try_reserve(1).map_err(|_| Error::allocation())?;
    bytes.push(0);
    let count = unsafe { native_string_utf_length(bytes.as_ptr().cast()) };
    let mut text = Vec::new();
    text.try_reserve_exact(count)
        .map_err(|_| Error::allocation())?;
    text.resize(count, 0);
    unsafe {
        native_platform_string_decode(bytes.as_ptr().cast(), text.as_mut_ptr());
    }
    Ok(text)
}
fn valid(name: &[u16]) -> bool {
    !name.is_empty()
        && name.iter().copied().enumerate().all(|(index, c)| {
            matches!(c,65..=90|97..=122|48..=57)
                || index != 0 && matches!(c, 45 | 43 | 58 | 95 | 46)
        })
}
fn name_failure(name: &[u16], illegal: bool) -> NameError {
    let class = if illegal {
        "java.nio.charset.IllegalCharsetNameException"
    } else {
        "java.nio.charset.UnsupportedCharsetException"
    };
    let error = Error::constructed(unsafe {
        owner::native_illegal_argument_exception_sdk_new_declared_message(
            class.as_ptr(),
            class.len(),
            name.as_ptr(),
            name.len(),
        )
    });
    if matches!(&error, Error::Constructor(_)) {
        NameError::Other(error)
    } else if illegal {
        NameError::IllegalName(error)
    } else {
        NameError::Unsupported(error)
    }
}
// Original Charset.name/aliases/CharsetICU.icuCanonicalName facts needed only
// by this private encoder facet. Caches hold strong metadata, not VM objects.
/// Unescaped original Charset name facts for its actual Native encoder.
/// - name / owned immutable canonical name / cache key and constructor validation / last selected/cache holder.
/// - aliases / owned immutable alias names / original cache publication / last selected/cache holder.
/// - icu_name / owned original canonical language bytes / same converter open / last selected/cache holder.
struct Selected {
    name: Arc<[u16]>,
    aliases: Vec<Arc<[u16]>>,
    icu_name: CString,
}
type Entry = (Arc<[u16]>, Arc<Selected>);
/// Original Core Charset lookup state, once in the same CoreOj product.
/// - first / owned immutable name+selected pair / volatile level-one lookup / replacement or process end.
/// - second / owned strong canonical+alias+requested mappings / level-two lookup / original process lifetime.
/// No converter, Throwable, default locale, provider, or VM object lives in either cache.
struct Cache {
    first: RwLock<Option<Entry>>,
    second: Mutex<HashMap<Arc<[u16]>, Arc<Selected>>>,
}
static CACHE: OnceLock<Cache> = OnceLock::new();
fn cache() -> &'static Cache {
    CACHE.get_or_init(|| Cache {
        first: RwLock::new(None),
        second: Mutex::new(HashMap::new()),
    })
}
fn key(name: &[u16]) -> Result<Arc<[u16]>, ()> {
    let mut owned = Vec::new();
    owned.try_reserve_exact(name.len()).map_err(|_| ())?;
    owned.extend_from_slice(name);
    Ok(Arc::from(owned.into_boxed_slice()))
}
fn insert(
    map: &mut HashMap<Arc<[u16]>, Arc<Selected>>,
    name: Arc<[u16]>,
    selected: &Arc<Selected>,
) -> Result<(), ()> {
    if !map.contains_key(name.as_ref()) {
        map.try_reserve(1).map_err(|_| ())?;
    }
    // Retired values contain immutable Rust data only, never a converter,
    // Throwable lease, reference callback, or user-owned object.
    map.insert(name, selected.clone());
    Ok(())
}
fn remember(requested: &[u16], candidate: &Arc<Selected>) -> Result<(), ()> {
    let cached = cache();
    let (name, selected) = {
        let mut map = cached
            .second
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let selected = if let Some(canonical) = map.get(candidate.name.as_ref()) {
            canonical.clone()
        } else {
            insert(&mut map, candidate.name.clone(), candidate)?;
            for alias in &candidate.aliases {
                insert(&mut map, alias.clone(), candidate)?;
            }
            candidate.clone()
        };
        let name = match map.get_key_value(requested) {
            Some((name, _)) => name.clone(),
            None => key(requested)?,
        };
        insert(&mut map, name.clone(), &selected)?;
        (name, selected)
    };
    // Original cache() publishes cache1 only after leaving cache2's monitor.
    let retired = std::mem::replace(
        &mut *cached
            .first
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        Some((name, selected)),
    );
    drop(retired);
    Ok(())
}
fn find_supported(name: &[u16]) -> Result<Option<Arc<Selected>>, NameError> {
    let cached = cache();
    let first = cached
        .first
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some((key, selected)) = first {
        if key.as_ref() == name {
            return Ok(Some(selected));
        }
    }
    {
        let map = cached
            .second
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((key, selected)) = map.get_key_value(name) {
            let selected = selected.clone();
            // Original lookup2's cache hit publishes while still holding cache2.
            let retired = std::mem::replace(
                &mut *cached
                    .first
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
                Some((key.clone(), selected.clone())),
            );
            drop(map);
            drop(retired);
            return Ok(Some(selected));
        }
    }
    let bytes = encoded(name).map_err(NameError::Other)?;
    let metadata = match lookup(&bytes) {
        Ok(Some(metadata)) => metadata,
        Ok(None) => {
            return if valid(name) {
                Ok(None)
            } else {
                Err(name_failure(name, true))
            }
        }
        Err(LookupError::Allocation(_)) => return Err(NameError::Other(Error::allocation())),
        Err(LookupError::Icu(failure)) => {
            return Err(NameError::Other(unsafe { Error::icu(failure.declaration) }))
        }
    };
    // Charset's protected constructor validates canonical name before its aliases.
    // The three initialization literals in the Java identity shortcut are not
    // newly returned NativeConverter strings, so this factory path checks names.
    let canonical = decoded(metadata.java_name).map_err(NameError::Other)?;
    let mut aliases = Vec::new();
    aliases
        .try_reserve_exact(metadata.aliases.len())
        .map_err(|_| NameError::Other(Error::allocation()))?;
    for alias in metadata.aliases {
        let alias = decoded(alias).map_err(NameError::Other)?;
        aliases.push(Arc::<[u16]>::from(alias.into_boxed_slice()));
    }
    // NativeConverter finishes all constructor arguments before Charset checks
    // any canonical/alias name. Preserve that allocation/validation prefix.
    let mut icu_name = metadata.icu_name;
    icu_name
        .try_reserve(1)
        .map_err(|_| NameError::Other(Error::allocation()))?;
    icu_name.push(0);
    let icu_name = CString::from_vec_with_nul(icu_name)
        .expect("original versioned ICU C-string callback excludes NUL");
    if !valid(&canonical) {
        return Err(name_failure(&canonical, true));
    }
    for alias in &aliases {
        if !valid(alias) {
            return Err(name_failure(alias, true));
        }
    }
    let candidate = Arc::new(Selected {
        name: Arc::from(canonical.into_boxed_slice()),
        aliases,
        icu_name,
    });
    remember(name, &candidate).map_err(|()| NameError::Other(Error::allocation()))?;
    // Original lookup2 returns its candidate even if cache() chose a canonical
    // competitor for future lookups. No converter/exception is created under cache locks.
    Ok(Some(candidate))
}
impl Encoder {
    /// Original lookup order: null, two shared cache levels, ICU metadata/name
    /// validation, cache publication, then newEncoder(REPLACE). Java provider
    /// reflection is retired; no actual Native provider exists here.
    pub fn for_name(name: Option<&[u16]>) -> Result<Self, NameError> {
        let name = name.ok_or_else(|| {
            NameError::Other(Error::constructed(unsafe {
                owner::native_illegal_argument_exception_sdk_new_message(
                    "Null charset name"
                        .encode_utf16()
                        .collect::<Vec<_>>()
                        .as_ptr(),
                    17,
                )
            }))
        })?;
        let selected = find_supported(name)?.ok_or_else(|| name_failure(name, false))?;
        Self::new(&selected.icu_name).map_err(NameError::Other)
    }
    /// Fixed OutputStreamWriter factory's isSupported/forName/newEncoder path.
    /// A legal unsupported name returns false before any UnsupportedCharsetException
    /// is constructed. The original illegal-name throw/catch remains observable,
    /// including failure constructing that exception. The same cache and selected
    /// ICU converter supply both entrances; no encoder or name state is duplicated.
    pub fn for_writer_name(name: &[u16]) -> Result<Option<Self>, NameError> {
        let Some(selected) = find_supported(name)? else { return Ok(None) };
        Self::new(&selected.icu_name)
            .map(Some)
            .map_err(NameError::Other)
    }
}

/// Original Charset.isSupported/forName selection shared with StreamDecoder.
/// Returns only immutable ICU canonical name metadata. In particular, this
/// does not construct or test an encoder: decode-only charsets remain usable.
pub fn input_charset_name(name: &[u16]) -> Result<Option<CString>, NameError> {
    let Some(selected) = find_supported(name)? else { return Ok(None) };
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(selected.icu_name.as_bytes_with_nul().len())
        .map_err(|_| NameError::Other(Error::allocation()))?;
    bytes.extend_from_slice(selected.icu_name.as_bytes_with_nul());
    Ok(Some(CString::from_vec_with_nul(bytes).expect("same canonical ICU name")))
}
