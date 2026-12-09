// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Immutable original DeviceConfig API/wire projections, with no cache, permission or provider state.
/// Original DeviceConfig.MonitorCallback, retained by Settings.Config's RemoteCallback.
/// UTF16 is kept until the original consumer interprets its Android strings.
pub trait MonitorCallback: Send + Sync + 'static {
    /// One namespace was updated by the actual SettingsProvider.
    fn on_namespace_update(&self, namespace: Vec<u16>)
        -> Result<(), native_handler_runtime::CallbackFailure>;
    /// A concrete calling package accessed a non-public namespace.
    fn on_device_config_access(&self, package: Vec<u16>, namespace: Vec<u16>)
        -> Result<(), native_handler_runtime::CallbackFailure>;
}
/// Raw DeviceConfig record state returned across the owner-specific typed extension.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NativeDeviceConfigValue {
    /// No Config setting record exists.
    Absent,
    /// A record exists with a Java string or Java null.
    Present(Option<String>),
}

/// One DeviceConfig read from a single SettingsProvider generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeDeviceConfigSnapshot {
    /// Process-local generation of the property's namespace prefix.
    pub generation: u64,
    /// Raw property state observed in that generation.
    pub value: NativeDeviceConfigValue,
}

/// One atomic namespace snapshot or exact changed-key callback projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeDeviceConfigProperties {
    /// DeviceConfig namespace.
    pub namespace: String,
    /// SettingsProvider namespace generation at the owner cut.
    pub generation: u64,
    /// Present keys and nullable values; omitted keys remain distinguishable from present-null.
    pub properties: std::collections::BTreeMap<String, Option<String>>,
}

/// One typed boolean decision and the DeviceConfig generation that produced it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeDeviceConfigBooleanSnapshot {
    /// Process-local generation of the property's namespace prefix.
    pub generation: u64,
    /// `DeviceConfig.getBoolean` projection for the raw value.
    pub value: bool,
}
