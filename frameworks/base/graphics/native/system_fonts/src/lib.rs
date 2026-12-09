// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/fonts/SystemFonts.java
// Copyright 2018 The Android Open Source Project

//! Original preinstalled SystemFonts path: parsed values, same mapped buffers and fallbacks.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_file_input_stream as file_stream;

#[cfg(not(native_framework_libcore))]
extern crate self as native_system_fonts;
#[cfg(not(native_framework_libcore))]
extern crate native_font_list_parser;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_font;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_font_family;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(target_os = "android")]
use native_core_oj::{
    native_direct_buffer::MappedByteBuffer,
    native_file_channel::ChannelError,
};
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_core_oj::{
    native_file_channel::FileChannel, native_file_input_stream::native_file_input_stream_channel,
};
#[cfg(not(target_os = "android"))]
use native_direct_buffer::MappedByteBuffer;
#[cfg(not(target_os = "android"))]
use native_file_channel::{ChannelError, FileChannel};
#[cfg(not(target_os = "android"))]
use native_file_input_stream::native_file_input_stream_channel;
use file_stream::{Error as FileError, FileInputStream};
use crate::native_font_config::{Font as XmlFont, FontConfig, FontFamily as XmlFamily};
use crate::native_graphics_font::Builder as FontBuilder;
use crate::native_graphics_font_family::{Builder as FamilyBuilder, FontFamily};
use native_handler_runtime::CallbackFailure;
use std::{collections::BTreeSet, sync::Arc};

struct Failure {
    callback: CallbackFailure,
    io: bool,
}
fn native_boundary(message: &str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        message.to_owned(),
    ))
}
fn file_failure(error: FileError) -> Failure {
    let io = error.is_io();
    let transport = error.into_io();
    let callback = crate::native_font_list_parser::Failure::from_io(transport).callback;
    Failure { callback, io }
}
fn channel_failure(error: ChannelError) -> Failure {
    let io = error.is_io();
    Failure {
        callback: unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) },
        io,
    }
}
fn mmap(path: &[u16]) -> Result<Option<MappedByteBuffer>, CallbackFailure> {
    let input = match FileInputStream::open(path) {
        Ok(input) => input,
        Err(error) => {
            let error = file_failure(error);
            return if error.io {
                Ok(None)
            } else {
                Err(error.callback)
            };
        }
    };
    let mapped = (|| -> Result<Option<MappedByteBuffer>, Failure> {
        let allocation_failure = || Failure {
            callback: native_boundary("original FileChannel cache allocation failure is not paired"),
            io: false,
        };
        #[cfg(native_framework_libcore)]
        let channel = input.channel().map_err(|_| allocation_failure())?;
        #[cfg(not(native_framework_libcore))]
        let channel = {
            let mut allocation = 0;
            let raw = unsafe { native_file_input_stream_channel(input.as_raw(), &mut allocation) };
            if allocation != 0 || raw.is_null() {
                return Err(allocation_failure());
            }
            unsafe { FileChannel::from_owned(raw) }
        };
        let size = channel.size().map_err(channel_failure)?;
        channel.map_readonly(0, size).map_err(channel_failure)
    })();
    let closed = input.close().map_err(file_failure);
    let result = match (mapped, closed) {
        (Ok(value), Ok(())) => Ok(value),
        (Ok(_), Err(close)) => Err(close),
        (Err(primary), Ok(())) => Err(primary),
        (Err(primary), Err(close)) => {
            let readout =
                native_throwable_sdk::borrowed_readout(&primary.callback).ok_or_else(|| {
                    native_boundary("SystemFonts mmap primary readout is unavailable")
                })?;
            let cause = native_throwable_sdk::retained_cause(&close.callback)
                .ok_or_else(|| native_boundary("SystemFonts mmap close readout is unavailable"))?;
            unsafe { native_throwable_sdk::add_suppressed(readout, cause) }?;
            Err(primary)
        }
    };
    match result {
        Ok(value) => Ok(value),
        Err(error) if error.io => Ok(None),
        Err(error) => Err(error.callback),
    }
}

/// Original SystemFonts checked catches return a legitimate empty FontConfig after logging.
pub fn preinstalled_configuration() -> Result<FontConfig, CallbackFailure> {
    match crate::native_font_list_parser::parse_preinstalled() {
        Ok(config) => Ok(config),
        Err(error) if error.caught_io || error.caught_xml => {
            let message = if error.caught_io {
                "Failed to open/read system font configurations."
            } else {
                "Failed to parse the system font configuration."
            };
            let readout =
                native_throwable_sdk::borrowed_readout(&error.callback).ok_or_else(|| {
                    native_boundary("SystemFonts checked failure print readout is unavailable")
                })?;
            // The caught failure retains this borrowed readout through Log.e. A logging
            // failure escapes the catch instead of constructing the empty FontConfig.
            unsafe {
                crate::native_log_output::write_exception_utf16(
                    0,
                    6,
                    &"SystemFonts".to_utf16_vec(),
                    &message.to_utf16_vec(),
                    readout,
                )
            }.map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
            Ok(FontConfig::default())
        }
        Err(error) => Err(error.callback),
    }
}

/// File-page advice for the early SystemServer font scan.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FontPageAdvice {
    /// Keep the kernel's default file access policy.
    Default,
    /// Mark each mapping as random access before parsing its font tables.
    Random,
    /// Also discard resident pages once the preinstalled fallback has been published.
    RandomAndDiscard,
}

#[cfg(target_os = "android")]
fn advise_font_pages(buffer: &MappedByteBuffer, advice: libc::c_int) {
    // These are offset-zero, read-only FileChannel mappings owned by the cache.
    // Each SkData retains its buffer and can fault these same file pages back in.
    let (address, length) = unsafe { buffer.native_memory() };
    if length > 0 {
        unsafe { libc::madvise(address.cast_mut(), length as usize, advice) };
    }
}

struct BufferCache {
    buffers: Vec<(Vec<u16>, Option<MappedByteBuffer>)>,
    advice: FontPageAdvice,
}

impl BufferCache {
    fn new(advice: FontPageAdvice) -> Self {
        Self { buffers: Vec::new(), advice }
    }

    fn get(&mut self, path: &[u16]) -> Result<Option<MappedByteBuffer>, CallbackFailure> {
        if let Some((_, buffer)) = self.buffers.iter().find(|row| row.0 == path) {
            return Ok(buffer.clone());
        }
        let buffer = mmap(path)?;
        #[cfg(target_os = "android")]
        if let Some(buffer) = buffer.as_ref().filter(|_| self.advice != FontPageAdvice::Default) {
            advise_font_pages(buffer, libc::MADV_RANDOM);
        }
        self.buffers.push((path.to_vec(), buffer.clone()));
        Ok(buffer)
    }

    fn discard_after_scan(&self) {
        if self.advice == FontPageAdvice::RandomAndDiscard {
            #[cfg(target_os = "android")]
            for buffer in self.buffers.iter().filter_map(|(_, buffer)| buffer.as_ref()) {
                advise_font_pages(buffer, libc::MADV_DONTNEED);
            }
        }
    }
}
struct NativeFamilyListSet {
    families: Vec<Arc<FontFamily>>,
    seen: BTreeSet<usize>,
}
/// Original ArrayMap name order and complete native FontFamily arrays, borrowed by Typeface.
pub type FallbackMap = Vec<(Option<Vec<u16>>, Vec<Arc<FontFamily>>)>;

/// Original buildSystemTypefaces creates its result ArrayMap and delegates once to
/// Typeface.initSystemDefaultTypefaces. The exact same-class callee is supplied directly
/// by Typeface to avoid a Rust crate cycle; this adds no registry, state or reverse ABI.
pub fn build_system_typefaces<T>(
    config: &FontConfig,
    fallback: &FallbackMap,
    initialize: impl FnOnce(
        &FallbackMap,
        &[crate::native_font_config::Alias],
        &mut Vec<(Option<Vec<u16>>, T)>,
    ) -> Result<(), CallbackFailure>,
) -> Result<Vec<(Option<Vec<u16>>, T)>, CallbackFailure> {
    let mut result = Vec::new();
    initialize(fallback, &config.aliases, &mut result)?;
    Ok(result)
}

fn hash(name: Option<&[u16]>) -> i32 {
    name.unwrap_or_default().iter().fold(0i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}
fn put<T>(map: &mut Vec<(Option<Vec<u16>>, T)>, name: Option<Vec<u16>>, value: T) {
    if let Some(row) = map.iter_mut().find(|row| row.0 == name) {
        row.1 = value;
        return;
    }
    let key = hash(name.as_deref());
    let index = map
        .iter()
        .position(|row| hash(row.0.as_deref()) > key)
        .unwrap_or(map.len());
    map.insert(index, (name, value));
}
fn languages(family: &XmlFamily) -> Result<String, CallbackFailure> {
    let cached = crate::native_locale_list::cached_language_tags(&family.locales);
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(cached.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    bytes.extend(cached.iter().map(|unit| *unit as u8));
    // Original constructor cached only canonical ASCII Locale language tags.
    Ok(unsafe { String::from_utf8_unchecked(bytes) })
}
fn family(
    fonts: &[&XmlFont],
    languages: &str,
    variant: i32,
    default: bool,
    cache: &mut BufferCache,
) -> Result<Option<Arc<FontFamily>>, CallbackFailure> {
    if fonts.is_empty() {
        return Ok(None);
    }
    let mut builder: Option<FamilyBuilder> = None;
    for font in fonts {
        let full_path = font.file.absolute_file().map_err(|error| {
            CallbackFailure::new(native_file_path_client::OperationError::from(error))
        })?;
        let path = full_path.as_utf16();
        let Some(buffer) = cache.get(path)? else { continue; };
        // Original new File(fullPath) occurs before the Builder constructor and style writes.
        let file = native_file_path_client::FilePath::new(Some(path)).map_err(|error| {
            CallbackFailure::new(native_file_path_client::OperationError::from(error))
        })?;
        let mut font_builder = FontBuilder::from_system_buffer(buffer, file, languages.to_owned());
        font_builder
            .set_weight(font.weight)?
            .set_slant(i32::from(font.italic))
            .set_ttc_index(font.ttc_index);
        font_builder.set_variation_settings(&font.axes)?;
        let font = font_builder.build()?;
        match &mut builder {
            Some(builder) => {
                builder.add_font(font)?;
            }
            None => builder = Some(FamilyBuilder::new(font)),
        }
    }
    builder
        .map(|builder| builder.build_system(languages, variant, false, default))
        .transpose()
}

/// Original buildSystemFallback preserves both same XML allocations and failed mmap cache.
pub fn build_system_fallback(config: &FontConfig) -> Result<FallbackMap, CallbackFailure> {
    build_fallback(config, &mut BufferCache::new(FontPageAdvice::Default))
}

/// Publish the preinstalled fallback while the scan still owns its file mappings.
pub fn with_preinstalled_fallback(
    config: &FontConfig,
    advice: FontPageAdvice,
    publish: impl FnOnce(FallbackMap) -> Result<(), CallbackFailure>,
) -> Result<(), CallbackFailure> {
    let mut cache = BufferCache::new(advice);
    publish(build_fallback(config, &mut cache)?)?;
    cache.discard_after_scan();
    Ok(())
}

fn build_fallback(config: &FontConfig, cache: &mut BufferCache)
    -> Result<FallbackMap, CallbackFailure> {
    let mut fallback: Vec<(Option<Vec<u16>>, NativeFamilyListSet)> = Vec::new();
    for named in &config.named_families {
        let mut set = NativeFamilyListSet {
            families: Vec::new(),
            seen: BTreeSet::new(),
        };
        let mut failed = false;
        for xml in &named.families {
            let language_tags = languages(xml)?;
            let fonts = xml.fonts.iter().collect::<Vec<_>>();
            let Some(created) = family(&fonts, &language_tags, xml.variant, true, cache)? else {
                failed = true;
                break;
            };
            set.families.push(created);
            set.seen.insert(Arc::as_ptr(xml) as usize);
        }
        if !failed {
            put(
                &mut fallback,
                named
                    .name
                    .as_ref()
                    .map(|name| name.to_utf16_vec()),
                set,
            );
        }
    }
    for xml in &config.families {
        let tags = languages(xml)?;
        let mut defaults = Vec::new();
        let mut specific: Vec<(Option<Vec<u16>>, Vec<&XmlFont>)> = Vec::new();
        for font in &xml.fonts {
            match &font.fallback_for {
                None => defaults.push(font),
                Some(name) => {
                    let name: Vec<u16> = name.to_utf16_vec();
                    match specific
                        .iter_mut()
                        .find(|row| row.0.as_deref() == Some(name.as_slice()))
                    {
                        Some(row) => row.1.push(font),
                        None => put(&mut specific, Some(name), vec![font]),
                    }
                }
            }
        }
        let default = if defaults.is_empty() {
            None
        } else {
            family(&defaults, &tags, xml.variant, false, cache)?
        };
        for (name, set) in &mut fallback {
            // Strong XML roots are in FontConfig; same-allocation identity is not a new ID map.
            if !set.seen.insert(Arc::as_ptr(xml) as usize) {
                continue;
            }
            let selected = match specific.iter().find(|row| row.0 == *name) {
                Some(row) => family(&row.1, &tags, xml.variant, false, cache)?
                    .or_else(|| default.clone()),
                None => default.clone(),
            };
            if let Some(selected) = selected {
                set.families.push(selected);
            }
        }
    }
    Ok(fallback
        .into_iter()
        .map(|(name, set)| (name, set.families))
        .collect())
}
