// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 DeviceStateInfo and the original owner-specific Binder transactions.
//! This is a Framework value/client boundary, not a second device-state authority.
#![allow(missing_docs)]

mod info;
mod wire;
mod global;
mod fold_state_listener;

pub use info::DeviceStateInfo;
pub use global::{CallbackExecutor, DeviceStateCallback, DeviceStateManagerGlobal};
pub use fold_state_listener::FoldStateListener;
pub use wire::{
    BnDeviceStateManager, BnDeviceStateManagerCallback, BpDeviceStateManager,
    BpDeviceStateManagerCallback, DeviceStateManager, DeviceStateManagerCallback,
};
