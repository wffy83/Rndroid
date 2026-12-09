// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InterfaceParams.getByName ordering and catch boundaries.
use native_framework::native_network_interface;
use native_framework::native_socket::OsError;

const DEFAULT_MAC: [u8; 6] = [0x02, 0, 0, 0, 0, 0];
const IPV6_MIN_MTU: i32 = 1280;

#[derive(Debug, Clone)]
/// The original InterfaceParams value returned by a successful lookup.
pub struct InterfaceParams {
    /// The interface name as provided to the lookup.
    pub name: Vec<u16>,
    /// The kernel interface index from the first NetworkInterface lookup.
    pub index: i32,
    /// Whether the second lookup returned a valid six-byte address.
    pub has_mac_address: bool,
    /// The six-byte address, or InterfaceParams's original default.
    pub mac_addr: [u8; 6],
    /// The queried MTU, clamped to the minimum IPv6 MTU.
    pub default_mtu: i32,
}

/// Preserve the original UTF-16 spelling, null return, and uncaught Throwable.
pub fn get_by_name_utf16(name: Option<&[u16]>) -> Result<Option<InterfaceParams>, OsError> {
    let Some(name) = name else { return Ok(None); };
    let Some(index) = native_network_interface::get_by_name(name)? else { return Ok(None); };
    // getHardwareAddress performs a second getByName. MacAddress.fromBytes rejects null
    // and lengths other than six, selecting the original InterfaceParams default address.
    let mac = native_network_interface::get_hardware_address(name)?
        .and_then(|value| value.as_slice().try_into().ok());
    // Java evaluates getMTU before the constructor validates the name and index.
    let Some(mtu) = native_network_interface::get_mtu(name)? else { return Ok(None); };
    if name.is_empty() || index <= 0 { return Ok(None); }
    Ok(Some(InterfaceParams {
        name: name.to_vec(),
        index,
        has_mac_address: mac.is_some(),
        mac_addr: mac.unwrap_or(DEFAULT_MAC),
        default_mtu: mtu.max(IPV6_MIN_MTU),
    }))
}
