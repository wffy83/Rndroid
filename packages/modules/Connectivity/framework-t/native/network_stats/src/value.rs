// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached NetworkStats row algebra, preserving row order, matching and Java long arithmetic.
#[cfg(target_os = "android")]
use crate::native_system;
#[cfg(not(target_os = "android"))]
use native_system_sdk as native_system;

#[cfg(target_os = "android")]
use crate::native_long;
#[cfg(not(target_os = "android"))]
use native_long_client as native_long;
use std::collections::TryReserveError;
use native_throwable_print_abi::{BorrowedException, Cause};

/// Original data-sized allocation failure in NetworkStats.dump/CharArrayWriter.
pub struct DumpAllocation {
    _allocation: TryReserveError,
    original: native_handler_runtime::CallbackFailure,
}
// The immutable shared Throwable leaf is protected by this owned lease.
unsafe impl Send for DumpAllocation {}
unsafe impl Sync for DumpAllocation {}
impl DumpAllocation {
    fn new(allocation: TryReserveError) -> Self {
        Self { _allocation: allocation, original: native_throwable_sdk::out_of_memory_failure() }
    }
    /// Borrow the original producer's OOME class and capture while this lease is live.
    pub fn readout(&self) -> BorrowedException {
        native_throwable_sdk::borrowed_readout(&self.original)
            .unwrap_or(BorrowedException::UNAVAILABLE)
    }
    /// Transfers an independent lease of this same OOME; this adapter then drops its local lease.
    pub fn into_cause(self) -> Cause {
        native_throwable_sdk::retained_cause(&self.original)
            .expect("original OutOfMemoryError constructor readout")
    }
}
impl std::fmt::Display for DumpAllocation {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("java.lang.OutOfMemoryError")
    }
}
impl std::fmt::Debug for DumpAllocation {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, out)
    }
}
impl std::error::Error for DumpAllocation {}

/// Original NetworkStats.dump/toString value failure; no service-local string formatter exists.
#[derive(Debug)]
pub enum DumpError {
    /// The System.lineSeparator field has not completed its original initialization.
    MissingLineSeparator,
    /// A data-sized CharArrayWriter/StringBuilder allocation could not complete.
    Allocation(DumpAllocation),
}
impl From<TryReserveError> for DumpError {
    fn from(error: TryReserveError) -> Self { Self::Allocation(DumpAllocation::new(error)) }
}
impl DumpError {
    /// Original producer readout when the data-sized write failed with OutOfMemoryError.
    pub fn exception_readout(&self) -> Option<BorrowedException> {
        match self { Self::Allocation(error) => Some(error.readout()),
            Self::MissingLineSeparator => None }
    }
}
impl std::fmt::Display for DumpError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingLineSeparator => out.write_str("System.lineSeparator unavailable"),
            Self::Allocation(error) => error.fmt(out),
        }
    }
}
impl std::error::Error for DumpError {}

struct LineSeparator(native_system::LineSeparator);
impl LineSeparator {
    fn get() -> Result<Self, DumpError> {
        native_system::line_separator().map(Self).ok_or(DumpError::MissingLineSeparator)
    }
    fn units(&self) -> &[u16] {
        self.0.units()
    }
}

fn append_ascii(output: &mut Vec<u16>, value: &str) -> Result<(), TryReserveError> {
    debug_assert!(value.is_ascii());
    output.try_reserve(value.len())?;
    output.extend(value.bytes().map(u16::from));
    Ok(())
}
fn append_units(output: &mut Vec<u16>, value: &[u16]) -> Result<(), TryReserveError> {
    output.try_reserve(value.len())?;
    output.extend_from_slice(value);
    Ok(())
}
fn append_decimal(output: &mut Vec<u16>, value: i64) -> Result<(), TryReserveError> {
    // libcore Long's shared helper requires 20 free UTF-16 units, including a minus sign.
    output.try_reserve(20)?;
    native_long::append_decimal(output, value);
    Ok(())
}
fn append_tag(output: &mut Vec<u16>, value: i32) -> Result<(), TryReserveError> {
    append_ascii(output, "0x")?;
    let mut digits = [0_u16; 8];
    let mut at = digits.len();
    let mut number = value as u32;
    loop {
        at -= 1;
        let digit = (number & 15) as u16;
        digits[at] = if digit < 10 { 48 + digit } else { 87 + digit };
        number >>= 4;
        if number == 0 { break; }
    }
    append_units(output, &digits[at..])
}
fn set_name(value: i32) -> &'static str {
    match value { -1 => "ALL", 0 => "DEFAULT", 1 => "FOREGROUND",
        1001 => "DBG_VPN_IN", 1002 => "DBG_VPN_OUT", _ => "UNKNOWN" }
}
fn state_name(value: i32) -> &'static str {
    match value { -1 => "ALL", 0 => "NO", 1 => "YES", _ => "UNKNOWN" }
}

/// NetworkStats.Entry. Interface names retain nullable UTF-16 String values.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entry {
    /// Original iface, with None representing IFACE_ALL.
    pub iface: Option<Vec<u16>>,
    /// Original UID, including UID_ALL / UID_TETHERING.
    pub uid: i32,
    /// Counter set.
    pub set: i32,
    /// Socket tag.
    pub tag: i32,
    /// Metered classification.
    pub metered: i32,
    /// Roaming classification.
    pub roaming: i32,
    /// Default-network classification.
    pub default_network: i32,
    /// Received byte counter.
    pub rx_bytes: i64,
    /// Received packet counter.
    pub rx_packets: i64,
    /// Transmitted byte counter.
    pub tx_bytes: i64,
    /// Transmitted packet counter.
    pub tx_packets: i64,
    /// Operation count, separate from packet counts.
    pub operations: i64,
}

impl Entry {
    fn same_key(&self, other: &Self) -> bool {
        self.uid == other.uid
            && self.set == other.set
            && self.tag == other.tag
            && self.metered == other.metered
            && self.roaming == other.roaming
            && self.default_network == other.default_network
            && self.iface == other.iface
    }

    /// Original Entry.isNegative, including operations.
    pub fn is_negative(&self) -> bool {
        self.rx_bytes < 0
            || self.rx_packets < 0
            || self.tx_bytes < 0
            || self.tx_packets < 0
            || self.operations < 0
    }

    /// Original Entry.isEmpty, including operations.
    pub fn is_empty(&self) -> bool {
        self.rx_bytes == 0
            && self.rx_packets == 0
            && self.tx_bytes == 0
            && self.tx_packets == 0
            && self.operations == 0
    }

    fn add(&mut self, other: &Self) {
        self.rx_bytes = self.rx_bytes.wrapping_add(other.rx_bytes);
        self.rx_packets = self.rx_packets.wrapping_add(other.rx_packets);
        self.tx_bytes = self.tx_bytes.wrapping_add(other.tx_bytes);
        self.tx_packets = self.tx_packets.wrapping_add(other.tx_packets);
        self.operations = self.operations.wrapping_add(other.operations);
    }

    fn subtract(&mut self, other: &Self) {
        self.rx_bytes = self.rx_bytes.wrapping_sub(other.rx_bytes);
        self.rx_packets = self.rx_packets.wrapping_sub(other.rx_packets);
        self.tx_bytes = self.tx_bytes.wrapping_sub(other.tx_bytes);
        self.tx_packets = self.tx_packets.wrapping_sub(other.tx_packets);
        self.operations = self.operations.wrapping_sub(other.operations);
    }

    fn clamp_negative(&mut self) {
        self.rx_bytes = self.rx_bytes.max(0);
        self.rx_packets = self.rx_packets.max(0);
        self.tx_bytes = self.tx_bytes.max(0);
        self.tx_packets = self.tx_packets.max(0);
        self.operations = self.operations.max(0);
    }
}

/// One mutable NetworkStats object. Explicit clones copy rows, never a shared service state.
#[derive(Clone, Debug)]
pub struct NetworkStats {
    elapsed_realtime: i64,
    rows: Vec<Entry>,
}

impl NetworkStats {
    /// Exact reached `toString` text as original UTF-16: dump("", PrintWriter(CharArrayWriter)).
    /// It preserves nullable/unpaired-surrogate interface strings, Java row order, class
    /// enum/hex spellings and the retained shared System.lineSeparator for each println.
    pub fn to_string_utf16(&self) -> Result<Vec<u16>, DumpError> {
        let separator = LineSeparator::get()?;
        let mut output = Vec::new();
        append_ascii(&mut output, "NetworkStats: elapsedRealtime=")?;
        append_decimal(&mut output, self.elapsed_realtime)?;
        append_units(&mut output, separator.units())?;
        for (index, row) in self.rows.iter().enumerate() {
            append_ascii(&mut output, "  [")?;
            append_decimal(&mut output, index as i64)?;
            append_ascii(&mut output, "] iface=")?;
            if let Some(iface) = &row.iface {
                append_units(&mut output, iface)?;
            } else { append_ascii(&mut output, "null")?; }
            append_ascii(&mut output, " uid=")?;
            append_decimal(&mut output, i64::from(row.uid))?;
            append_ascii(&mut output, " set=")?;
            append_ascii(&mut output, set_name(row.set))?;
            append_ascii(&mut output, " tag=")?;
            append_tag(&mut output, row.tag)?;
            append_ascii(&mut output, " metered=")?;
            append_ascii(&mut output, state_name(row.metered))?;
            append_ascii(&mut output, " roaming=")?;
            append_ascii(&mut output, state_name(row.roaming))?;
            append_ascii(&mut output, " defaultNetwork=")?;
            append_ascii(&mut output, state_name(row.default_network))?;
            append_ascii(&mut output, " rxBytes=")?;
            append_decimal(&mut output, row.rx_bytes)?;
            append_ascii(&mut output, " rxPackets=")?;
            append_decimal(&mut output, row.rx_packets)?;
            append_ascii(&mut output, " txBytes=")?;
            append_decimal(&mut output, row.tx_bytes)?;
            append_ascii(&mut output, " txPackets=")?;
            append_decimal(&mut output, row.tx_packets)?;
            append_ascii(&mut output, " operations=")?;
            append_decimal(&mut output, row.operations)?;
            append_units(&mut output, separator.units())?;
        }
        Ok(output)
    }
    /// New empty snapshot at the caller's elapsed-realtime sample.
    pub fn new(elapsed_realtime: i64) -> Self {
        Self {
            elapsed_realtime,
            rows: Vec::new(),
        }
    }

    /// Original elapsed-realtime value, or delta for a subtraction result.
    pub fn elapsed_realtime(&self) -> i64 {
        self.elapsed_realtime
    }

    /// Factory updates the time before folding new BPF rows into its persistent snapshot.
    pub fn set_elapsed_realtime(&mut self, value: i64) {
        self.elapsed_realtime = value;
    }

    /// Rows retain original insertion/filter order; duplicate keys remain possible.
    pub fn rows(&self) -> &[Entry] {
        &self.rows
    }

    /// Original insertEntry does not combine matching rows or reject negative counters.
    pub fn insert_entry(&mut self, entry: Entry) {
        self.rows.push(entry);
    }

    /// Original findIndex selects the first matching row.
    pub fn find_index(&self, key: &Entry) -> Option<usize> {
        self.rows.iter().position(|row| row.same_key(key))
    }

    /// Original subtraction search alternates around the left row's index. With duplicate
    /// keys this is observably different from simply calling findIndex.
    pub fn find_index_hinted(&self, key: &Entry, hint: usize) -> Option<usize> {
        let size = self.rows.len();
        for offset in 0..size {
            let half = offset / 2;
            let index = if offset % 2 == 0 {
                (hint + half) % size
            } else {
                (size + hint - half - 1) % size
            };
            if self.rows[index].same_key(key) {
                return Some(index);
            }
        }
        None
    }

    /// Original combineValues also inserts zero/negative new rows; its comment is not a filter.
    pub fn combine_values(&mut self, entry: &Entry) {
        if let Some(index) = self.find_index(entry) {
            self.rows[index].add(entry);
        } else {
            self.rows.push(entry.clone());
        }
    }

    /// Preserve source row traversal and first matching target row for every contribution.
    pub fn combine_all_values(&mut self, other: &Self) {
        for entry in &other.rows {
            self.combine_values(entry);
        }
    }

    /// Original subtract: notify on negative time before rows, and on negative row counters
    /// before clamping. A failing observer escapes at that exact point, not as an empty result.
    pub fn subtract<E>(
        &self,
        right: &Self,
        mut observer: impl FnMut(&Self, i32, &Self, i32) -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut elapsed = self.elapsed_realtime.wrapping_sub(right.elapsed_realtime);
        if elapsed < 0 {
            observer(self, -1, right, -1)?;
            elapsed = 0;
        }
        let mut result = Self::new(elapsed);
        for (index, source) in self.rows.iter().enumerate() {
            let mut entry = source.clone();
            let found = right.find_index_hinted(&entry, index);
            if let Some(other) = found {
                entry.subtract(&right.rows[other]);
            }
            if entry.is_negative() {
                observer(
                    self,
                    index as i32,
                    right,
                    found.map_or(-1, |value| value as i32),
                )?;
                entry.clamp_negative();
            }
            result.insert_entry(entry);
        }
        Ok(result)
    }

    /// Original null INTERFACES_ALL differs from a real empty interface list.
    pub fn filter(&mut self, uid: i32, interfaces: Option<&[Option<Vec<u16>>]>, tag: i32) {
        self.rows.retain(|entry| {
            (uid == -1 || uid == entry.uid)
                && (tag == -1 || tag == entry.tag)
                && interfaces.map_or(true, |names| names.contains(&entry.iface))
        });
    }

    /// Android14's 464xlat adjustment mutates stacked rows only. Its baseTraffic and map
    /// parameters are unused by the original implementation; no interface-map snapshot needed.
    pub fn apply_464xlat_adjustments(&mut self) {
        for row in &mut self.rows {
            if row.iface.as_ref().map_or(false, |name| name.starts_with(&[118, 52, 45])) {
                row.rx_bytes = row.rx_bytes.wrapping_add(row.rx_packets.wrapping_mul(20));
                row.tx_bytes = row.tx_bytes.wrapping_add(row.tx_packets.wrapping_mul(20));
            }
        }
    }

    /// Original UID removal keeps every other row in order.
    pub fn remove_uids(&mut self, uids: &[i32]) {
        self.rows.retain(|entry| !uids.contains(&entry.uid));
    }
}
