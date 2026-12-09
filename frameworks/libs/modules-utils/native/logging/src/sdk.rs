// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless constructor view of Frame's actual original InstanceIdSequence.
use native_application_abi::{Reference, SharedReference};
/// No APP-owned range, SecureRandom state or second BoringSSL owner.
#[derive(Clone)]
pub struct InstanceIdSequence(SharedReference);
impl InstanceIdSequence {
    /// Original constructor; no seed or random generation is eagerly performed.
    pub fn new(maximum: i32) -> Self {
        extern "C" { fn native_instance_id_sequence_sdk_new(maximum: i32, output: *mut SharedReference); }
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe { native_instance_id_sequence_sdk_new(maximum, output.as_mut_ptr()); Self(output.assume_init()) }
    }
    /// Same original constructor-issued object identity/lease.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
