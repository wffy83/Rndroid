// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

use std::ffi::c_ulong;
use std::fmt;

/// BoringSSL rejected the original Conscrypt SecureRandom request.
#[derive(Debug)]
pub struct RandomUuidError(pub(super) c_ulong);

impl fmt::Display for RandomUuidError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "UUID.randomUUID RAND_bytes failed: BoringSSL error 0x{:x}", self.0)
    }
}

impl std::error::Error for RandomUuidError {}
