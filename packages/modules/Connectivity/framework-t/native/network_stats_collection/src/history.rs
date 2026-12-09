// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.net.NetworkStatsHistory bucket state and v1/v2/v3 stream protocol.
use super::{Failure, Reader, UsageData, Writer};

#[derive(Clone)]
pub(crate) struct NetworkStatsHistory {
    pub duration: i64,
    bucket_start: Vec<i64>,
    active_time: Option<Vec<i64>>,
    rx_bytes: Vec<i64>,
    rx_packets: Vec<i64>,
    tx_bytes: Vec<i64>,
    tx_packets: Vec<i64>,
    operations: Vec<i64>,
    total_bytes: i64,
}
impl NetworkStatsHistory {
    pub(crate) fn try_clone(&self) -> Result<Self, Failure> {
        fn values(source: &[i64]) -> Result<Vec<i64>, Failure> {
            let mut result = Vec::new();
            result
                .try_reserve(source.len())
                .map_err(|_| Failure::Allocation)?;
            result.extend_from_slice(source);
            Ok(result)
        }
        Ok(Self {
            duration: self.duration,
            bucket_start: values(&self.bucket_start)?,
            active_time: self.active_time.as_ref().map(|v| values(v)).transpose()?,
            rx_bytes: values(&self.rx_bytes)?,
            rx_packets: values(&self.rx_packets)?,
            tx_bytes: values(&self.tx_bytes)?,
            tx_packets: values(&self.tx_packets)?,
            operations: values(&self.operations)?,
            total_bytes: self.total_bytes,
        })
    }
    pub(crate) fn new(duration: i64) -> Self {
        Self {
            duration,
            bucket_start: Vec::new(),
            active_time: Some(Vec::new()),
            rx_bytes: Vec::new(),
            rx_packets: Vec::new(),
            tx_bytes: Vec::new(),
            tx_packets: Vec::new(),
            operations: Vec::new(),
            total_bytes: 0,
        }
    }
    pub(crate) fn len(&self) -> usize {
        self.bucket_start.len()
    }
    pub(crate) fn start(&self) -> i64 {
        self.bucket_start.first().copied().unwrap_or(i64::MAX)
    }
    pub(crate) fn end(&self) -> i64 {
        self.bucket_start
            .last()
            .map(|v| v.wrapping_add(self.duration))
            .unwrap_or(i64::MIN)
    }
    pub(crate) fn total_bytes(&self) -> i64 {
        self.total_bytes
    }
    /// The getSummary caller requests [Long.MIN_VALUE, Long.MAX_VALUE] and supplies
    /// System.currentTimeMillis for the active-bucket proration.
    pub(crate) fn values_for_summary(&self, now: i64) -> Result<UsageData, Failure> {
        let mut entry = UsageData::default();
        for i in (0..self.len()).rev() {
            let cur_start = self.bucket_start[i];
            let mut cur_end = cur_start.wrapping_add(self.duration);
            if cur_end == i64::MIN {
                break;
            }
            if cur_start == i64::MAX {
                continue;
            }
            if cur_end > now {
                cur_end = now;
            }
            let span = cur_end.wrapping_sub(cur_start);
            if span <= 0 {
                continue;
            }
            let overlap = cur_end.wrapping_sub(cur_start);
            if overlap <= 0 {
                continue;
            }
            // The Java method visits activeTime first, even though getTotal later ignores it.
            if let Some(active) = &self.active_time {
                let value = *active.get(i).ok_or(Failure::IndexOutOfBounds)?;
                let _ = rational(value, overlap, span)?;
            }
            entry.rx_bytes =
                entry
                    .rx_bytes
                    .wrapping_add(rational(self.rx_bytes[i], overlap, span)?);
            entry.rx_packets =
                entry
                    .rx_packets
                    .wrapping_add(rational(self.rx_packets[i], overlap, span)?);
            entry.tx_bytes =
                entry
                    .tx_bytes
                    .wrapping_add(rational(self.tx_bytes[i], overlap, span)?);
            entry.tx_packets =
                entry
                    .tx_packets
                    .wrapping_add(rational(self.tx_packets[i], overlap, span)?);
            entry.operations =
                entry
                    .operations
                    .wrapping_add(rational(self.operations[i], overlap, span)?);
        }
        Ok(entry)
    }
    pub(crate) fn resample(source: &Self, duration: i64) -> Result<Self, Failure> {
        // Java's constructor preallocates estimateResizeBuckets, then records whole buckets.
        if duration == 0 {
            return Err(Failure::Arithmetic("/ by zero"));
        }
        let mut result = Self::new(duration);
        result.record_entire_history(source)?;
        Ok(result)
    }
    pub(crate) fn read(input: &mut Reader) -> Result<Self, Failure> {
        let version = input.i32()?;
        if version != 1 && version != 2 && version != 3 {
            return Err(Failure::Protocol(format!(
                "unexpected version: {}",
                version
            )));
        }
        let duration = input.i64()?;
        let (bucket_start, active_time, rx_bytes, rx_packets, tx_bytes, tx_packets, operations) =
            if version == 1 {
                let starts = read_full_array(input)?;
                let rx = read_full_array(input)?;
                let n = starts.len();
                let rxp = zeroes(n)?;
                let tx = read_full_array(input)?;
                let txp = zeroes(n)?;
                let ops = zeroes(n)?;
                (starts, None, rx, rxp, tx, txp, ops)
            } else {
                let starts = read_var_array(input)?;
                let active = if version == 3 {
                    read_var_array(input)?
                } else {
                    Some(zeroes(
                        starts
                            .as_ref()
                            .ok_or(Failure::NullPointer("bucketStart"))?
                            .len(),
                    )?)
                };
                let rx = read_var_array(input)?;
                let rxp = read_var_array(input)?;
                let tx = read_var_array(input)?;
                let txp = read_var_array(input)?;
                let ops = read_var_array(input)?;
                // Java dereferences bucketStart only after all v3 arrays were read.
                (
                    starts.ok_or(Failure::NullPointer("bucketStart"))?,
                    active,
                    rx.ok_or(Failure::NullPointer("rxBytes"))?,
                    rxp.ok_or(Failure::NullPointer("rxPackets"))?,
                    tx.ok_or(Failure::NullPointer("txBytes"))?,
                    txp.ok_or(Failure::NullPointer("txPackets"))?,
                    ops.ok_or(Failure::NullPointer("operations"))?,
                )
            };
        let n = bucket_start.len();
        let total_bytes = rx_bytes
            .iter()
            .chain(tx_bytes.iter())
            .fold(0_i64, |a, &v| a.wrapping_add(v));
        // The original length check omits activeTime, including v3 nullable activeTime.
        if rx_bytes.len() != n
            || rx_packets.len() != n
            || tx_bytes.len() != n
            || tx_packets.len() != n
            || operations.len() != n
        {
            return Err(Failure::Protocol("Mismatched history lengths".into()));
        }
        Ok(Self {
            duration,
            bucket_start,
            active_time,
            rx_bytes,
            rx_packets,
            tx_bytes,
            tx_packets,
            operations,
            total_bytes,
        })
    }
    pub(crate) fn write(&self, output: &mut Writer) -> Result<(), Failure> {
        output.i32(3)?;
        output.i64(self.duration)?;
        write_var_array(output, Some(&self.bucket_start), self.len())?;
        write_var_array(output, self.active_time.as_ref(), self.len())?;
        write_var_array(output, Some(&self.rx_bytes), self.len())?;
        write_var_array(output, Some(&self.rx_packets), self.len())?;
        write_var_array(output, Some(&self.tx_bytes), self.len())?;
        write_var_array(output, Some(&self.tx_packets), self.len())?;
        write_var_array(output, Some(&self.operations), self.len())
    }
    pub(crate) fn record_data(
        &mut self,
        start: i64,
        end: i64,
        data: UsageData,
    ) -> Result<(), Failure> {
        if data.is_negative() {
            return Err(Failure::IllegalArgument("tried recording negative data"));
        }
        if data.is_empty() {
            return Ok(());
        }
        self.ensure_buckets(start, end)?;
        if self.len() == 0 {
            return Ok(());
        }
        let mut remaining = data;
        let mut duration = end.wrapping_sub(start);
        let mut index = match self.bucket_start.binary_search(&end) {
            Ok(i) => i.saturating_add(1),
            Err(i) => i,
        }
        .min(self.len() - 1);
        loop {
            let cur_start = self.bucket_start[index];
            let cur_end = cur_start.wrapping_add(self.duration);
            if cur_end < start {
                break;
            }
            if cur_start <= end {
                let overlap = cur_end.min(end).wrapping_sub(cur_start.max(start));
                if overlap > 0 {
                    let rx = rational(remaining.rx_bytes, overlap, duration)?;
                    let rxp = rational(remaining.rx_packets, overlap, duration)?;
                    let tx = rational(remaining.tx_bytes, overlap, duration)?;
                    let txp = rational(remaining.tx_packets, overlap, duration)?;
                    let ops = rational(remaining.operations, overlap, duration)?;
                    if let Some(active) = &mut self.active_time {
                        if index >= active.len() {
                            return Err(Failure::IndexOutOfBounds);
                        }
                        active[index] = active[index].wrapping_add(overlap);
                    }
                    self.rx_bytes[index] = self.rx_bytes[index].wrapping_add(rx);
                    self.rx_packets[index] = self.rx_packets[index].wrapping_add(rxp);
                    self.tx_bytes[index] = self.tx_bytes[index].wrapping_add(tx);
                    self.tx_packets[index] = self.tx_packets[index].wrapping_add(txp);
                    self.operations[index] = self.operations[index].wrapping_add(ops);
                    remaining.rx_bytes = remaining.rx_bytes.wrapping_sub(rx);
                    remaining.rx_packets = remaining.rx_packets.wrapping_sub(rxp);
                    remaining.tx_bytes = remaining.tx_bytes.wrapping_sub(tx);
                    remaining.tx_packets = remaining.tx_packets.wrapping_sub(txp);
                    remaining.operations = remaining.operations.wrapping_sub(ops);
                    duration = duration.wrapping_sub(overlap);
                }
            }
            if index == 0 {
                break;
            }
            index -= 1;
        }
        self.total_bytes = self
            .total_bytes
            .wrapping_add(data.rx_bytes.wrapping_add(data.tx_bytes));
        Ok(())
    }
    pub(crate) fn record_entire_history(&mut self, source: &Self) -> Result<(), Failure> {
        for i in 0..source.len() {
            let data = UsageData {
                rx_bytes: source.rx_bytes[i],
                rx_packets: source.rx_packets[i],
                tx_bytes: source.tx_bytes[i],
                tx_packets: source.tx_packets[i],
                operations: source.operations[i],
            };
            self.record_data(
                source.bucket_start[i],
                source.bucket_start[i].wrapping_add(source.duration),
                data,
            )?;
        }
        Ok(())
    }
    fn ensure_buckets(&mut self, start: i64, end: i64) -> Result<(), Failure> {
        if self.duration == 0 {
            return Err(Failure::Arithmetic("/ by zero"));
        }
        let mut now = start.wrapping_sub(start % self.duration);
        let end = end.wrapping_add(self.duration.wrapping_sub(end % self.duration) % self.duration);
        // Negative durations can make the original Java loop nonterminating for malformed
        // input. This path is not a valid History producer; fail explicitly, not success.
        if self.duration < 0 && now < end {
            return Err(Failure::Arithmetic("negative bucket duration"));
        }
        while now < end {
            if let Err(i) = self.bucket_start.binary_search(&now) {
                self.reserve_one()?;
                self.bucket_start.insert(i, now);
                if let Some(active) = &mut self.active_time {
                    if i > active.len() {
                        return Err(Failure::IndexOutOfBounds);
                    }
                    active.insert(i, 0);
                }
                self.rx_bytes.insert(i, 0);
                self.rx_packets.insert(i, 0);
                self.tx_bytes.insert(i, 0);
                self.tx_packets.insert(i, 0);
                self.operations.insert(i, 0);
            }
            let next = now.wrapping_add(self.duration);
            if next <= now {
                break;
            }
            now = next;
        }
        Ok(())
    }
    fn reserve_one(&mut self) -> Result<(), Failure> {
        self.bucket_start
            .try_reserve(1)
            .map_err(|_| Failure::Allocation)?;
        if let Some(active) = &mut self.active_time {
            active.try_reserve(1).map_err(|_| Failure::Allocation)?;
        }
        self.rx_bytes
            .try_reserve(1)
            .map_err(|_| Failure::Allocation)?;
        self.rx_packets
            .try_reserve(1)
            .map_err(|_| Failure::Allocation)?;
        self.tx_bytes
            .try_reserve(1)
            .map_err(|_| Failure::Allocation)?;
        self.tx_packets
            .try_reserve(1)
            .map_err(|_| Failure::Allocation)?;
        self.operations
            .try_reserve(1)
            .map_err(|_| Failure::Allocation)
    }
    pub(crate) fn remove_buckets_starting_before(&mut self, cutoff: i64) -> Result<(), Failure> {
        let count = self
            .bucket_start
            .iter()
            .take_while(|&&v| v < cutoff)
            .count();
        if count == 0 {
            return Ok(());
        }
        self.bucket_start.drain(..count);
        if let Some(active) = &mut self.active_time {
            active.drain(..count.min(active.len()));
            let missing = self.bucket_start.len().saturating_sub(active.len());
            active
                .try_reserve(missing)
                .map_err(|_| Failure::Allocation)?;
            active.resize(self.bucket_start.len(), 0);
        }
        self.rx_bytes.drain(..count);
        self.rx_packets.drain(..count);
        self.tx_bytes.drain(..count);
        self.tx_packets.drain(..count);
        self.operations.drain(..count);
        self.total_bytes = self
            .rx_bytes
            .iter()
            .chain(self.tx_bytes.iter())
            .fold(0_i64, |a, &v| a.wrapping_add(v));
        Ok(())
    }
}
fn rational(value: i64, numerator: i64, denominator: i64) -> Result<i64, Failure> {
    if denominator == 0 {
        return Err(Failure::Arithmetic("Invalid Denominator"));
    }
    Ok(match value.checked_mul(numerator) {
        Some(v) if v == i64::MIN && denominator == -1 => i64::MIN,
        Some(v) => v / denominator,
        None => ((numerator as f64 / denominator as f64) * value as f64) as i64,
    })
}
fn read_full_array(input: &mut Reader) -> Result<Vec<i64>, Failure> {
    let count = input.i32()?;
    if count < 0 {
        return Err(Failure::Protocol("negative array size".into()));
    }
    let mut result = Vec::new();
    result
        .try_reserve(count as usize)
        .map_err(|_| Failure::Allocation)?;
    for _ in 0..count {
        result.push(input.i64()?);
    }
    Ok(result)
}
fn zeroes(count: usize) -> Result<Vec<i64>, Failure> {
    let mut result = Vec::new();
    result.try_reserve(count).map_err(|_| Failure::Allocation)?;
    result.resize(count, 0);
    Ok(result)
}
fn read_var_array(input: &mut Reader) -> Result<Option<Vec<i64>>, Failure> {
    let count = input.i32()?;
    if count == -1 {
        return Ok(None);
    }
    if count < 0 {
        return Err(Failure::Protocol("negative array size".into()));
    }
    let mut result = Vec::new();
    result
        .try_reserve(count as usize)
        .map_err(|_| Failure::Allocation)?;
    for _ in 0..count {
        let mut shift = 0;
        let mut value = 0_u64;
        loop {
            if shift >= 64 {
                return Err(Failure::Protocol("malformed long".into()));
            }
            let b = input.u8()?;
            value |= ((b & 0x7f) as u64) << shift;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
        }
        result.push(value as i64);
    }
    Ok(Some(result))
}
fn write_var_array(
    output: &mut Writer,
    values: Option<&Vec<i64>>,
    count: usize,
) -> Result<(), Failure> {
    let Some(values) = values else { return output.i32(-1); };
    if count > values.len() {
        return Err(Failure::IllegalArgument("size larger than length"));
    }
    output.i32(count as i32)?;
    for &value in &values[..count] {
        let mut value = value as u64;
        loop {
            if value & !0x7f == 0 {
                output.u8(value as u8)?;
                break;
            }
            output.u8(((value as u8) & 0x7f) | 0x80)?;
            value >>= 7;
        }
    }
    Ok(())
}
