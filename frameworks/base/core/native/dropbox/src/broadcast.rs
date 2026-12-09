// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DropBoxManager ENTRY_ADDED field projection. AMS only selects this action's codec;
//! BundleMerger, not DropBox or AMS, owns the configurable scalar merge rules.

#[cfg(not(native_framework_libcore))]
extern crate self as native_dropbox_broadcast_payload;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle_merger;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::Parcel;
use crate::native_bundle_merger::{merge, BundleMerger, Scalar};

/// Original protected action, also identifying this owner-specific Native payload schema.
pub const ACTION_ENTRY_ADDED: &str = "android.intent.action.DROPBOX_ENTRY_ADDED";

/// The three original keys always exist; None means a null field, not an absent extras Bundle.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EntryAdded {
    /// EXTRA_TAG String, preserving UTF-16 code units.
    pub tag: Option<Vec<u16>>,
    /// EXTRA_TIME Long.
    pub time: Option<i64>,
    /// EXTRA_DROPPED_COUNT Integer.
    pub dropped_count: Option<i32>,
}

impl EntryAdded {
    /// Original DropBoxManagerService.createIntent fields.
    pub fn new(tag: &str, time: i64, dropped_count: i32) -> Self {
        Self {
            tag: Some(tag.to_utf16_vec()),
            time: Some(time),
            dropped_count: Some(dropped_count),
        }
    }
    /// Owner-specific Binder payload; it is not the Java Bundle representation.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let mut parcel = Parcel::new();
        let encode = |parcel: &mut Parcel| -> Result<(), binder::StatusCode> {
            parcel.write(&self.tag.is_some())?;
            if let Some(tag) = self.tag.as_ref() {
                parcel.write(tag)?;
            }
            parcel.write(&self.time.is_some())?;
            if let Some(time) = self.time {
                parcel.write(&time)?;
            }
            parcel.write(&self.dropped_count.is_some())?;
            if let Some(count) = self.dropped_count {
                parcel.write(&count)?;
            }
            Ok(())
        };
        encode(&mut parcel).map_err(|error| format!("DropBox ENTRY_ADDED encoding: {error:?}"))?;
        parcel
            .marshal()
            .map_err(|error| format!("DropBox ENTRY_ADDED marshal: {error:?}"))
    }
    /// Decodes only this action's fields, rejecting malformed or trailing data.
    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        let parcel = Parcel::unmarshal(bytes)
            .map_err(|error| format!("DropBox ENTRY_ADDED unmarshal: {error:?}"))?;
        let decode = || -> Result<Self, binder::StatusCode> {
            Ok(Self {
                tag: if parcel.read::<bool>()? {
                    Some(parcel.read()?)
                } else {
                    None
                },
                time: if parcel.read::<bool>()? {
                    Some(parcel.read()?)
                } else {
                    None
                },
                dropped_count: if parcel.read::<bool>()? {
                    Some(parcel.read()?)
                } else {
                    None
                },
            })
        };
        let result = decode().map_err(|error| format!("DropBox ENTRY_ADDED decode: {error:?}"))?;
        if parcel.get_data_position() != parcel.get_data_size() {
            return Err("DropBox ENTRY_ADDED trailing payload".to_owned());
        }
        Ok(result)
    }
    /// Original Intent.mergeExtras: new payload is first, older queued payload is last.
    /// On a field exception BundleMerger keeps the already copied last value and logs it.
    pub fn merge_wire(rules: &BundleMerger, first: &[u8], last: &[u8]) -> Result<Vec<u8>, String> {
        let first = Self::decode(first)?;
        let last = Self::decode(last)?;
        fn field(rules: &BundleMerger, key: &str, first: Scalar, last: Scalar) -> Scalar {
            let strategy = rules.get_merge_strategy(&key.to_utf16_vec());
            match merge(strategy, &first, &last) {
                Ok(value) => value,
                Err(error) => {
                    fn text(value: &Scalar) -> String {
                        match value {
                            Scalar::Null => "null".to_owned(),
                            Scalar::String(value) => String::from_utf16_lossy(value),
                            Scalar::Int(value) => value.to_string(),
                            Scalar::Long(value) => value.to_string(),
                        }
                    }
                    crate::native_log_output::warning(crate::native_log_output::MAIN, "BundleMerger", &format!(
                        "Failed to merge key {key} with {} and {} using strategy {strategy}: {error:?}",
                        text(&first), text(&last)));
                    last
                }
            }
        }
        // Original conflicting-key ArraySet order (signed String hashes) for these three keys.
        let mut fields = [
            (
                "tag",
                first.tag.map_or(Scalar::Null, Scalar::String),
                last.tag.map_or(Scalar::Null, Scalar::String),
            ),
            (
                "time",
                first.time.map_or(Scalar::Null, Scalar::Long),
                last.time.map_or(Scalar::Null, Scalar::Long),
            ),
            (
                "android.os.extra.DROPPED_COUNT",
                first.dropped_count.map_or(Scalar::Null, Scalar::Int),
                last.dropped_count.map_or(Scalar::Null, Scalar::Int),
            ),
        ];
        fields.sort_by_key(|(key, _, _)| {
            key.encode_utf16().fold(0_i32, |hash, unit| {
                hash.wrapping_mul(31).wrapping_add(i32::from(unit))
            })
        });
        let mut result = Self {
            tag: None,
            time: None,
            dropped_count: None,
        };
        for (key, first, last) in fields {
            match (key, field(rules, key, first, last)) {
                (_, Scalar::Null) => (),
                ("tag", Scalar::String(value)) => result.tag = Some(value),
                ("time", Scalar::Long(value)) => result.time = Some(value),
                ("android.os.extra.DROPPED_COUNT", Scalar::Int(value)) => {
                    result.dropped_count = Some(value)
                }
                _ => unreachable!("BundleMerger changed a field's value type"),
            }
        }
        result.encode()
    }
}
