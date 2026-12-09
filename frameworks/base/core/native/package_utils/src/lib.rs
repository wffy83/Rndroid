// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/PackageUtils.java
//   Copyright (C) 2016 The Android Open Source Project

//! frameworks/base/core/java/android/util/PackageUtils.java, all original members.
//!
//! Stateless functions replace the private-constructor utility class. Inputs and
//! caller-owned buffers are synchronous borrows, outputs move to the caller;
//! there are no retained references, callbacks, locks, registrations, or statics.
//! SHA-256 belongs to Core's fixed capability and the existing shared libcrypto;
//! low-RAM classification belongs to the same shared ActivityManager owner.
//!
//! Local lifetime differences: the temporary Signature.toByteArray copy is a
//! read-only borrow of the same bytes; no writable array escapes. A large-file
//! stream now retires in its Core owner's last-reference cleanup at function exit,
//! rather than eventual Java finalization. This affects only this method's private
//! stream/FD, including failure exits; the original cleanup/error reporting remains
//! in FileInputStream. No returned digest or caller buffer keeps that stream alive.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_oj::native_file_input_stream::{Error as FileError, FileInputStream};
use native_handler_runtime::CallbackFailure;
pub use crate::native_signature_bytes::SignatureBytes;
use openssl::sha::{sha256, Sha256};
use std::borrow::Cow;

const LOW_RAM_BUFFER_SIZE_BYTES: usize = 1_000;
const HIGH_RAM_BUFFER_SIZE_BYTES: usize = 1_000_000;

fn null_array() -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(
        &"Attempt to get length of null array"
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
fn null_signature() -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(
        &"Attempt to invoke virtual method 'byte[] android.content.pm.Signature.toByteArray()' on a null object reference"
            .encode_utf16().collect::<Vec<_>>(),
    ))
}

fn reserve<T>(out: &mut Vec<T>, additional: usize) -> Result<(), CallbackFailure> {
    out.try_reserve(additional)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())
}

/// Original computeSha256DigestBytes. The packaged fixed SHA256 service exists;
/// unlike a dynamic provider lookup, this cannot manufacture NoSuchAlgorithmException.
pub fn compute_sha256_digest_bytes(data: Option<&[u8]>) -> Result<[u8; 32], CallbackFailure> {
    let data = data.ok_or_else(null_array)?;
    Ok(sha256_digest_bytes(data))
}

/// The same fixed operation for original Native consumers whose byte borrow
/// cannot be null. It has no provider/object allocation or Java error wrapper.
pub fn sha256_digest_bytes(data: &[u8]) -> [u8; 32] {
    sha256(data)
}

/// Original computeSha256Digest(byte[]), uppercase without a separator.
pub fn compute_sha256_digest(data: Option<&[u8]>) -> Result<Vec<u16>, CallbackFailure> {
    compute_sha256_digest_with_separator(data, None)
}

/// Original computeSha256Digest(byte[], String); separators are arbitrary UTF-16.
pub fn compute_sha256_digest_with_separator(
    data: Option<&[u8]>,
    separator: Option<&[u16]>,
) -> Result<Vec<u16>, CallbackFailure> {
    encode(&compute_sha256_digest_bytes(data)?, separator, true)
}

fn encode(
    bytes: &[u8; 32],
    separator: Option<&[u16]>,
    upper: bool,
) -> Result<Vec<u16>, CallbackFailure> {
    // HexDump is the existing shared implementation; no second hex engine/table.
    let hex = crate::native_hex_dump::to_hex_string_case(Some(bytes), upper)?;
    let mut output = Vec::new();
    let separator_size = separator
        .map_or(Some(0), |s| s.len().checked_mul(31))
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let size = 64usize
        .checked_add(separator_size)
        .filter(|length| *length <= i32::MAX as usize)
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    reserve(&mut output, size)?;
    for (index, pair) in hex.as_bytes().chunks_exact(2).enumerate() {
        if index != 0 {
            if let Some(separator) = separator {
                output.extend_from_slice(separator);
            }
        }
        output.extend(pair.iter().map(|byte| u16::from(*byte)));
    }
    Ok(output)
}

/// Original computeSignaturesSha256Digests(Signature[]), preserving input order.
pub fn compute_signatures_sha256_digests(
    signatures: Option<&[Option<SignatureBytes<'_>>]>,
) -> Result<Vec<Option<Vec<u16>>>, CallbackFailure> {
    compute_signatures_sha256_digests_with_separator(signatures, None)
}

/// Original separator overload; a null array/member throws at the original dereference.
pub fn compute_signatures_sha256_digests_with_separator(
    signatures: Option<&[Option<SignatureBytes<'_>>]>,
    separator: Option<&[u16]>,
) -> Result<Vec<Option<Vec<u16>>>, CallbackFailure> {
    let signatures = signatures.ok_or_else(null_array)?;
    let mut digests = Vec::new();
    reserve(&mut digests, signatures.len())?;
    for signature in signatures {
        let signature = signature.ok_or_else(null_signature)?;
        digests.push(Some(compute_sha256_digest_with_separator(
            Some(signature.as_bytes()),
            separator,
        )?));
    }
    Ok(digests)
}

/// Original Signature[] aggregate: one signature shortcuts; all others use sorted hex strings.
pub fn compute_signatures_sha256_digest(
    signatures: Option<&[Option<SignatureBytes<'_>>]>,
) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let signatures = signatures.ok_or_else(null_array)?;
    if let [signature] = signatures {
        let signature = signature.ok_or_else(null_signature)?;
        return compute_sha256_digest(Some(signature.as_bytes())).map(Some);
    }
    let mut digests = compute_signatures_sha256_digests(Some(signatures))?;
    // This branch has zero or multiple elements, so its aggregate is newly owned.
    // The String[] single-element borrow below never crosses this temporary array.
    compute_signatures_sha256_digest_strings(Some(&mut digests))
        .map(|digest| digest.map(Cow::into_owned))
}

/// Original String[] aggregate. Mutates the caller's array with the original
/// UTF-16 natural sort, including its committed failure prefix for null members.
/// A sole element is returned verbatim, even null; zero elements hash empty bytes.
/// The sole nonnull element is a borrow of that same immutable data: no copy or
/// allocation-failure point is introduced into the original early-return branch.
pub fn compute_signatures_sha256_digest_strings<'a>(
    digests: Option<&'a mut [Option<Vec<u16>>]>,
) -> Result<Option<Cow<'a, [u16]>>, CallbackFailure> {
    let digests = digests.ok_or_else(null_array)?;
    if let [digest] = digests {
        return Ok(digest.as_deref().map(Cow::Borrowed));
    }
    native_core_oj::native_arrays::sort_nullable_strings(digests)?;
    let mut bytes = Vec::new();
    for digest in digests {
        let digest = digest
            .as_deref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Android's default charset is UTF-8, with isolated UTF-16 surrogates
        // replaced by '?', using the original shared CharsetUtils codec.
        let encoded =
            native_core_libart::native_charset_utils::to_utf8_bytes(digest).map_err(|error| {
                let cause = error.into_cause();
                unsafe {
                    CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                        error: native_thread_abi::Failure {
                            payload: cause.context,
                            destroy: cause.release,
                            describe: cause.describe,
                        },
                        thread_death: cause.readout.operations.thread_death,
                        print_stack: cause.print_stack,
                        readout: cause.readout,
                    })
                }
            })?;
        reserve(&mut bytes, encoded.len())?;
        bytes.extend_from_slice(&encoded);
    }
    compute_sha256_digest(Some(&bytes)).map(|digest| Some(Cow::Owned(digest)))
}

/// Original createLargeFileBuffer. No duplicate low-RAM property/policy cache.
pub fn create_large_file_buffer() -> Result<Vec<u8>, CallbackFailure> {
    let size = if crate::native_activity_manager_framework::is_low_ram_device_static()? {
        LOW_RAM_BUFFER_SIZE_BYTES
    } else {
        HIGH_RAM_BUFFER_SIZE_BYTES
    };
    let mut buffer = Vec::new();
    reserve(&mut buffer, size)?;
    buffer.resize(size, 0);
    Ok(buffer)
}

fn file_failure(error: FileError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
fn catch_file_error(error: FileError) -> Result<Option<[u8; 32]>, CallbackFailure> {
    let io = error.is_io();
    let original = file_failure(error);
    if !io {
        return Err(original);
    }
    // Original IOException.printStackTrace can itself fail; do not turn that into null.
    native_throwable_sdk::print_callback_failure(&original)?;
    Ok(None)
}

/// Original computeSha256DigestForLargeFileAsBytes. FileInputStream retains its
/// actual pathname validation, policy checks, IO producer errors, cursor and FD.
pub fn compute_sha256_digest_for_large_file_as_bytes(
    path: Option<&[u16]>,
    buffer: Option<&mut [u8]>,
) -> Result<Option<[u8; 32]>, CallbackFailure> {
    let mut digest = Sha256::new();
    let path = path.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let stream = match FileInputStream::open(path) {
        Ok(stream) => stream,
        Err(error) => return catch_file_error(error),
    };
    // The original opens the pathname before read(null) dereferences its buffer.
    let buffer = buffer.ok_or_else(null_array)?;
    loop {
        match stream.read(buffer) {
            Ok(-1) => break,
            Ok(count) => digest.update(&buffer[..count as usize]),
            Err(error) => return catch_file_error(error),
        }
        // An empty supplied buffer keeps returning zero, as in the original loop.
    }
    Ok(Some(digest.finish()))
}

/// Original no-separator file overload: lowercase, unlike the byte[] overload.
pub fn compute_sha256_digest_for_large_file(
    path: Option<&[u16]>,
    buffer: Option<&mut [u8]>,
) -> Result<Vec<u16>, CallbackFailure> {
    compute_sha256_digest_for_large_file_with_separator(path, buffer, None)
}

/// Original file separator overload: uppercase pairs when a separator is supplied.
/// IOException first prints/returns null above, then this wrapper dereferences null
/// in HexEncoding/result.length and throws NPE; it never fabricates an empty digest.
pub fn compute_sha256_digest_for_large_file_with_separator(
    path: Option<&[u16]>,
    buffer: Option<&mut [u8]>,
    separator: Option<&[u16]>,
) -> Result<Vec<u16>, CallbackFailure> {
    let digest =
        compute_sha256_digest_for_large_file_as_bytes(path, buffer)?.ok_or_else(null_array)?;
    encode(&digest, separator, separator.is_some())
}
