// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.content.pm.Signature's original mSignature/toByteArray value facet.
//!
//! This is a borrowed read-only view of bytes already owned by the actual
//! Signature or Package certificate allocation. No certificate parsing, public
//! key, flags, Java object identity, or X.509 owner is introduced here.

/// - bytes / borrow / exact original signature bytes / this synchronous call.
///
/// PackageUtils only reads the original toByteArray copy. Borrowing the immutable
/// original bytes removes that unobservable intermediate copy; it neither exposes
/// writable bytes nor changes the certificate allocation's owner or lifetime.
#[derive(Clone, Copy)]
pub struct SignatureBytes<'a> {
    bytes: &'a [u8],
}
impl<'a> SignatureBytes<'a> {
    /// Supplied by the original Signature/Package owner, without normalization.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }
    /// The exact bytes returned by the original toByteArray operation.
    pub fn as_bytes(self) -> &'a [u8] {
        self.bytes
    }
}
