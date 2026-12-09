// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PackedIntVector/PackedObjectVector row gaps. These are private
//! DynamicLayout storage, not a replacement text/line-break authority. Their
//! arrays never escape; object cells retain the original stale gap references.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;

/// Primitive failure facts are converted after the caller releases its short
/// DynamicLayout field borrow, never while a callback/monitor is held here.
pub(super) enum Error {
    Cell(i32, i32), Row(i32), ValueCount(usize), Delete(i32, i32),
    Array(i32, usize), NegativeSize(i32), DivisionByZero, Allocation,
}
impl Error {
    pub(super) fn into_failure(self) -> CallbackFailure {
        match self {
            Self::Cell(row, column) | Self::Delete(row, column) => index_failure(format!("{row}, {column}")),
            Self::Row(row) => index_failure(format!("row {row}")),
            Self::ValueCount(count) => index_failure(format!("value count {count}")),
            Self::Array(index, length) => native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &format!("length={length}; index={index}").to_utf16_vec())),
            Self::NegativeSize(size) => native_throwable_sdk::negative_array_size_message(Some(
                &size.to_string().to_utf16_vec())),
            Self::DivisionByZero => native_throwable_sdk::arithmetic_message(Some(
                &"divide by zero".to_utf16_vec())),
            Self::Allocation => native_throwable_sdk::out_of_memory_failure(),
        }
    }
}
fn index_failure(message: String) -> CallbackFailure {
    native_throwable_sdk::index_out_of_bounds_message(Some(&message.to_utf16_vec()))
}
fn array<T: Default + Clone>(length: i32) -> Result<Vec<T>, Error> {
    if length < 0 { return Err(Error::NegativeSize(length)); }
    let mut values = Vec::new();
    values.try_reserve_exact(length as usize).map_err(|_| Error::Allocation)?;
    values.resize(length as usize, T::default()); Ok(values)
}
fn read<T: Clone>(values: &[T], at: i32) -> Result<T, Error> {
    values.get(at as usize).cloned().ok_or(Error::Array(at, values.len()))
}
fn write<T>(values: &mut [T], at: i32, value: T) -> Result<(), Error> {
    let length = values.len();
    *values.get_mut(at as usize).ok_or(Error::Array(at, length))? = value; Ok(())
}
fn growth(size: i32) -> i32 { if size <= 4 { 8 } else { size.wrapping_mul(2) } }

pub(super) struct Ints {
    columns: i32, rows: i32, gap_start: i32, gap_length: i32,
    values: Option<Vec<i32>>, value_gap: Vec<i32>,
}
impl Ints {
    pub(super) fn new(columns: i32) -> Result<Self, Error> {
        Ok(Self { columns, rows: 0, gap_start: 0, gap_length: 0,
            values: None, value_gap: array(columns.wrapping_mul(2))? })
    }
    pub(super) fn size(&self) -> i32 { self.rows.wrapping_sub(self.gap_length) }
    pub(super) fn get(&self, mut row: i32, column: i32) -> Result<i32, Error> {
        if row | column < 0 || row >= self.size() || column >= self.columns {
            return Err(Error::Cell(row, column));
        }
        if row >= self.gap_start { row = row.wrapping_add(self.gap_length); }
        let mut value = read(self.values.as_deref().unwrap_or(&[]), row.wrapping_mul(self.columns).wrapping_add(column))?;
        if row >= read(&self.value_gap, column)? {
            value = value.wrapping_add(read(&self.value_gap, column.wrapping_add(self.columns))?);
        }
        Ok(value)
    }
    fn set_internal(&mut self, mut row: i32, column: i32, mut value: i32) -> Result<(), Error> {
        if row >= self.gap_start { row = row.wrapping_add(self.gap_length); }
        if row >= read(&self.value_gap, column)? {
            value = value.wrapping_sub(read(&self.value_gap, column.wrapping_add(self.columns))?);
        }
        write(self.values.as_deref_mut().unwrap_or(&mut []), row.wrapping_mul(self.columns).wrapping_add(column), value)
    }
    pub(super) fn adjust(&mut self, mut row: i32, column: i32, delta: i32) -> Result<(), Error> {
        if row | column < 0 || row > self.size() || column >= self.columns {
            return Err(Error::Cell(row, column));
        }
        if row >= self.gap_start { row = row.wrapping_add(self.gap_length); }
        self.move_value_gap(column, row)?;
        let at = column.wrapping_add(self.columns);
        let value = read(&self.value_gap, at)?.wrapping_add(delta);
        write(&mut self.value_gap, at, value)
    }
    pub(super) fn insert(&mut self, row: i32, values: Option<&[i32]>) -> Result<(), Error> {
        if row < 0 || row > self.size() { return Err(Error::Row(row)); }
        if let Some(values) = values { if (values.len() as i32) < self.columns { return Err(Error::ValueCount(values.len())); } }
        self.move_row_gap(row)?;
        if self.gap_length == 0 { self.grow()?; }
        self.gap_start = self.gap_start.wrapping_add(1);
        self.gap_length = self.gap_length.wrapping_sub(1);
        for column in (0..self.columns).rev() {
            self.set_internal(row, column, match values { Some(values) => read(values, column)?, None => 0 })?;
        }
        Ok(())
    }
    pub(super) fn delete(&mut self, row: i32, count: i32) -> Result<(), Error> {
        if row | count < 0 || row.wrapping_add(count) > self.size() { return Err(Error::Delete(row, count)); }
        self.move_row_gap(row.wrapping_add(count))?;
        self.gap_start = self.gap_start.wrapping_sub(count);
        self.gap_length = self.gap_length.wrapping_add(count); Ok(())
    }
    fn grow(&mut self) -> Result<(), Error> {
        let mut values = array(growth(self.size()).wrapping_mul(self.columns))?;
        if self.columns == 0 { return Err(Error::DivisionByZero); }
        let rows = values.len() as i32 / self.columns;
        let after = self.rows.wrapping_sub(self.gap_start.wrapping_add(self.gap_length));
        if let Some(old) = &self.values {
            for at in 0..self.columns.wrapping_mul(self.gap_start) { write(&mut values, at, read(old, at)?)?; }
            for at in 0..after.wrapping_mul(self.columns) {
                write(&mut values, rows.wrapping_sub(after).wrapping_mul(self.columns).wrapping_add(at),
                    read(old, self.rows.wrapping_sub(after).wrapping_mul(self.columns).wrapping_add(at))?)?;
            }
        }
        for column in 0..self.columns {
            if read(&self.value_gap, column)? >= self.gap_start {
                let value = read(&self.value_gap, column)?.wrapping_add(rows.wrapping_sub(self.rows));
                write(&mut self.value_gap, column, value.max(self.gap_start))?;
            }
        }
        self.gap_length = self.gap_length.wrapping_add(rows.wrapping_sub(self.rows));
        self.rows = rows; self.values = Some(values); Ok(())
    }
    fn move_value_gap(&mut self, column: i32, where_: i32) -> Result<(), Error> {
        let old = read(&self.value_gap, column)?;
        if where_ == old { return Ok(()); }
        let delta = read(&self.value_gap, column.wrapping_add(self.columns))?;
        let values = self.values.as_deref_mut().unwrap_or(&mut []);
        let (start, end, delta) = if where_ > old { (old, where_, delta) } else { (where_, old, delta.wrapping_neg()) };
        for row in start..end {
            let at = row.wrapping_mul(self.columns).wrapping_add(column);
            let value = read(values, at)?.wrapping_add(delta); write(values, at, value)?;
        }
        write(&mut self.value_gap, column, where_)
    }
    fn move_row_gap(&mut self, where_: i32) -> Result<(), Error> {
        if where_ == self.gap_start { return Ok(()); }
        let gap_end = self.gap_start.wrapping_add(self.gap_length);
        let (start, end, reverse) = if where_ > self.gap_start {
            (gap_end, gap_end.wrapping_add(where_.wrapping_sub(self.gap_start)), false)
        } else { (where_, self.gap_start, true) };
        for offset in 0..end.wrapping_sub(start) {
            let row = if reverse { end.wrapping_sub(1).wrapping_sub(offset) } else { start.wrapping_add(offset) };
            let destination = if reverse { row.wrapping_sub(where_).wrapping_add(gap_end).wrapping_sub(self.gap_start.wrapping_sub(where_)) }
                else { row.wrapping_sub(gap_end).wrapping_add(self.gap_start) };
            for column in 0..self.columns {
                let values = self.values.as_deref_mut().unwrap_or(&mut []);
                let mut value = read(values, row.wrapping_mul(self.columns).wrapping_add(column))?;
                let gap = read(&self.value_gap, column)?;
                let delta = read(&self.value_gap, column.wrapping_add(self.columns))?;
                if row >= gap { value = value.wrapping_add(delta); }
                if destination >= gap { value = value.wrapping_sub(delta); }
                write(values, destination.wrapping_mul(self.columns).wrapping_add(column), value)?;
            }
        }
        self.gap_start = where_; Ok(())
    }
}

pub(super) struct Objects<T> { columns: i32, rows: i32, gap_start: i32, gap_length: i32, values: Vec<T> }
impl<T: Clone + Default> Objects<T> {
    pub(super) fn new(columns: i32) -> Self {
        Self { columns, rows: 0, gap_start: 0, gap_length: 0, values: Vec::new() }
    }
    pub(super) fn size(&self) -> i32 { self.rows.wrapping_sub(self.gap_length) }
    pub(super) fn get(&self, mut row: i32, column: i32) -> Result<T, Error> {
        if row >= self.gap_start { row = row.wrapping_add(self.gap_length); }
        read(&self.values, row.wrapping_mul(self.columns).wrapping_add(column))
    }
    fn set(&mut self, mut row: i32, column: i32, value: T) -> Result<(), Error> {
        if row >= self.gap_start { row = row.wrapping_add(self.gap_length); }
        write(&mut self.values, row.wrapping_mul(self.columns).wrapping_add(column), value)
    }
    pub(super) fn insert(&mut self, row: i32, values: Option<&[T]>) -> Result<(), Error> {
        self.move_row_gap(row)?;
        if self.gap_length == 0 { self.grow()?; }
        self.gap_start = self.gap_start.wrapping_add(1);
        self.gap_length = self.gap_length.wrapping_sub(1);
        // Unlike IntVector, original ObjectVector has no early row/value-count
        // guard and writes from left to right. A short source keeps its prefix.
        for column in 0..self.columns {
            self.set(row, column, match values { Some(values) => read(values, column)?, None => T::default() })?;
        }
        Ok(())
    }
    pub(super) fn delete(&mut self, row: i32, count: i32) -> Result<(), Error> {
        self.move_row_gap(row.wrapping_add(count))?;
        self.gap_start = self.gap_start.wrapping_sub(count);
        self.gap_length = self.gap_length.wrapping_add(count); Ok(())
    }
    fn grow(&mut self) -> Result<(), Error> {
        let mut values = array(growth(self.size()).wrapping_mul(self.columns))?;
        if self.columns == 0 { return Err(Error::DivisionByZero); }
        let rows = values.len() as i32 / self.columns;
        let after = self.rows.wrapping_sub(self.gap_start.wrapping_add(self.gap_length));
        for at in 0..self.columns.wrapping_mul(self.gap_start) { write(&mut values, at, read(&self.values, at)?)?; }
        for at in 0..after.wrapping_mul(self.columns) {
            write(&mut values, rows.wrapping_sub(after).wrapping_mul(self.columns).wrapping_add(at),
                read(&self.values, self.rows.wrapping_sub(after).wrapping_mul(self.columns).wrapping_add(at))?)?;
        }
        self.gap_length = self.gap_length.wrapping_add(rows.wrapping_sub(self.rows));
        self.rows = rows; self.values = values; Ok(())
    }
    fn move_row_gap(&mut self, where_: i32) -> Result<(), Error> {
        if where_ == self.gap_start { return Ok(()); }
        let gap_end = self.gap_start.wrapping_add(self.gap_length);
        let (start, end, reverse) = if where_ > self.gap_start {
            (gap_end, gap_end.wrapping_add(where_.wrapping_sub(self.gap_start)), false)
        } else { (where_, self.gap_start, true) };
        for offset in 0..end.wrapping_sub(start) {
            let row = if reverse { end.wrapping_sub(1).wrapping_sub(offset) } else { start.wrapping_add(offset) };
            let destination = if reverse { row.wrapping_sub(where_).wrapping_add(gap_end).wrapping_sub(self.gap_start.wrapping_sub(where_)) }
                else { row.wrapping_sub(gap_end).wrapping_add(self.gap_start) };
            for column in 0..self.columns {
                let value = read(&self.values, row.wrapping_mul(self.columns).wrapping_add(column))?;
                write(&mut self.values, destination.wrapping_mul(self.columns).wrapping_add(column), value)?;
            }
        }
        self.gap_start = where_; Ok(())
    }
}
