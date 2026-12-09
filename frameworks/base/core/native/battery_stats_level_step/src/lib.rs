// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The shared `android.os.BatteryStats.LevelStepTracker` value and Parcel layout.
//!
//! The owning BatteryStatsImpl supplies its original Parcel. This value does not own a
//! second serialization buffer or a BatteryStats service state.

use std::fmt;

/// The narrow `Parcel.readInt/readLong/writeInt/writeLong` operations used by the value.
pub trait LevelStepParcel {
    /// Reads one signed Java `int` from the current Parcel position.
    fn read_i32(&mut self) -> i32;
    /// Reads one signed Java `long` from the current Parcel position.
    fn read_i64(&mut self) -> i64;
    /// Writes one signed Java `int` at the current Parcel position.
    fn write_i32(&mut self, value: i32) -> Result<(), String>;
    /// Writes one signed Java `long` at the current Parcel position.
    fn write_i64(&mut self, value: i64) -> Result<(), String>;
}

/// A `LevelStepTracker` Parcel failure, retaining the original format-error boundary.
#[derive(Debug)]
pub enum LevelStepError {
    /// The input count exceeds the tracker's fixed `mStepDurations.length`.
    ParcelFormat(i32),
    /// The underlying Parcel rejected a write.
    Parcel(String),
}

impl fmt::Display for LevelStepError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ParcelFormat(count) => {
                write!(formatter, "more step durations than available: {count}")
            }
            Self::Parcel(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for LevelStepError {}

/// The fixed-capacity LevelStepTracker used by BatteryStatsImpl summaries.
pub struct LevelStepTracker {
    last_step_time: i64,
    num_step_durations: i32,
    step_durations: Vec<i64>,
}

impl LevelStepTracker {
    /// `new LevelStepTracker(mNumStepDurations, mStepDurations)` takes only the live prefix
    /// when BatteryStatsImpl moves daily steps into a DailyItem.
    pub fn daily_snapshot(&self) -> Result<Self, LevelStepError> {
        let count = usize::try_from(self.num_step_durations)
            .map_err(|_| LevelStepError::ParcelFormat(self.num_step_durations))?;
        let steps = self.step_durations.get(..count)
            .ok_or(LevelStepError::ParcelFormat(self.num_step_durations))?.to_vec();
        Ok(Self { last_step_time: -1, num_step_durations: self.num_step_durations,
            step_durations: steps })
    }

    /// BatteryStats.LevelStepTracker.encodeEntryAt for daily TypedXml `v`. The original
    /// appendHex omits leading zeroes, including every digit of a zero value.
    pub fn encode_entry_at(&self, index: usize) -> String {
        let item = self.step_durations[index] as u64;
        let initial = ((item >> 48) & 0xff) as u8;
        let modified = ((item >> 56) & 0xff) as u8;
        let mut encoded = String::new();
        if let Some(state) = [b'f', b'o', b'd', b'z'].get(usize::from(initial & 0x03)) {
            encoded.push(char::from(*state));
        }
        if initial & 0x04 != 0 { encoded.push('p'); }
        if initial & 0x08 != 0 { encoded.push('i'); }
        if let Some(state) = [b'F', b'O', b'D', b'Z'].get(usize::from(modified & 0x03)) {
            encoded.push(char::from(*state));
        }
        if modified & 0x04 != 0 { encoded.push('P'); }
        if modified & 0x08 != 0 { encoded.push('I'); }
        encoded.push('-');
        let level = (item >> 40) & 0xff;
        if level != 0 { encoded.push_str(&format!("{level:x}")); }
        encoded.push('-');
        let duration = item & 0x000000ffffffffff;
        if duration != 0 { encoded.push_str(&format!("{duration:x}")); }
        encoded
    }

    /// BatteryStats.LevelStepTracker.decodeEntryAt. Java scans UTF-16 code units, shifts
    /// for every non-separator code unit and ignores non-hex digits after the two separators.
    pub fn decode_entry_at(&mut self, index: usize, value: &[u16]) {
        let mut cursor = 0;
        let mut decoded = 0_u64;
        while let Some(&unit) = value.get(cursor) {
            if unit == u16::from(b'-') { break; }
            cursor += 1;
            let bit = match unit {
                0x66 => 0_u64 << 48, // f
                0x6f => 1_u64 << 48, // o
                0x64 => 2_u64 << 48, // d
                0x7a => 3_u64 << 48, // z
                0x70 => 4_u64 << 48, // p
                0x69 => 8_u64 << 48, // i
                0x46 => 0_u64 << 56, // F
                0x4f => 1_u64 << 56, // O
                0x44 => 2_u64 << 56, // D
                0x5a => 3_u64 << 56, // Z
                0x50 => 4_u64 << 56, // P
                0x49 => 8_u64 << 56, // I
                _ => 0,
            };
            decoded |= bit;
        }
        cursor = cursor.saturating_add(1);
        let mut level = 0_u64;
        while let Some(&unit) = value.get(cursor) {
            if unit == u16::from(b'-') { break; }
            cursor += 1;
            level = level.wrapping_shl(4);
            if let Some(digit) = hex_digit(unit) { level = level.wrapping_add(digit); }
        }
        decoded |= (level << 40) & 0x0000ff0000000000;
        cursor = cursor.saturating_add(1);
        let mut duration = 0_u64;
        while let Some(&unit) = value.get(cursor) {
            if unit == u16::from(b'-') { break; }
            cursor += 1;
            duration = duration.wrapping_shl(4);
            if let Some(digit) = hex_digit(unit) { duration = duration.wrapping_add(digit); }
        }
        self.step_durations[index] = (decoded | (duration & 0x000000ffffffffff)) as i64;
    }

    /// Sets the count after daily XML has decoded the valid `v` attributes in order.
    pub fn finish_daily_decode(&mut self, count: usize) -> Result<(), LevelStepError> {
        if count > self.step_durations.len() {
            return Err(LevelStepError::ParcelFormat(count as i32));
        }
        self.num_step_durations = i32::try_from(count)
            .map_err(|_| LevelStepError::ParcelFormat(i32::MAX))?;
        Ok(())
    }

    /// Original `init` keeps the fixed backing array and clears only the live cursor.
    pub fn init(&mut self) {
        self.last_step_time = -1;
        self.num_step_durations = 0;
    }

    /// Constructs the original fixed-length long array; the last step time starts at -1.
    pub fn new(max_level_steps: usize) -> Self {
        Self {
            last_step_time: -1,
            num_step_durations: 0,
            step_durations: vec![0; max_level_steps],
        }
    }

    /// Returns the signed count as stored in the original Parcel.
    pub fn num_step_durations(&self) -> i32 {
        self.num_step_durations
    }

    /// Returns the fixed-capacity backing array, including unused elements.
    pub fn step_durations(&self) -> &[i64] {
        &self.step_durations
    }

    /// Returns the non-serialized timestamp used by the original tracker update path.
    pub fn last_step_time(&self) -> i64 {
        self.last_step_time
    }

    /// `LevelStepTracker.readFromParcel`: over-capacity is a ParcelFormatException;
    /// a negative signed count is retained and reads no entries, as in the Java loop.
    pub fn read_from_parcel(
        &mut self,
        input: &mut impl LevelStepParcel,
    ) -> Result<(), LevelStepError> {
        let count = input.read_i32();
        if usize::try_from(count).map_or(false, |count| count > self.step_durations.len()) {
            return Err(LevelStepError::ParcelFormat(count));
        }
        self.num_step_durations = count;
        for entry in self.step_durations.iter_mut().take(count.max(0) as usize) {
            *entry = input.read_i64();
        }
        Ok(())
    }

    /// `LevelStepTracker.writeToParcel`: count then exactly that many entries.
    pub fn write_to_parcel(&self, output: &mut impl LevelStepParcel) -> Result<(), LevelStepError> {
        let count = self.num_step_durations;
        output.write_i32(count).map_err(LevelStepError::Parcel)?;
        for entry in self.step_durations.iter().take(count.max(0) as usize) {
            output.write_i64(*entry).map_err(LevelStepError::Parcel)?;
        }
        Ok(())
    }
}

fn hex_digit(unit: u16) -> Option<u64> {
    match unit {
        0x30..=0x39 => Some(u64::from(unit - 0x30)),
        0x61..=0x66 => Some(u64::from(unit - 0x61 + 10)),
        0x41..=0x46 => Some(u64::from(unit - 0x41 + 10)),
        _ => None,
    }
}
