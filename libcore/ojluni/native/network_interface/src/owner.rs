// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original libcore NetworkInterface behavior reached by InterfaceParams.getByName.
use crate::native_compatibility::is_change_enabled;
use crate::native_socket::{find_interface, OsError, SocketDescriptor};

const NULL_HARDWARE_CHANGE: i64 = 170188668;
const DEFAULT_MAC: [u8; 6] = [0x02, 0, 0, 0, 0, 0];

/// NetworkInterface.getByName creates a fresh getAll snapshot before comparing names.
pub fn get_by_name(name: &[u16]) -> Result<Option<i32>, OsError> {
    match find_interface(name) {
        Ok(interface) => Ok(interface.map(|interface| interface.index)),
        Err(error) if error.is_exception() => Ok(None),
        Err(error) => Err(error),
    }
}

/// NetworkInterface.getHardwareAddress queries the name again and applies its compatibility
/// rule only to a non-loopback interface whose snapshot has no hardware address.
pub fn get_hardware_address(name: &[u16]) -> Result<Option<Vec<u8>>, OsError> {
    match find_interface(name) {
        Ok(Some(interface)) => match interface.hardware {
            Some(hardware) => Ok(Some(hardware)),
            None if name != [108_u16, 111_u16] && !is_change_enabled(NULL_HARDWARE_CHANGE) => {
                Ok(Some(DEFAULT_MAC.to_vec()))
            }
            None => Ok(None),
        },
        Ok(None) => Ok(None), // InterfaceParams catches the original vanished-interface case.
        Err(error) if error.is_exception() => Ok(None),
        Err(error) => Err(error),
    }
}

/// NetworkInterface.getMTU runs rawOs.ioctlMTU before its finally close. An unchecked
/// close failure overrides either a successful ioctl or a caught ioctl exception.
pub fn get_mtu(name: &[u16]) -> Result<Option<i32>, OsError> {
    let socket = match SocketDescriptor::socket_raw(libc::AF_INET, libc::SOCK_DGRAM, 0) {
        Ok(socket) => socket,
        Err(error) if error.is_exception() => return Ok(None),
        Err(error) => return Err(error),
    };
    let ioctl = socket.ioctl_mtu(name);
    socket.close_quietly()?;
    match ioctl {
        Ok(mtu) => Ok(Some(mtu)),
        Err(error) if error.is_exception() => Ok(None),
        Err(error) => Err(error),
    }
}
