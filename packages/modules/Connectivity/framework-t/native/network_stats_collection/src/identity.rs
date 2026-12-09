// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.net.NetworkIdentity and NetworkIdentitySet, not Collection-private keys.
use super::{Failure, Reader, Writer};
use native_network_template_client::{matches_poll_reference, IdentityView};
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

#[derive(Clone, Eq, PartialEq)]
pub(crate) struct Identity {
    pub network_type: i32,
    pub rat_type: i32,
    pub subscriber_id: Option<Vec<u16>>,
    pub wifi_network_key: Option<Vec<u16>>,
    pub roaming: bool,
    pub metered: bool,
    pub default_network: bool,
    pub oem_managed: i32,
    pub sub_id: i32,
}
fn string_hash(s: &[u16]) -> i32 {
    s.iter()
        .fold(0_i32, |h, &u| h.wrapping_mul(31).wrapping_add(u as i32))
}
fn optional_hash(s: &Option<Vec<u16>>) -> i32 {
    s.as_deref().map(string_hash).unwrap_or(0)
}
fn bool_hash(b: bool) -> i32 {
    if b {
        1231
    } else {
        1237
    }
}
impl Identity {
    pub(crate) fn java_hash(&self) -> i32 {
        let fields = [
            self.network_type,
            self.rat_type,
            optional_hash(&self.subscriber_id),
            optional_hash(&self.wifi_network_key),
            bool_hash(self.roaming),
            bool_hash(self.metered),
            bool_hash(self.default_network),
            self.oem_managed,
            self.sub_id,
        ];
        fields
            .iter()
            .fold(1_i32, |h, &v| h.wrapping_mul(31).wrapping_add(v))
    }
}

/// Original NetworkIdentitySet membership, held behind an opaque owner lease.
#[derive(Default)]
pub struct IdentitySet {
    // Original HashSet semantics: equality ignores order and duplicate add is a no-op.
    members: Vec<Identity>,
    generation: u64,
}
impl IdentitySet {
    pub(crate) fn add(&mut self, identity: Identity) -> Result<bool, Failure> {
        if self.members.contains(&identity) {
            Ok(false)
        } else {
            self.members
                .try_reserve(1)
                .map_err(|_| Failure::Allocation)?;
            self.members.push(identity);
            self.generation = self.generation.wrapping_add(1);
            Ok(true)
        }
    }
    pub(crate) fn hash(&self) -> i32 {
        self.members
            .iter()
            .fold(0_i32, |h, ident| h.wrapping_add(ident.java_hash()))
    }
    pub(crate) fn equals(&self, other: &Self) -> bool {
        self.members.len() == other.members.len()
            && self.members.iter().all(|item| other.members.contains(item))
    }
    pub(crate) fn any_matches(&self, template: *const c_void) -> Result<bool, Failure> {
        for member in &self.members {
            let view = IdentityView {
                network_type: member.network_type,
                rat_type: member.rat_type,
                subscriber_id: member.subscriber_id.as_deref(),
                wifi_network_key: member.wifi_network_key.as_deref(),
                roaming: member.roaming,
                metered: member.metered,
                default_network: member.default_network,
                oem_managed: member.oem_managed,
            };
            let matched = unsafe { matches_poll_reference(template, &view) }
                .map_err(|_| Failure::IllegalArgument("unsupported sampling template rule"))?;
            if matched {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(crate) fn read(input: &mut Reader) -> Result<Self, Failure> {
        // The original constructor accepts all version integers; each optional field is
        // gated only by >= comparisons, rather than a new strict version check.
        let version = input.i32()?;
        let size = input.i32()?;
        let mut result = Self::default();
        for _ in 0..size {
            if version <= 1 {
                let _ = input.i32()?;
            }
            let network_type = input.i32()?;
            let rat_type = input.i32()?;
            let subscriber_id = if input.u8()? != 0 {
                Some(input.utf()?)
            } else {
                None
            };
            let wifi_network_key = if version >= 3 {
                if input.u8()? != 0 {
                    Some(input.utf()?)
                } else {
                    None
                }
            } else {
                None
            };
            let roaming = if version >= 2 {
                input.u8()? != 0
            } else {
                false
            };
            let metered = if version >= 4 {
                input.u8()? != 0
            } else {
                network_type == 0
            };
            let default_network = if version >= 5 { input.u8()? != 0 } else { true };
            let oem_managed = if version >= 6 { input.i32()? } else { 0 };
            let sub_id = if version >= 7 { input.i32()? } else { -1 };
            result.add(Identity {
                network_type,
                rat_type,
                subscriber_id,
                wifi_network_key,
                roaming,
                metered,
                default_network,
                oem_managed,
                sub_id,
            })?;
        }
        Ok(result)
    }
    pub(crate) fn write_live(ident: &Arc<Mutex<Self>>, output: &mut Writer) -> Result<(), Failure> {
        output.i32(7)?;
        // These are separate Java evaluations. The stream may call back between the
        // version write, size query, size write and HashSet iterator creation.
        let size = ident.lock().unwrap().members.len();
        output.i32(size as i32)?;
        let state = ident.lock().unwrap();
        // Android HashSet (HashMap) walks buckets, with insertion order within a bucket.
        let mut capacity = 16_usize;
        while state.members.len() > capacity * 3 / 4 {
            capacity *= 2;
        }
        let mut indexes = Vec::new();
        indexes
            .try_reserve(state.members.len())
            .map_err(|_| Failure::Allocation)?;
        indexes.extend(0..state.members.len());
        indexes.sort_unstable_by_key(|&i| {
            let h = state.members[i].java_hash() as u32;
            (((h ^ (h >> 16)) as usize) & (capacity - 1), i)
        });
        let generation = state.generation;
        drop(state);
        for i in indexes {
            let value = {
                let state = ident.lock().unwrap();
                if state.generation != generation {
                    return Err(Failure::ConcurrentModification);
                }
                state.members[i].clone()
            };
            output.i32(value.network_type)?;
            output.i32(value.rat_type)?;
            write_optional(output, &value.subscriber_id)?;
            write_optional(output, &value.wifi_network_key)?;
            output.u8(u8::from(value.roaming))?;
            output.u8(u8::from(value.metered))?;
            output.u8(u8::from(value.default_network))?;
            output.i32(value.oem_managed)?;
            output.i32(value.sub_id)?;
        }
        Ok(())
    }
}
fn write_optional(output: &mut Writer, s: &Option<Vec<u16>>) -> Result<(), Failure> {
    match s {
        Some(units) => {
            output.u8(1)?;
            output.utf(units)
        }
        None => output.u8(0),
    }
}
