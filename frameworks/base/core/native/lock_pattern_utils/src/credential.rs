// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original LockscreenCredential parcel representation with immediate byte cleanup.

use binder::binder_impl::{BorrowedParcel, UnstructuredParcelable};
use binder::StatusCode;
use zeroize::Zeroizing;

/// Original typed credential with owned bytes wiped when the parcel value is released.
pub struct LockscreenCredential {
    kind: i32,
    secret: Zeroizing<Vec<u8>>,
}

impl LockscreenCredential {
    /// Takes ownership of the credential byte array without copying it.
    pub fn new(kind: i32, bytes: Vec<u8>) -> Self {
        Self { kind, secret: Zeroizing::new(bytes) }
    }

    /// Original lockscreen credential type.
    pub fn kind(&self) -> i32 { self.kind }
    /// Borrows the credential only for the current verification or write.
    pub fn bytes(&self) -> &[u8] { &self.secret }
}

impl UnstructuredParcelable for LockscreenCredential {
    fn write_to_parcel(&self, parcel: &mut BorrowedParcel) -> Result<(), StatusCode> {
        parcel.write(&self.kind)?;
        parcel.write(self.bytes())
    }

    fn from_parcel(parcel: &BorrowedParcel) -> Result<Self, StatusCode> {
        let kind = parcel.read::<i32>()?;
        let bytes = parcel.read::<Vec<u8>>()?;
        Ok(Self::new(kind, bytes))
    }
}

binder::impl_deserialize_for_unstructured_parcelable!(LockscreenCredential);
binder::impl_serialize_for_unstructured_parcelable!(LockscreenCredential);
