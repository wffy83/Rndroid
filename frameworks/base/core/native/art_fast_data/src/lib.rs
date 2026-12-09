// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ArtFastDataInput.java and ArtFastDataOutput.java, all declared members.
//! The ART-specific override is a codec choice in the original modules-utils
//! buffer owner. mRuntime/mBufferPtr/nonmoving arrays are VM representation,
//! replaced by the original canonical Core ByteArray and bounded primitive loans. sInCache/sOutCache and their release/obtain
//! pooling retire: they reused GC-managed wrappers, not a shared OS resource.
//! Released instances cannot be used under the original contract; the local
//! change ends retained cached buffer/string lifetime at the Native owner end.
//! No new global cache, thread, String identity wrapper, or DSO is introduced.

#[cfg(not(native_framework_libcore))]
extern crate self as native_art_fast_data;
#[cfg(not(native_framework_libcore))]
extern crate native_android_util_charset_utils;
#[cfg(not(native_framework_libcore))]
extern crate native_fast_data;

use crate::native_fast_data::{FastDataInput, FastDataOutput, SharedString, UtfCodec};
use std::io;
/// The original ART four-byte codec override, without VM array/address state.
#[derive(Clone, Copy, Default)]
pub struct ArtUtf8;
impl UtfCodec for ArtUtf8 {
    fn is_art(&self) -> bool {
        true
    }
    fn count_bytes(&self, value: &[u16]) -> usize {
        // Original shared ART codec; no supplementary-codepoint approximation.
        unsafe { native_platform_string_encoded_length(value.as_ptr(), value.len()) }
    }
    fn encode(&self, value: &[u16], output: &mut [u8], offset: usize) -> io::Result<i32> {
        crate::native_android_util_charset_utils::to_modified_utf8_buffer(value, output, offset)
            .map_err(|failure| io::Error::new(io::ErrorKind::Other, failure))
    }
    fn decode(&self, input: &mut [u8], length: usize) -> io::Result<SharedString> {
        crate::native_android_util_charset_utils::from_modified_utf8_buffer(input, length)
            .map_err(|failure| io::Error::new(io::ErrorKind::Other, failure))
    }
}
extern "C" {
    fn native_platform_string_encoded_length(source: *const u16, length: usize) -> usize;
}

/// Original ArtFastDataInput with its selected UTF override.
pub type ArtFastDataInput<R> = FastDataInput<R, ArtUtf8>;
/// Original ArtFastDataOutput with its selected UTF override.
pub type ArtFastDataOutput<W> = FastDataOutput<W, ArtUtf8>;
/// Constructs ArtFastDataInput with its caller-selected buffer size.
pub fn input<R: crate::native_fast_data::Input>(
    input: R,
    buffer_size: usize,
) -> io::Result<ArtFastDataInput<R>> {
    FastDataInput::with_codec(input, buffer_size, ArtUtf8)
}
/// Obtains ArtFastDataInput with its original default buffer size.
pub fn obtain_input<R: crate::native_fast_data::Input>(source: R) -> io::Result<ArtFastDataInput<R>> {
    input(source, crate::native_fast_data::DEFAULT_BUFFER_SIZE)
}
/// Constructs ArtFastDataOutput with its caller-selected buffer size.
pub fn output<W: crate::native_fast_data::Output>(
    output: W,
    buffer_size: usize,
) -> io::Result<ArtFastDataOutput<W>> {
    FastDataOutput::with_codec(output, buffer_size, ArtUtf8)
}
/// Obtains ArtFastDataOutput with its original default buffer size.
pub fn obtain_output<W: crate::native_fast_data::Output>(
    destination: W,
) -> io::Result<ArtFastDataOutput<W>> {
    output(destination, crate::native_fast_data::DEFAULT_BUFFER_SIZE)
}
