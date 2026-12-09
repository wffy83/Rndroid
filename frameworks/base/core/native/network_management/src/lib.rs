// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original INetworkManagementService wire, without a replacement service authority.

#[cfg(not(native_framework_libcore))]
extern crate self as native_network_management_client;

use binder::binder_impl::{
    Binder, BorrowedParcel, IBinderInternal, TransactionCode, FIRST_CALL_TRANSACTION,
};
use binder::{declare_binder_interface, FromIBinder, Interface, SpIBinder, Status, StatusCode};

mod observer;
pub use observer::{
    notify_observer, BaseNetworkObserver, BaseNetworkObserverLocal, ObserverComplete, ObserverEvent,
};
mod internal;
pub use internal::{
    publish_network_management_internal, NetworkManagementInternal, NetworkManagementInternalTable,
};

// Verified against API-34's existing Soong-generated INetworkManagementService.java.
const SET_UID_CLEARTEXT_NETWORK_POLICY: u32 = FIRST_CALL_TRANSACTION + 41;
const REGISTER_OBSERVER: u32 = FIRST_CALL_TRANSACTION;
const UNREGISTER_OBSERVER: u32 = FIRST_CALL_TRANSACTION + 1;
const SET_INTERFACE_QUOTA: u32 = FIRST_CALL_TRANSACTION + 33;
const REMOVE_INTERFACE_QUOTA: u32 = FIRST_CALL_TRANSACTION + 34;
const SET_UID_METERED_DENYLIST: u32 = FIRST_CALL_TRANSACTION + 38;
const SET_UID_METERED_ALLOWLIST: u32 = FIRST_CALL_TRANSACTION + 39;
const SET_DATA_SAVER: u32 = FIRST_CALL_TRANSACTION + 40;
const IS_BANDWIDTH_CONTROL_ENABLED: u32 = FIRST_CALL_TRANSACTION + 42;
const SET_FIREWALL_ENABLED: u32 = FIRST_CALL_TRANSACTION + 43;
const SET_FIREWALL_UID_RULE: u32 = FIRST_CALL_TRANSACTION + 46;
const SET_FIREWALL_UID_RULES: u32 = FIRST_CALL_TRANSACTION + 47;
const SET_FIREWALL_CHAIN_ENABLED: u32 = FIRST_CALL_TRANSACTION + 48;

/// Typed original wire contract; this client supplies no service implementation or state.
pub trait NetworkManagementPolicy: Interface {
    /// Original observer RemoteCallbackList registration, under NetworkStack permission.
    fn register_observer(&self, observer: SpIBinder) -> binder::Result<()>;
    /// Original observer unregister/death release.
    fn unregister_observer(&self, observer: SpIBinder) -> binder::Result<()>;
    /// Original quota write through netd before the NMS cache mutation.
    fn set_interface_quota(&self, interface: &str, bytes: i64) -> binder::Result<()>;
    /// Original quota removal through netd before the NMS cache mutation.
    fn remove_interface_quota(&self, interface: &str) -> binder::Result<()>;
    /// Original mQuotaLock→mRulesLock metered denylist edge via ConnectivityManager.
    fn set_uid_on_metered_network_denylist(&self, uid: i32, enabled: bool) -> binder::Result<()>;
    /// Original mQuotaLock→mRulesLock metered allowlist edge via ConnectivityManager.
    fn set_uid_on_metered_network_allowlist(&self, uid: i32, enabled: bool) -> binder::Result<()>;
    /// Original state-sensitive netd bandwidthEnableDataSaver result.
    fn set_data_saver_mode_enabled(&self, enabled: bool) -> binder::Result<bool>;
    /// Original synchronous setUidCleartextNetworkPolicy(uid, policy) transaction.
    fn set_uid_cleartext_network_policy(&self, uid: i32, policy: i32) -> binder::Result<()>;
    /// Original API-34 implementation always reports bandwidth control supported.
    fn is_bandwidth_control_enabled(&self) -> binder::Result<bool>;
    /// Original system-UID netd firewall type setter.
    fn set_firewall_enabled(&self, enabled: bool) -> binder::Result<()>;
    /// Original per-UID firewall rule transition.
    fn set_firewall_uid_rule(&self, chain: i32, uid: i32, rule: i32) -> binder::Result<()>;
    /// Original reverse-order per-chain rule replacement.
    fn set_firewall_uid_rules(&self, chain: i32, uids: &[i32], rules: &[i32])
        -> binder::Result<()>;
    /// Original child-chain enable, with state written before CM callback.
    fn set_firewall_chain_enabled(&self, chain: i32, enabled: bool) -> binder::Result<()>;
}
declare_binder_interface! {
    NetworkManagementPolicy["android.os.INetworkManagementService"] {
        native: BnNetworkManagementPolicy(on_transact),
        proxy: BpNetworkManagementPolicy,
    }
}
impl NetworkManagementPolicy for Binder<BnNetworkManagementPolicy> {
    fn register_observer(&self, observer: SpIBinder) -> binder::Result<()> {
        self.0.register_observer(observer)
    }
    fn unregister_observer(&self, observer: SpIBinder) -> binder::Result<()> {
        self.0.unregister_observer(observer)
    }
    fn set_interface_quota(&self, interface: &str, bytes: i64) -> binder::Result<()> {
        self.0.set_interface_quota(interface, bytes)
    }
    fn remove_interface_quota(&self, interface: &str) -> binder::Result<()> {
        self.0.remove_interface_quota(interface)
    }
    fn set_uid_on_metered_network_denylist(&self, uid: i32, enabled: bool) -> binder::Result<()> {
        self.0.set_uid_on_metered_network_denylist(uid, enabled)
    }
    fn set_uid_on_metered_network_allowlist(&self, uid: i32, enabled: bool) -> binder::Result<()> {
        self.0.set_uid_on_metered_network_allowlist(uid, enabled)
    }
    fn set_data_saver_mode_enabled(&self, enabled: bool) -> binder::Result<bool> {
        self.0.set_data_saver_mode_enabled(enabled)
    }
    fn set_uid_cleartext_network_policy(&self, uid: i32, policy: i32) -> binder::Result<()> {
        self.0.set_uid_cleartext_network_policy(uid, policy)
    }
    fn is_bandwidth_control_enabled(&self) -> binder::Result<bool> {
        self.0.is_bandwidth_control_enabled()
    }
    fn set_firewall_enabled(&self, enabled: bool) -> binder::Result<()> {
        self.0.set_firewall_enabled(enabled)
    }
    fn set_firewall_uid_rule(&self, chain: i32, uid: i32, rule: i32) -> binder::Result<()> {
        self.0.set_firewall_uid_rule(chain, uid, rule)
    }
    fn set_firewall_uid_rules(
        &self,
        chain: i32,
        uids: &[i32],
        rules: &[i32],
    ) -> binder::Result<()> {
        self.0.set_firewall_uid_rules(chain, uids, rules)
    }
    fn set_firewall_chain_enabled(&self, chain: i32, enabled: bool) -> binder::Result<()> {
        self.0.set_firewall_chain_enabled(chain, enabled)
    }
}
impl NetworkManagementPolicy for BpNetworkManagementPolicy {
    fn register_observer(&self, observer: SpIBinder) -> binder::Result<()> {
        self.call_void(REGISTER_OBSERVER, |data| data.write(&Some(observer)))
    }
    fn unregister_observer(&self, observer: SpIBinder) -> binder::Result<()> {
        self.call_void(UNREGISTER_OBSERVER, |data| data.write(&Some(observer)))
    }
    fn set_interface_quota(&self, interface: &str, bytes: i64) -> binder::Result<()> {
        self.call_void(SET_INTERFACE_QUOTA, |data| {
            data.write(interface)?;
            data.write(&bytes)
        })
    }
    fn remove_interface_quota(&self, interface: &str) -> binder::Result<()> {
        self.call_void(REMOVE_INTERFACE_QUOTA, |data| data.write(interface))
    }
    fn set_uid_on_metered_network_denylist(&self, uid: i32, enabled: bool) -> binder::Result<()> {
        self.call_void(SET_UID_METERED_DENYLIST, |data| {
            data.write(&uid)?;
            data.write(&enabled)
        })
    }
    fn set_uid_on_metered_network_allowlist(&self, uid: i32, enabled: bool) -> binder::Result<()> {
        self.call_void(SET_UID_METERED_ALLOWLIST, |data| {
            data.write(&uid)?;
            data.write(&enabled)
        })
    }
    fn set_data_saver_mode_enabled(&self, enabled: bool) -> binder::Result<bool> {
        self.call_bool(SET_DATA_SAVER, |data| data.write(&enabled))
    }
    fn set_uid_cleartext_network_policy(&self, uid: i32, policy: i32) -> binder::Result<()> {
        self.call_void(SET_UID_CLEARTEXT_NETWORK_POLICY, |data| {
            data.write(&uid)?;
            data.write(&policy)
        })
    }
    fn is_bandwidth_control_enabled(&self) -> binder::Result<bool> {
        self.call_bool(IS_BANDWIDTH_CONTROL_ENABLED, |_| Ok(()))
    }
    fn set_firewall_enabled(&self, enabled: bool) -> binder::Result<()> {
        self.call_void(SET_FIREWALL_ENABLED, |data| data.write(&enabled))
    }
    fn set_firewall_uid_rule(&self, chain: i32, uid: i32, rule: i32) -> binder::Result<()> {
        self.call_void(SET_FIREWALL_UID_RULE, |data| {
            data.write(&chain)?;
            data.write(&uid)?;
            data.write(&rule)
        })
    }
    fn set_firewall_uid_rules(
        &self,
        chain: i32,
        uids: &[i32],
        rules: &[i32],
    ) -> binder::Result<()> {
        self.call_void(SET_FIREWALL_UID_RULES, |data| {
            data.write(&chain)?;
            data.write(&uids.to_vec())?;
            data.write(&rules.to_vec())
        })
    }
    fn set_firewall_chain_enabled(&self, chain: i32, enabled: bool) -> binder::Result<()> {
        self.call_void(SET_FIREWALL_CHAIN_ENABLED, |data| {
            data.write(&chain)?;
            data.write(&enabled)
        })
    }
}
impl BpNetworkManagementPolicy {
    fn call_void(
        &self,
        code: u32,
        write: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<(), StatusCode>,
    ) -> binder::Result<()> {
        let reply = self.binder.transact(code, 0, |mut data| write(&mut data))?;
        let status: Status = reply.read()?;
        if status.is_ok() {
            Ok(())
        } else {
            Err(status)
        }
    }
    fn call_bool(
        &self,
        code: u32,
        write: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<(), StatusCode>,
    ) -> binder::Result<bool> {
        let reply = self.binder.transact(code, 0, |mut data| write(&mut data))?;
        let status: Status = reply.read()?;
        if status.is_ok() {
            reply.read().map_err(Status::from)
        } else {
            Err(status)
        }
    }
}
fn no_trailing(data: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
    if data.get_data_position() == data.get_data_size() {
        Ok(())
    } else {
        Err(StatusCode::BAD_VALUE)
    }
}
fn write_void(
    reply: &mut BorrowedParcel<'_>,
    result: binder::Result<()>,
) -> Result<(), StatusCode> {
    reply.write(&result.err().unwrap_or_else(Status::ok))
}
fn write_bool(
    reply: &mut BorrowedParcel<'_>,
    result: binder::Result<bool>,
) -> Result<(), StatusCode> {
    match result {
        Ok(value) => {
            reply.write(&Status::ok())?;
            reply.write(&value)
        }
        Err(error) => reply.write(&error),
    }
}
fn on_transact(
    service: &dyn NetworkManagementPolicy,
    code: TransactionCode,
    data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    match code {
        REGISTER_OBSERVER | UNREGISTER_OBSERVER => {
            let observer: Option<SpIBinder> = data.read()?;
            no_trailing(data)?;
            let Some(observer) = observer else { return Err(StatusCode::UNEXPECTED_NULL); };
            if code == REGISTER_OBSERVER {
                write_void(reply, service.register_observer(observer))
            } else {
                write_void(reply, service.unregister_observer(observer))
            }
        }
        SET_INTERFACE_QUOTA => {
            let interface: String = data.read()?;
            let bytes = data.read()?;
            no_trailing(data)?;
            write_void(reply, service.set_interface_quota(&interface, bytes))
        }
        REMOVE_INTERFACE_QUOTA => {
            let interface: String = data.read()?;
            no_trailing(data)?;
            write_void(reply, service.remove_interface_quota(&interface))
        }
        SET_UID_METERED_DENYLIST | SET_UID_METERED_ALLOWLIST => {
            let uid = data.read()?;
            let enabled = data.read()?;
            no_trailing(data)?;
            if code == SET_UID_METERED_DENYLIST {
                write_void(
                    reply,
                    service.set_uid_on_metered_network_denylist(uid, enabled),
                )
            } else {
                write_void(
                    reply,
                    service.set_uid_on_metered_network_allowlist(uid, enabled),
                )
            }
        }
        SET_DATA_SAVER => {
            let enabled = data.read()?;
            no_trailing(data)?;
            write_bool(reply, service.set_data_saver_mode_enabled(enabled))
        }
        SET_UID_CLEARTEXT_NETWORK_POLICY => {
            let uid = data.read()?;
            let policy = data.read()?;
            no_trailing(data)?;
            write_void(reply, service.set_uid_cleartext_network_policy(uid, policy))
        }
        IS_BANDWIDTH_CONTROL_ENABLED => {
            no_trailing(data)?;
            write_bool(reply, service.is_bandwidth_control_enabled())
        }
        SET_FIREWALL_ENABLED => {
            let enabled = data.read()?;
            no_trailing(data)?;
            write_void(reply, service.set_firewall_enabled(enabled))
        }
        SET_FIREWALL_UID_RULE => {
            let chain = data.read()?;
            let uid = data.read()?;
            let rule = data.read()?;
            no_trailing(data)?;
            write_void(reply, service.set_firewall_uid_rule(chain, uid, rule))
        }
        SET_FIREWALL_UID_RULES => {
            let chain = data.read()?;
            let uids: Vec<i32> = data.read()?;
            let rules: Vec<i32> = data.read()?;
            no_trailing(data)?;
            write_void(reply, service.set_firewall_uid_rules(chain, &uids, &rules))
        }
        SET_FIREWALL_CHAIN_ENABLED => {
            let chain = data.read()?;
            let enabled = data.read()?;
            no_trailing(data)?;
            write_void(reply, service.set_firewall_chain_enabled(chain, enabled))
        }
        _ => Err(StatusCode::UNKNOWN_TRANSACTION),
    }
}

/// Preserve the caller's Binder identity. NMS, not this client, owns permission checks,
/// equal-policy suppression, deferred policies and ACCEPT between non-ACCEPT replacements.
pub fn set_uid_cleartext_network_policy(
    service: SpIBinder,
    uid: i32,
    policy: i32,
) -> binder::Result<()> {
    <dyn NetworkManagementPolicy>::try_from(service)?.set_uid_cleartext_network_policy(uid, policy)
}
