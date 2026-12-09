// Copyright (C) 2007 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/DataUnit.java.
/// Original eight value constants. No per-process state or reference fields.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum DataUnit {
    /// SI kilobytes.
    Kilobytes,
    /// SI megabytes.
    Megabytes,
    /// SI gigabytes.
    Gigabytes,
    /// SI terabytes.
    Terabytes,
    /// IEC kibibytes.
    Kibibytes,
    /// IEC mebibytes.
    Mebibytes,
    /// IEC gibibytes.
    Gibibytes,
    /// IEC tebibytes.
    Tebibytes,
}
impl DataUnit {
    /// Original multiplication wraps as a Java long; it does not saturate.
    pub fn to_bytes(self,value:i64)->i64{value.wrapping_mul(match self{
        Self::Kilobytes=>1_000,Self::Megabytes=>1_000_000,Self::Gigabytes=>1_000_000_000,
        Self::Terabytes=>1_000_000_000_000,Self::Kibibytes=>1_024,Self::Mebibytes=>1_048_576,
        Self::Gibibytes=>1_073_741_824,Self::Tebibytes=>1_099_511_627_776,
    })}
}
