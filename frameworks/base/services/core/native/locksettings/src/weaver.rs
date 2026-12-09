// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SyntheticPasswordManager's AIDL Weaver provider and on-disk slot references.
use super::{crypto, Secret, SpUnlockError, SyntheticPasswordManager};
use android_hardware_weaver::aidl::android::hardware::weaver::{
    IWeaver::IWeaver, WeaverReadStatus::WeaverReadStatus,
};
use binder::{binder_impl::IBinderInternal, FromIBinder, Strong};
use native_framework::{
    native_binder_failure_sdk::status_to_callback_failure,
    native_framework_service_manager as services,
    native_handler_runtime::CallbackFailure,
};
use std::collections::BTreeSet;
use std::sync::Arc;

const SERVICE: &str = "android.hardware.weaver.IWeaver/default";
pub(super) const STATE: &str = "weaver";
const VERSION: u8 = 1;

extern "C" { fn native_lss_hidl_weaver_transport() -> i32; }

pub(super) struct Weaver {
    hal: Strong<dyn IWeaver>,
    slots: i32,
    key_size: usize,
    value_size: usize,
}

pub(super) enum Verification {
    Verified(Secret),
    Retry(i32),
    Rejected,
}

fn binder_failure(error: binder::Status) -> SpUnlockError {
    SpUnlockError::Original(status_to_callback_failure(error))
}

fn personalized_hash(label: &[u8], data: &[u8]) -> Result<Secret, SpUnlockError> {
    let mut digest = crypto::personalized_hash(label, data).map_err(SpUnlockError::Crypto)?;
    let secret = Secret::new(digest.to_vec());
    for byte in &mut digest {
        unsafe { std::ptr::write_volatile(byte, 0); }
    }
    Ok(secret)
}

impl Weaver {
    fn connect() -> Result<Option<Self>, SpUnlockError> {
        let Some(binder) = services::wait_for_declared_service(SERVICE)
            .map_err(|error| SpUnlockError::Original(CallbackFailure::new(error)))? else {
            return match unsafe { native_lss_hidl_weaver_transport() } {
                0 => Ok(None),
                1 => Err(SpUnlockError::Pending("HIDL Weaver protector")),
                _ => Err(SpUnlockError::Missing("Weaver HIDL service discovery")),
            };
        };
        let hal = <dyn IWeaver>::try_from(binder).map_err(|error|
            binder_failure(binder::Status::from(error)))?;
        let config = hal.getConfig().map_err(binder_failure)?;
        if config.slots <= 0 || !(1..=64).contains(&config.keySize) || config.valueSize <= 0 {
            return Err(SpUnlockError::Malformed("invalid Weaver config"));
        }
        Ok(Some(Self {
            hal, slots: config.slots, key_size: config.keySize as usize,
            value_size: config.valueSize as usize,
        }))
    }

    fn valid_slot(&self, slot: i32) -> Result<(), SpUnlockError> {
        if (0..self.slots).contains(&slot) { Ok(()) }
        else { Err(SpUnlockError::Malformed("invalid Weaver slot")) }
    }

    fn write(&self, slot: i32, key: &[u8]) -> Result<Secret, SpUnlockError> {
        self.valid_slot(slot)?;
        let value = Secret::random(self.value_size).map_err(SpUnlockError::Crypto)?;
        self.hal.write(slot, key, value.bytes()).map_err(binder_failure)?;
        Ok(value)
    }

    fn enroll(&self, slot: i32, stretched: &Secret) -> Result<Secret, SpUnlockError> {
        let key = personalized_hash(b"weaver-key", stretched.bytes())?;
        self.write(slot, &key.bytes()[..self.key_size])
    }

    pub(super) fn erase(&self, slot: i32) -> Result<(), SpUnlockError> {
        self.write(slot, &[0; 64][..self.key_size]).map(drop)
    }

    fn verify(&self, slot: i32, stretched: &Secret) -> Result<Verification, SpUnlockError> {
        self.valid_slot(slot)?;
        let key = personalized_hash(b"weaver-key", stretched.bytes())?;
        let response = match self.hal.read(slot, &key.bytes()[..self.key_size]) {
            Ok(response) => response,
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error)
                || error.exception_code() == binder::ExceptionCode::SERVICE_SPECIFIC => {
                return Ok(Verification::Rejected);
            }
            Err(error) => return Err(binder_failure(error)),
        };
        let value = Secret::new(response.value);
        match response.status {
            WeaverReadStatus::OK if value.bytes().len() == self.value_size => Ok(Verification::Verified(value)),
            WeaverReadStatus::OK => Err(SpUnlockError::Malformed("invalid Weaver response secret length")),
            WeaverReadStatus::THROTTLE | WeaverReadStatus::INCORRECT_KEY if
                response.status == WeaverReadStatus::THROTTLE || response.timeout != 0 => {
                Ok(Verification::Retry(i32::try_from(response.timeout).ok()
                    .filter(|timeout| *timeout >= 0).unwrap_or(i32::MAX)))
            }
            _ => Ok(Verification::Rejected),
        }
    }
}

pub(super) fn slot_record(slot: i32) -> [u8; 5] {
    let mut record = [VERSION; 5];
    record[1..].copy_from_slice(&slot.to_be_bytes());
    record
}

fn parse_slot(record: &[u8]) -> Result<i32, SpUnlockError> {
    let [VERSION, a, b, c, d] = record else {
        return Err(SpUnlockError::Malformed("invalid Weaver slot record"));
    };
    let slot = i32::from_be_bytes([*a, *b, *c, *d]);
    if slot < 0 { return Err(SpUnlockError::Malformed("negative Weaver slot")); }
    Ok(slot)
}

pub(super) fn protector_secret(stretched: &Secret, value: &Secret) -> Result<Secret, SpUnlockError> {
    let digest = personalized_hash(b"weaver-pwd", value.bytes())?;
    let mut secret = Secret::new(Vec::with_capacity(stretched.bytes().len() + digest.bytes().len()));
    secret.extend_from_slice(stretched.bytes());
    secret.extend_from_slice(digest.bytes());
    Ok(secret)
}

impl SyntheticPasswordManager {
    pub(super) fn weaver(&self) -> Result<Option<Arc<Weaver>>, SpUnlockError> {
        let mut cached = self.weaver.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(weaver) = cached.as_ref().filter(|weaver| weaver.hal.as_binder().is_binder_alive()) {
            return Ok(Some(Arc::clone(weaver)));
        }
        *cached = Weaver::connect()?.map(Arc::new);
        Ok(cached.clone())
    }

    fn configured_slots(&self) -> Result<BTreeSet<i32>, SpUnlockError> {
        let users = self._user_manager.as_ref().ok_or(SpUnlockError::Missing("Weaver UserManager"))?
            .users().map_err(binder_failure)?;
        let mut used = BTreeSet::new();
        for user in users {
            for record in self._storage.weaver_slot_records(user.id).map_err(SpUnlockError::Original)? {
                used.insert(parse_slot(&record)?);
            }
        }
        Ok(used)
    }

    pub(super) fn enroll_weaver(&self, weaver: &Weaver, stretched: &Secret)
        -> Result<(i32, Secret), SpUnlockError> {
        // AOSP also protects a pre-provisioning FRP slot. The original owner is
        // absent in this demo profile. Do not allocate over it on other profiles.
        if services::get_service("persistent_data_block")
            .map_err(|error| SpUnlockError::Original(CallbackFailure::new(error)))?.is_some() {
            return Err(SpUnlockError::Pending("Weaver FRP slot reservation"));
        }
        let active = self.configured_slots()?;
        let frp = crate::persistent_data_block_weaver_reservation::reserved_weaver_slot()
            .map_err(SpUnlockError::Original)?;
        let slot = self.password_slots.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .reserve(&active, frp, weaver.slots).map_err(SpUnlockError::Original)?;
        match weaver.enroll(slot, stretched) {
            Ok(value) => Ok((slot, value)),
            Err(error) => {
                self.discard_weaver_slot(weaver, slot);
                Err(error)
            }
        }
    }

    pub(super) fn discard_weaver_slot(&self, weaver: &Weaver, slot: i32) {
        let result = weaver.erase(slot).and_then(|()|
            self.password_slots.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .release(slot).map_err(SpUnlockError::Original));
        if let Err(error) = result {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM, "SyntheticPasswordManager",
                &format!("Failed to erase or release Weaver slot {slot}: {error}"));
        }
    }

    pub(super) fn verify_weaver(&self, user: i32, protector: i64, stretched: &Secret)
        -> Result<Option<Verification>, SpUnlockError> {
        let Some(record) = self._storage.read_weaver_slot_record(user, protector)
            .map_err(SpUnlockError::Original)? else { return Ok(None); };
        let slot = parse_slot(&record)?;
        let Some(weaver) = self.weaver()? else { return Ok(Some(Verification::Rejected)); };
        weaver.verify(slot, stretched).map(Some)
    }
}
