// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner-neutral payload for the complete `android.hardware.usb.action.USB_STATE` extras.

#![deny(missing_docs)]
#![deny(warnings)]

#[cfg(not(native_services_image))]
extern crate self as native_usb_state_payload;

use std::collections::BTreeSet;

const MAGIC: &[u8; 4] = b"NUS2";
const VERSION: u8 = 1;
const CONNECTED: u8 = 1 << 0;
const HOST_CONNECTED: u8 = 1 << 1;
const CONFIGURED: u8 = 1 << 2;
const DATA_UNLOCKED: u8 = 1 << 3;

/// Complete extras constructed by `UsbDeviceManager.updateUsbStateBroadcastIfNeeded`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UsbStateExtras {
    /// `UsbManager.USB_CONNECTED`.
    pub connected: bool,
    /// `UsbManager.USB_HOST_CONNECTED`.
    pub host_connected: bool,
    /// `UsbManager.USB_CONFIGURED`.
    pub configured: bool,
    /// `UsbManager.USB_DATA_UNLOCKED`.
    pub data_unlocked: bool,
    /// Boolean-true extras named by every currently applied USB function.
    pub functions: BTreeSet<String>,
}

impl UsbStateExtras {
    /// Encodes the complete owner payload for AMS opaque transport.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let count = u16::try_from(self.functions.len())
            .map_err(|_| "USB state contains too many function extras".to_owned())?;
        let mut output = Vec::new();
        output.extend_from_slice(MAGIC);
        output.push(VERSION);
        output.push(
            (u8::from(self.connected) * CONNECTED)
                | (u8::from(self.host_connected) * HOST_CONNECTED)
                | (u8::from(self.configured) * CONFIGURED)
                | (u8::from(self.data_unlocked) * DATA_UNLOCKED),
        );
        output.extend_from_slice(&count.to_le_bytes());
        for function in &self.functions {
            let bytes = function.as_bytes();
            let length = u16::try_from(bytes.len())
                .map_err(|_| format!("USB function extra name is too long: {function:?}"))?;
            output.extend_from_slice(&length.to_le_bytes());
            output.extend_from_slice(bytes);
        }
        Ok(output)
    }

    /// Decodes one USB_STATE payload. An empty payload has the same four false defaults as
    /// `Intent.getBooleanExtra`; malformed non-empty parcel data remains an error.
    pub fn decode(input: &[u8]) -> Result<Self, String> {
        if input.is_empty() {
            return Ok(Self::default());
        }
        if input.len() < 8 || &input[..4] != MAGIC {
            return Err("USB state payload has an invalid header".to_owned());
        }
        if input[4] != VERSION {
            return Err(format!(
                "unsupported USB state payload version {}",
                input[4]
            ));
        }
        let flags = input[5];
        if flags & !(CONNECTED | HOST_CONNECTED | CONFIGURED | DATA_UNLOCKED) != 0 {
            return Err(format!("USB state payload has unknown flags {flags:#x}"));
        }
        let count = usize::from(u16::from_le_bytes([input[6], input[7]]));
        let mut offset = 8;
        let mut functions = BTreeSet::new();
        for _ in 0..count {
            if input.len().saturating_sub(offset) < 2 {
                return Err("USB state payload ended before a function length".to_owned());
            }
            let length = usize::from(u16::from_le_bytes([input[offset], input[offset + 1]]));
            offset += 2;
            let end = offset
                .checked_add(length)
                .filter(|end| *end <= input.len())
                .ok_or_else(|| "USB state payload ended inside a function name".to_owned())?;
            let function = std::str::from_utf8(&input[offset..end])
                .map_err(|error| format!("USB function extra is not UTF-8: {error}"))?;
            if function.is_empty() || !functions.insert(function.to_owned()) {
                return Err(format!(
                    "invalid duplicate/empty USB function extra {function:?}"
                ));
            }
            offset = end;
        }
        if offset != input.len() {
            return Err("USB state payload has trailing bytes".to_owned());
        }
        Ok(Self {
            connected: flags & CONNECTED != 0,
            host_connected: flags & HOST_CONNECTED != 0,
            configured: flags & CONFIGURED != 0,
            data_unlocked: flags & DATA_UNLOCKED != 0,
            functions,
        })
    }
}
