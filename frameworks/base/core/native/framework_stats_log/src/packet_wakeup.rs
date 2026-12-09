// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Generated PacketWakeupOccurred overload over the original shared StatsEvent encoder.

use native_handler_runtime::CallbackFailure;
use native_stats_event::Builder;

/// Original atom 44 operands, retaining nullable Java Strings and UTF-16 text.
pub struct PacketWakeupOccurred<'a> {
    /// UID to which the packet was delivered, or the original negative sentinel.
    pub uid: i32,
    /// Interface on which netd received the packet.
    pub interface: Option<&'a [u16]>,
    /// Packet ethertype.
    pub ethertype: i32,
    /// Original String.valueOf(MacAddress), including the text "null" for null.
    pub destination_hardware_address: &'a [u16],
    /// Nullable source IP text supplied by netd.
    pub source_ip: Option<&'a [u16]>,
    /// Nullable destination IP text supplied by netd.
    pub destination_ip: Option<&'a [u16]>,
    /// IP protocol or IPv6 next-header value.
    pub ip_next_header: i32,
    /// Original source port.
    pub source_port: i32,
    /// Original destination port.
    pub destination_port: i32,
}

fn write_string(builder: &mut Builder, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
    // StatsEvent.Builder.stringToBytes maps null to the empty String before
    // String.getBytes(UTF_8). Use that actual codec, including its malformed
    // surrogate replacement, rather than a formatter's lossy conversion.
    let bytes = native_string_factory_sdk::utf8_bytes(value.unwrap_or(&[]))?;
    // SAFETY: the original StandardCharsets.UTF_8 encoder above produces valid
    // UTF-8. The same byte allocation stays live until write_string returns.
    let text = unsafe { std::str::from_utf8_unchecked(&bytes) };
    builder.write_string(Some(text));
    Ok(())
}

/// Original FrameworkStatsLog.write(PACKET_WAKEUP_OCCURRED, ...), in field order.
/// Encoding failures retain their original Throwable; stats socket delivery is void.
pub fn packet_wakeup_occurred(fields: &PacketWakeupOccurred<'_>) -> Result<(), CallbackFailure> {
    let mut event = Builder::new_builder();
    event.set_atom_id(44);
    event.write_int(fields.uid).add_bool_annotation(1, true);
    write_string(&mut event, fields.interface)?;
    event.write_int(fields.ethertype);
    write_string(&mut event, Some(fields.destination_hardware_address))?;
    write_string(&mut event, fields.source_ip)?;
    write_string(&mut event, fields.destination_ip)?;
    event.write_int(fields.ip_next_header)
        .write_int(fields.source_port)
        .write_int(fields.destination_port);
    event.write();
    Ok(())
}
