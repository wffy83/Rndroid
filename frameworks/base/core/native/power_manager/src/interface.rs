// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IPowerManager protocol/types. PMS remains the sole authority; local asInterface
//! calls use the same Binder service object, not a second LocalService/query authority.
#![allow(missing_docs, clippy::too_many_arguments)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_power_manager_interface;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_power_manager_values;

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{declare_binder_interface, Interface, SpIBinder, Status, StatusCode};
use binder::unstable_api::AsNative;
use native_binder_death::proxy;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use crate::native_parcel_owner::parcel::Parcel;
pub use crate::native_power_manager_values::PowerSaveState;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct WorkSourceEntry {
    pub uid: u32,
    pub package_name: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkChainNode {
    pub uid: u32,
    pub tag: Option<String>,
}

/// Original WorkChain's size and complete backing arrays. Array tails participate in equals
/// and Parcel transport even though attribution uses only the first active node.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkChain {
    pub size: i32,
    pub uids: Vec<i32>,
    pub tags: Vec<Option<String>>,
}

impl WorkChain {
    /// Original WorkChain() retains its four-element backing arrays, including unused tails.
    pub fn new() -> Self {
        Self { size: 0, uids: vec![0; 4], tags: vec![None; 4] }
    }

    /// Original addNode on a constructed chain. Do not compact the backing arrays: their
    /// unused elements remain observable through WorkChain.equals and writeToParcel.
    pub fn add_node(&mut self, uid: i32, tag: Option<&str>) -> &mut Self {
        let index = self.size as usize;
        if index == self.uids.len() {
            let length = index * 2;
            self.uids.resize(length, 0);
            self.tags.resize(length, None);
        }
        self.uids[index] = uid;
        self.tags[index] = tag.map(str::to_owned);
        self.size += 1;
        self
    }

    pub fn first(&self) -> Option<WorkChainNode> {
        if self.size <= 0 { return None; }
        self.uids.first().map(|uid| WorkChainNode { uid: *uid as u32,
            tag: self.tags.first().cloned().flatten() })
    }
}

impl Default for WorkChain {
    fn default() -> Self { Self::new() }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WorkSource {
    pub entries: Vec<WorkSourceEntry>,
    pub chains: Vec<WorkChain>,
}

impl WorkSource {
    /// Original WorkSource(uid), with no package-name array.
    pub fn from_uid(uid: i32) -> Self {
        Self { entries: vec![WorkSourceEntry { uid: uid as u32, package_name: None }],
            chains: Vec::new() }
    }

    /// Original non-null WorkSource(uid, packageName) overload.
    pub fn from_uid_and_package(uid: i32, package_name: &str) -> Self {
        Self { entries: vec![WorkSourceEntry {
            uid: uid as u32, package_name: Some(package_name.to_owned()) }], chains: Vec::new() }
    }

    /// Original createWorkChain: appends to this source and returns that same chain.
    pub fn create_work_chain(&mut self) -> &mut WorkChain {
        self.chains.push(WorkChain::new());
        self.chains.last_mut().expect("newly appended WorkChain")
    }

    pub fn optional_android_equals(left: Option<&Self>, right: Option<&Self>) -> bool {
        match (left, right) {
            (None, None) => true,
            (Some(left), Some(right)) => left.android_equals(right),
            _ => false,
        }
    }

    /// WorkSource.getAttributionUid, including an empty first WorkChain.
    pub fn attribution_uid(&self) -> i32 {
        self.entries.first().map(|entry| entry.uid as i32)
            .or_else(|| self.chains.first().and_then(|chain| chain.first())
                .map(|node| node.uid as i32)).unwrap_or(-1)
    }

    /// Original equals/diff compares names only when both operands contain names.
    /// Do not use derived structural equality for WakeLock.setWorkSource.
    pub fn android_equals(&self, other: &Self) -> bool {
        let compare_names = self.entries.iter().any(|entry| entry.package_name.is_some())
            && other.entries.iter().any(|entry| entry.package_name.is_some());
        self.entries.len() == other.entries.len()
            && self.entries.iter().zip(&other.entries).all(|(left, right)|
                left.uid == right.uid && (!compare_names || left.package_name == right.package_name))
            && self.chains == other.chains
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.chains.is_empty()
    }

    pub fn normalize(self) -> Option<Self> {
        if self.is_empty() {
            None
        } else {
            Some(self)
        }
    }
}

const ACQUIRE_WAKE_LOCK: TransactionCode = FIRST_CALL_TRANSACTION;
const RELEASE_WAKE_LOCK: TransactionCode = FIRST_CALL_TRANSACTION + 2;
const UPDATE_WAKE_LOCK_WORK_SOURCE: TransactionCode = FIRST_CALL_TRANSACTION + 7;
const USER_ACTIVITY: TransactionCode = FIRST_CALL_TRANSACTION + 10;
const WAKE_UP: TransactionCode = FIRST_CALL_TRANSACTION + 11;
const GO_TO_SLEEP: TransactionCode = FIRST_CALL_TRANSACTION + 12;
const GET_BRIGHTNESS_CONSTRAINT: TransactionCode = FIRST_CALL_TRANSACTION + 15;
const IS_INTERACTIVE: TransactionCode = FIRST_CALL_TRANSACTION + 16;
const IS_POWER_SAVE_MODE: TransactionCode = FIRST_CALL_TRANSACTION + 19;
const GET_POWER_SAVE_STATE: TransactionCode = FIRST_CALL_TRANSACTION + 20;
const SET_POWER_SAVE_MODE_ENABLED: TransactionCode = FIRST_CALL_TRANSACTION + 21;
const IS_DEVICE_IDLE_MODE: TransactionCode = FIRST_CALL_TRANSACTION + 31;
const IS_LIGHT_DEVICE_IDLE_MODE: TransactionCode = FIRST_CALL_TRANSACTION + 32;
const REBOOT: TransactionCode = FIRST_CALL_TRANSACTION + 46;
const SHUTDOWN: TransactionCode = FIRST_CALL_TRANSACTION + 48;

pub trait PowerManagerBinder: Interface {
    fn acquire_wake_lock(
        &self,
        token: SpIBinder,
        flags: u32,
        tag: String,
        package_name: String,
        work_source: Option<WorkSource>,
        history_tag: Option<String>,
        display_id: i32,
        callback: Option<SpIBinder>,
    ) -> binder::Result<()>;
    fn release_wake_lock(&self, token: SpIBinder, flags: u32) -> binder::Result<()>;
    fn update_wake_lock_work_source(
        &self,
        token: SpIBinder,
        work_source: Option<WorkSource>,
        history_tag: Option<String>,
    ) -> binder::Result<()>;
    fn get_brightness_constraint(&self, constraint: i32) -> binder::Result<f32>;
    fn is_interactive(&self) -> binder::Result<bool>;
    fn is_power_save_mode(&self) -> binder::Result<bool>;
    fn power_save_state(&self, service_type: i32) -> binder::Result<Option<PowerSaveState>>;
    /// Original IPowerManager.setPowerSaveModeEnabled; POWER_SAVER/DEVICE_POWER stay in PMS.
    fn set_power_save_mode_enabled(&self, mode: bool) -> binder::Result<bool>;
    fn is_device_idle_mode(&self) -> binder::Result<bool>;
    fn is_light_device_idle_mode(&self) -> binder::Result<bool>;
    fn user_activity(&self, display_id: i32, time: i64, event: i32, flags: i32) -> binder::Result<()>;
    fn wake_up(&self, time: i64, reason: i32, details: Option<String>,
        op_package_name: Option<String>) -> binder::Result<()>;
    fn go_to_sleep(&self, time: i64, reason: i32, flags: i32) -> binder::Result<()>;
    fn reboot(&self, confirm: bool, reason: Option<String>, wait: bool) -> binder::Result<()>;
    /// Original IPowerManager.shutdown; permission and shutdown authority stay in PMS.
    fn shutdown(&self, confirm: bool, reason: Option<String>, wait: bool) -> binder::Result<()>;
}

declare_binder_interface! {
    PowerManagerBinder["android.os.IPowerManager"] {
        native: BnPowerManagerBinder(on_transact),
        proxy: BpPowerManagerBinder {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}

impl PowerManagerBinder for BpPowerManagerBinder {
    fn shutdown(&self, confirm: bool, reason: Option<String>, wait: bool) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, SHUTDOWN, 0, true, |mut data| {
            data.write(&confirm)?; data.write(&reason)?; data.write(&wait)
        })?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn user_activity(&self, display_id: i32, time: i64, event: i32, flags: i32) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, USER_ACTIVITY, 0, true, |mut data| {
            data.write(&display_id)?; data.write(&time)?; data.write(&event)?; data.write(&flags)
        })?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn wake_up(&self, time: i64, reason: i32, details: Option<String>,
        op_package_name: Option<String>) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, WAKE_UP, 0, true, |mut data| {
            data.write(&time)?; data.write(&reason)?;
            data.write(&details)?; data.write(&op_package_name)
        })?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn go_to_sleep(&self, time: i64, reason: i32, flags: i32) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, GO_TO_SLEEP, 0, true, |mut data| {
            data.write(&time)?; data.write(&reason)?; data.write(&flags)
        })?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn reboot(&self, confirm: bool, reason: Option<String>, wait: bool) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, REBOOT, 0, true, |mut data| {
            data.write(&confirm)?; data.write(&reason)?; data.write(&wait)
        })?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn acquire_wake_lock(
        &self, token: SpIBinder, flags: u32, tag: String, package_name: String,
        work_source: Option<WorkSource>, history_tag: Option<String>, display_id: i32,
        callback: Option<SpIBinder>,
    ) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, ACQUIRE_WAKE_LOCK, 0, true, |mut data| {
            data.write(&token)?;
            data.write(&(flags as i32))?;
            data.write(&tag)?;
            data.write(&package_name)?;
            write_work_source(&mut data, work_source.as_ref())?;
            data.write(&history_tag)?;
            data.write(&display_id)?;
            data.write(&callback)
        })?.parcel.expect("synchronous Power reply");
        // Unversioned Java AIDL ignores transact(false), then reads the original reply.
        proxy::read_exception(reply.borrowed_ref())
    }
    fn release_wake_lock(&self, token: SpIBinder, flags: u32) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, RELEASE_WAKE_LOCK, 0, true, |mut data| {
            data.write(&token)?;
            data.write(&(flags as i32))
        })?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn update_wake_lock_work_source(
        &self, token: SpIBinder, work_source: Option<WorkSource>,
        history_tag: Option<String>,
    ) -> binder::Result<()> {
        let reply = proxy::transact(&self.binder, UPDATE_WAKE_LOCK_WORK_SOURCE, 0, true, |mut data| {
            data.write(&token)?;
            write_work_source(&mut data, work_source.as_ref())?;
            data.write(&history_tag)
        })?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())
    }
    fn get_brightness_constraint(&self, constraint: i32) -> binder::Result<f32> {
        let reply = proxy::transact(&self.binder, GET_BRIGHTNESS_CONSTRAINT, 0, true,
            |mut data| data.write(&constraint))?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())?;
        // Original Parcel.readFloat's default on a short primitive read.
        Ok(reply.read::<f32>().unwrap_or(0.0))
    }
    fn is_interactive(&self) -> binder::Result<bool> {
        Err(StatusCode::UNKNOWN_TRANSACTION.into())
    }
    fn is_power_save_mode(&self) -> binder::Result<bool> {
        let reply = proxy::transact(&self.binder, IS_POWER_SAVE_MODE, 0, true,
            |_| Ok(()))?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(reply.read::<bool>().unwrap_or(false))
    }
    fn set_power_save_mode_enabled(&self, mode: bool) -> binder::Result<bool> {
        let reply = proxy::transact(&self.binder, SET_POWER_SAVE_MODE_ENABLED, 0, true,
            |mut data| data.write(&mode))?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(reply.read::<bool>().unwrap_or(false))
    }
    fn power_save_state(&self, service_type: i32) -> binder::Result<Option<PowerSaveState>> {
        let mut reply = proxy::transact(&self.binder, GET_POWER_SAVE_STATE, 0, true,
            |mut data| data.write(&service_type))?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())?;
        if proxy::read_int(reply.borrowed_ref()) == 0 { return Ok(None); }
        let mut view = reply.borrowed();
        let mut parcel = Parcel::obtain_holder(&mut view)
            .map_err(native_binder_death::failure::callback_failure_to_status)?;
        let value = PowerSaveState::from_parcel(&mut parcel);
        parcel.recycle().map_err(native_binder_death::failure::callback_failure_to_status)?;
        Ok(Some(value))
    }
    fn is_device_idle_mode(&self) -> binder::Result<bool> {
        let reply = proxy::transact(&self.binder, IS_DEVICE_IDLE_MODE, 0, true,
            |_| Ok(()))?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(reply.read::<bool>().unwrap_or(false))
    }
    fn is_light_device_idle_mode(&self) -> binder::Result<bool> {
        let reply = proxy::transact(&self.binder, IS_LIGHT_DEVICE_IDLE_MODE, 0, true,
            |_| Ok(()))?.parcel.expect("synchronous Power reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(reply.read::<bool>().unwrap_or(false))
    }
}

impl PowerManagerBinder for Binder<BnPowerManagerBinder> {
    fn shutdown(&self, confirm: bool, reason: Option<String>, wait: bool) -> binder::Result<()> {
        self.0.shutdown(confirm, reason, wait)
    }
    fn user_activity(&self, display_id: i32, time: i64, event: i32, flags: i32) -> binder::Result<()> {
        self.0.user_activity(display_id, time, event, flags)
    }
    fn wake_up(&self, time: i64, reason: i32, details: Option<String>,
        op_package_name: Option<String>) -> binder::Result<()> {
        self.0.wake_up(time, reason, details, op_package_name)
    }
    fn go_to_sleep(&self, time: i64, reason: i32, flags: i32) -> binder::Result<()> {
        self.0.go_to_sleep(time, reason, flags)
    }
    fn reboot(&self, confirm: bool, reason: Option<String>, wait: bool) -> binder::Result<()> {
        self.0.reboot(confirm, reason, wait)
    }
    fn acquire_wake_lock(
        &self, token: SpIBinder, flags: u32, tag: String, package_name: String,
        work_source: Option<WorkSource>, history_tag: Option<String>, display_id: i32,
        callback: Option<SpIBinder>,
    ) -> binder::Result<()> {
        self.0.acquire_wake_lock(
            token, flags, tag, package_name, work_source, history_tag, display_id, callback,
        )
    }
    fn release_wake_lock(&self, token: SpIBinder, flags: u32) -> binder::Result<()> {
        self.0.release_wake_lock(token, flags)
    }
    fn update_wake_lock_work_source(
        &self, token: SpIBinder, work_source: Option<WorkSource>, history_tag: Option<String>,
    ) -> binder::Result<()> {
        self.0.update_wake_lock_work_source(token, work_source, history_tag)
    }
    fn get_brightness_constraint(&self, constraint: i32) -> binder::Result<f32> {
        self.0.get_brightness_constraint(constraint)
    }
    fn is_interactive(&self) -> binder::Result<bool> { self.0.is_interactive() }
    fn is_power_save_mode(&self) -> binder::Result<bool> { self.0.is_power_save_mode() }
    fn set_power_save_mode_enabled(&self, mode: bool) -> binder::Result<bool> {
        self.0.set_power_save_mode_enabled(mode)
    }
    fn power_save_state(&self, service_type: i32) -> binder::Result<Option<PowerSaveState>> {
        self.0.power_save_state(service_type)
    }
    fn is_device_idle_mode(&self) -> binder::Result<bool> { self.0.is_device_idle_mode() }
    fn is_light_device_idle_mode(&self) -> binder::Result<bool> {
        self.0.is_light_device_idle_mode()
    }
}


pub fn validate_wake_lock_parameters(flags: u32, tag: Option<&str>) -> binder::Result<()> {
    if !matches!(flags & 0xffff, 1 | 6 | 10 | 26 | 32 | 64 | 128) {
        return Err(Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
            Some("Must specify a valid wake lock level.")));
    }
    if tag.is_none() {
        return Err(Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
            Some("The tag must not be null.")));
    }
    Ok(())
}
fn endpoint(code: u32) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        ACQUIRE_WAKE_LOCK => ("acquireWakeLock", "AIDL::java::IPowerManager::acquireWakeLock::server"),
        RELEASE_WAKE_LOCK => ("releaseWakeLock", "AIDL::java::IPowerManager::releaseWakeLock::server"),
        UPDATE_WAKE_LOCK_WORK_SOURCE => ("updateWakeLockWorkSource", "AIDL::java::IPowerManager::updateWakeLockWorkSource::server"),
        USER_ACTIVITY => ("userActivity", "AIDL::java::IPowerManager::userActivity::server"),
        WAKE_UP => ("wakeUp", "AIDL::java::IPowerManager::wakeUp::server"),
        GO_TO_SLEEP => ("goToSleep", "AIDL::java::IPowerManager::goToSleep::server"),
        GET_BRIGHTNESS_CONSTRAINT => ("getBrightnessConstraint", "AIDL::java::IPowerManager::getBrightnessConstraint::server"),
        IS_POWER_SAVE_MODE => ("isPowerSaveMode", "AIDL::java::IPowerManager::isPowerSaveMode::server"),
        GET_POWER_SAVE_STATE => ("getPowerSaveState", "AIDL::java::IPowerManager::getPowerSaveState::server"),
        SET_POWER_SAVE_MODE_ENABLED => ("setPowerSaveModeEnabled", "AIDL::java::IPowerManager::setPowerSaveModeEnabled::server"),
        IS_DEVICE_IDLE_MODE => ("isDeviceIdleMode", "AIDL::java::IPowerManager::isDeviceIdleMode::server"),
        IS_LIGHT_DEVICE_IDLE_MODE => ("isLightDeviceIdleMode", "AIDL::java::IPowerManager::isLightDeviceIdleMode::server"),
        REBOOT => ("reboot", "AIDL::java::IPowerManager::reboot::server"),
        SHUTDOWN => ("shutdown", "AIDL::java::IPowerManager::shutdown::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.power.PowerManagerService$BinderService",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
extern "C" fn before_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32, _context: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
        native_framework_binder_dispatch_client::preopen(endpoint, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}

/// Writes the original nullable WorkSource typed-object Parcel for Framework owner clients.
pub fn write_work_source(data: &mut BorrowedParcel<'_>, source: Option<&WorkSource>)
    -> Result<(), StatusCode> {
    data.write(&i32::from(source.is_some()))?;
    let Some(source) = source else { return Ok(()); };
    #[repr(C)]
    struct Name { data: *const u16, length: usize }
    extern "C" {
        fn native_power_work_source_write(parcel: *mut std::ffi::c_void, uids: *const i32,
            count: usize, names: *const Name) -> i32;
    }
    let uids: Vec<i32> = source.entries.iter().map(|entry| entry.uid as i32).collect();
    let names: Vec<Option<Vec<u16>>> = source.entries.iter()
        .map(|entry| entry.package_name.as_ref().map(|name| name.to_utf16_vec())).collect();
    let views: Vec<Name> = names.iter().map(|name| match name {
        None => Name { data: std::ptr::null(), length: 0 },
        Some(name) => Name { data: name.as_ptr(), length: name.len() },
    }).collect();
    let name_pointer = if names.iter().any(Option::is_some) { views.as_ptr() }
        else { std::ptr::null() };
    let status = unsafe { native_power_work_source_write(data.as_native_mut().cast(),
        uids.as_ptr(), uids.len(), name_pointer) };
    if status != 0 { return Err(Status::from(status).transaction_error()); }
    if !source.chains.is_empty() {
        // The retained C++ WorkSource writer ends in -1 (no chains). Extend that exact field
        // with Java WorkSource.writeToParcel's count + writeParcelableList representation.
        let count = i32::try_from(source.chains.len()).map_err(|_| StatusCode::BAD_VALUE)?;
        unsafe { data.set_data_position(data.get_data_position() - 4)?; }
        data.write(&count)?;
        data.write(&count)?;
        for chain in &source.chains {
            data.write("android.os.WorkSource$WorkChain")?;
            data.write(&chain.size)?;
            data.write(&chain.uids)?;
            data.write(&chain.tags)?;
        }
    }
    Ok(())
}

/// Reads the original nullable WorkSource typed-object Parcel for Framework owner services.
pub fn read_work_source(data: &BorrowedParcel<'_>) -> Result<Option<WorkSource>, StatusCode> {
    let present: i32 = data.read()?;
    if present == 0 {
        return Ok(None);
    }
    // Parcel.readTypedObject invokes CREATOR for every nonzero presence value.
    let count: i32 = data.read()?;
    if count < 0 {
        return Err(StatusCode::BAD_VALUE);
    }
    let uids: Option<Vec<i32>> = data.read()?;
    let names: Option<Vec<Option<String>>> = data.read()?;
    let count = usize::try_from(count).map_err(|_| StatusCode::BAD_VALUE)?;
    let uids = uids.unwrap_or_default(); // WorkSource(Parcel) substitutes an empty UID array.
    if uids.len() < count || names.as_ref().map_or(false, |values| values.len() < count) {
        return Err(StatusCode::BAD_VALUE);
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        entries.push(WorkSourceEntry {
            // WorkSource(Parcel) preserves int bits; it does not validate UID sign here.
            uid: uids[index] as u32,
            package_name: names.as_ref().and_then(|values| values[index].clone()),
        });
    }
    let chain_count: i32 = data.read()?;
    let mut chains = Vec::new();
    if chain_count >= 0 {
        // numChains is only ArrayList's capacity; readParcelableList supplies its own count.
        let list_count: i32 = data.read()?;
        for _ in 0..list_count.max(0) {
            let class: Option<String> = data.read()?;
            if class.as_deref() != Some("android.os.WorkSource$WorkChain") {
                return Err(StatusCode::BAD_VALUE);
            }
            let size: i32 = data.read()?;
            let uids: Vec<i32> = data.read()?;
            let tags: Vec<Option<String>> = data.read()?;
            let active = usize::try_from(size).map_err(|_| StatusCode::BAD_VALUE)?;
            if uids.len() < active || tags.len() < active { return Err(StatusCode::BAD_VALUE); }
            chains.push(WorkChain { size, uids, tags });
        }
    }
    Ok(Some(WorkSource {
        entries,
        chains,
    }))
}

fn no_trailing_data(data: &BorrowedParcel<'_>) -> Result<(), StatusCode> {
    (data.get_data_position() == data.get_data_size())
        .then_some(())
        .ok_or(StatusCode::BAD_VALUE)
}

// The three admitted void AIDL methods share only generated ingress plumbing. Direct local
// asInterface calls never enter here; they retain the original calling identity and exception.
fn void_transaction<T>(code: u32, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>,
    decode: impl FnOnce() -> Result<T, StatusCode>, invoke: impl FnOnce(T) -> binder::Result<()>)
    -> Result<(), StatusCode> {
    let mut dispatch = Transaction::enter(endpoint(code).expect("Power void endpoint"))?;
    let result = match decode() {
        Err(error) => dispatch.recover_parcel_decode_failure(error, reply),
        Ok(arguments) => match invoke(arguments) {
            Ok(()) => reply.write(&Status::ok()),
            Err(error) => dispatch.recover_service_failure(&error, reply),
        },
    };
    dispatch.finish(data, reply);
    result
}

fn on_transact(
    service: &dyn PowerManagerBinder,
    code: TransactionCode,
    data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    if code == GET_BRIGHTNESS_CONSTRAINT {
        let mut dispatch = Transaction::enter(endpoint(code).expect("Power brightness endpoint"))?;
        let result = (|| {
            let constraint = match data.read::<i32>().and_then(|value| no_trailing_data(data).map(|_| value)) {
                Ok(value) => value,
                Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
            };
            match service.get_brightness_constraint(constraint) {
                Ok(value) => { reply.write(&Status::ok())?; reply.write(&value) },
                Err(error) => dispatch.recover_service_failure(&error, reply),
            }
        })();
        dispatch.finish(data, reply);
        return result;
    }
    match code {
        ACQUIRE_WAKE_LOCK => void_transaction(code, data, reply, || {
            let token: Option<SpIBinder> = data.read()?;
            let flags: i32 = data.read()?;
            let tag: Option<String> = data.read()?;
            let package_name: Option<String> = data.read()?;
            let work_source = read_work_source(data)?;
            let history_tag: Option<String> = data.read()?;
            let display_id: i32 = data.read()?;
            let callback: Option<SpIBinder> = data.read()?;
            no_trailing_data(data)?;
            Ok((token, flags, tag, package_name, work_source, history_tag, display_id, callback))
        }, |(token, flags, tag, package_name, work_source, history_tag, display_id, callback)| {
            match (token, tag, package_name) {
                (Some(token), Some(tag), Some(package_name)) => service.acquire_wake_lock(
                    token,
                    flags as u32,
                    tag,
                    package_name,
                    work_source,
                    history_tag,
                    display_id,
                    callback,
                ),
                (None, _, _) => Err(Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("lock must not be null"))),
                (_, _, None) => Err(Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("packageName must not be null"))),
                (_, None, _) => {
                    // validateWakeLockParameters checks flags before a null tag.
                    validate_wake_lock_parameters(flags as u32, None)
                },
            }
        }),
        RELEASE_WAKE_LOCK => void_transaction(code, data, reply, || {
            let token: Option<SpIBinder> = data.read()?;
            let flags: i32 = data.read()?;
            no_trailing_data(data)?;
            Ok((token, flags))
        }, |(token, flags)| {
            token.map_or_else(
                || Err(Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_ARGUMENT,
                    Some("lock must not be null"),
                )),
                |token| service.release_wake_lock(token, flags as u32),
            )
        }),
        UPDATE_WAKE_LOCK_WORK_SOURCE => void_transaction(code, data, reply, || {
            let token: Option<SpIBinder> = data.read()?;
            let work_source = read_work_source(data)?;
            let history_tag: Option<String> = data.read()?;
            no_trailing_data(data)?;
            Ok((token, work_source, history_tag))
        }, |(token, work_source, history_tag)| {
            token.map_or_else(
                || Err(Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_ARGUMENT,
                    Some("lock must not be null"),
                )),
                |token| service.update_wake_lock_work_source(token, work_source, history_tag),
            )
        }),
        USER_ACTIVITY => void_transaction(code, data, reply, || {
            let display_id: i32 = data.read()?;
            let time: i64 = data.read()?;
            let event: i32 = data.read()?;
            let flags: i32 = data.read()?;
            no_trailing_data(data)?;
            Ok((display_id, time, event, flags))
        }, |(display_id, time, event, flags)| service.user_activity(display_id, time, event, flags)),
        WAKE_UP => void_transaction(code, data, reply, || {
            let time: i64 = data.read()?;
            let reason: i32 = data.read()?;
            let details: Option<String> = data.read()?;
            let op_package_name: Option<String> = data.read()?;
            no_trailing_data(data)?;
            Ok((time, reason, details, op_package_name))
        }, |(time, reason, details, package)| service.wake_up(time, reason, details, package)),
        GO_TO_SLEEP => void_transaction(code, data, reply, || {
            let time: i64 = data.read()?;
            let reason: i32 = data.read()?;
            let flags: i32 = data.read()?;
            no_trailing_data(data)?;
            Ok((time, reason, flags))
        }, |(time, reason, flags)| service.go_to_sleep(time, reason, flags)),
        REBOOT => void_transaction(code, data, reply, || {
            let confirm: bool = data.read()?;
            let reason: Option<String> = data.read()?;
            let wait: bool = data.read()?;
            no_trailing_data(data)?;
            Ok((confirm, reason, wait))
        }, |(confirm, reason, wait)| service.reboot(confirm, reason, wait)),
        SHUTDOWN => void_transaction(code, data, reply, || {
            let confirm: bool = data.read()?;
            let reason: Option<String> = data.read()?;
            let wait: bool = data.read()?;
            no_trailing_data(data)?;
            Ok((confirm, reason, wait))
        }, |(confirm, reason, wait)| service.shutdown(confirm, reason, wait)),
        IS_INTERACTIVE => {
            no_trailing_data(data)?;
            match service.is_interactive() {
                Ok(value) => {
                    reply.write(&Status::ok())?;
                    reply.write(&value)
                }
                Err(error) => reply.write(&error),
            }
        }
        IS_POWER_SAVE_MODE => {
            let mut dispatch = Transaction::enter(endpoint(code).expect("Power save endpoint"))?;
            let result = (|| {
                if let Err(error) = no_trailing_data(data) {
                    return dispatch.recover_parcel_decode_failure(error, reply);
                }
                match service.is_power_save_mode() {
                    Ok(value) => { reply.write(&Status::ok())?; reply.write(&value) }
                    Err(error) => dispatch.recover_service_failure(&error, reply),
                }
            })();
            dispatch.finish(data, reply);
            result
        }
        SET_POWER_SAVE_MODE_ENABLED => {
            let mut dispatch = Transaction::enter(endpoint(code).expect("Set power save endpoint"))?;
            let result = (|| {
                let mode = match data.read::<bool>().and_then(|value| no_trailing_data(data).map(|_| value)) {
                    Ok(mode) => mode,
                    Err(error) => return dispatch.recover_parcel_decode_failure(error, reply),
                };
                match service.set_power_save_mode_enabled(mode) {
                    Ok(value) => { reply.write(&Status::ok())?; reply.write(&value) }
                    Err(error) => dispatch.recover_service_failure(&error, reply),
                }
            })();
            dispatch.finish(data, reply);
            result
        }
        GET_POWER_SAVE_STATE => {
            let mut dispatch = Transaction::enter(endpoint(code).expect("Power save state endpoint"))?;
            let result = (|| {
                let service_type = proxy::read_int(data);
                if let Err(error) = no_trailing_data(data) {
                    return dispatch.recover_parcel_decode_failure(error, reply);
                }
                let value = match service.power_save_state(service_type) {
                    Ok(value) => value,
                    Err(error) => return dispatch.recover_service_failure(&error, reply),
                };
                reply.write(&Status::ok())?;
                reply.write(&i32::from(value.is_some()))?;
                if let Some(value) = value {
                    let write = (|| {
                        let mut parcel = Parcel::obtain_holder(reply)?;
                        let result = value.write_to_parcel(&mut parcel, 1);
                        result.and(parcel.recycle())
                    })();
                    if let Err(error) = write {
                        let status = native_binder_death::failure::callback_failure_to_status(error);
                        return dispatch.recover_service_failure(&status, reply);
                    }
                }
                Ok(())
            })();
            dispatch.finish(data, reply);
            result
        }
        IS_DEVICE_IDLE_MODE | IS_LIGHT_DEVICE_IDLE_MODE => {
            let mut dispatch = Transaction::enter(endpoint(code).expect("Power idle endpoint"))?;
            // AOSP's unversioned Java Stub has no argument decode or trailing-data check here.
            let result = (|| {
                match if code == IS_DEVICE_IDLE_MODE {
                    service.is_device_idle_mode()
                } else {
                    service.is_light_device_idle_mode()
                } {
                    Ok(value) => { reply.write(&Status::ok())?; reply.write(&value) },
                    Err(error) => dispatch.recover_service_failure(&error, reply),
                }
            })();
            dispatch.finish(data, reply);
            result
        }
        _ => Err(StatusCode::UNKNOWN_TRANSACTION),
    }
}
