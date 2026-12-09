// Copyright (C) 2007 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete MonthDisplayHelper.java. All date/zone/default/week operations stay
//! in the same Core Calendar/Gregorian owners; no local calendar arithmetic.
//! week_start / final scalar / original display preference / helper end.
//! calendar / owned member / one constructor-selected original Calendar / helper end.
//! days/previous_days/offset / mutable scalar members / original cached values / helper end.
//! Like the original this object is not thread safe. No field loan spans virtual dispatch.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::native_calendar::{get_instance_owned, SelectedCalendar};
use native_handler_runtime::CallbackFailure;
use std::cell::Cell;
/// Same original failure, including a failed Calendar constructor's actual Throwable.
pub type Result<T> = std::result::Result<T, CallbackFailure>;
/// Original month-grid helper, with its one original Calendar and three caches.
pub struct MonthDisplayHelper {
    pub(super) week_start: i32,
    pub(super) calendar: SelectedCalendar,
    pub(super) days: Cell<i32>,
    pub(super) previous_days: Cell<i32>,
    pub(super) offset: Cell<i32>,
}
impl MonthDisplayHelper {
    /// Original two-argument constructor uses Calendar.SUNDAY.
    pub fn new(year: i32, month: i32) -> Result<Self> {
        Self::with_week_start(year, month, 1)
    }
    /// Original three-argument constructor, including week validation before any Calendar input.
    pub fn with_week_start(year: i32, month: i32, week_start: i32) -> Result<Self> {
        let result = Self::construct_fields(year, month, week_start)?;
        recalculate(&result)?;
        Ok(result)
    }
    // Same parent constructor prefix for the actual DayOfMonthCursor subclass.
    // The child's zero-initialized scalars exist before the constructor's virtual call.
    pub(super) fn construct_fields(year: i32, month: i32, week_start: i32) -> Result<Self> {
        if !(1..=7).contains(&week_start) {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        let calendar = get_instance_owned().map_err(|error| error.into_callback_failure())?;
        calendar.set_field(1, year)?;
        calendar.set_field(2, month)?;
        calendar.set_field(5, 1)?;
        calendar.set_field(11, 0)?;
        calendar.set_field(12, 0)?;
        calendar.set_field(13, 0)?;
        // Original deliberately preserves the constructor's MILLISECOND field.
        calendar.time_in_millis();
        Ok(Self {
            week_start,
            calendar,
            days: Cell::new(0),
            previous_days: Cell::new(0),
            offset: Cell::new(0),
        })
    }
}
/// Stateless dispatch of the original public overridable methods on this SAME
/// parent/subclass object. Implementations contain no second Calendar or cache.
pub trait MonthDisplay {
    /// Actual parent member fields.
    fn month_base(&self) -> &MonthDisplayHelper;
    /// Calendar.YEAR from the same completed object.
    fn get_year(&self) -> Result<i32> {
        self.month_base().calendar.field(1)
    }
    /// Calendar.MONTH, zero based.
    fn get_month(&self) -> Result<i32> {
        self.month_base().calendar.field(2)
    }
    /// Original final display preference.
    fn get_week_start_day(&self) -> Result<i32> {
        Ok(self.month_base().week_start)
    }
    /// Original Calendar.DAY_OF_WEEK, independent of the display preference.
    fn get_first_day_of_month(&self) -> Result<i32> {
        self.month_base().calendar.field(7)
    }
    /// Original current-month cache.
    fn get_number_of_days_in_month(&self) -> Result<i32> {
        Ok(self.month_base().days.get())
    }
    /// Original offset cache.
    fn get_offset(&self) -> Result<i32> {
        Ok(self.month_base().offset.get())
    }
    /// New original seven-element result, then seven separate virtual getDayAt calls.
    fn get_digits_for_row(&self, row: i32) -> Result<Box<[i32; 7]>> {
        if !(0..=5).contains(&row) {
            let number = native_core_oj::native_integer_sdk_owner::decimal_string(row)?;
            let mut message = Vec::new();
            message
                .try_reserve_exact(number.len() + 26)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            message.extend("row ".encode_utf16());
            message.extend_from_slice(&number);
            message.extend(" out of range (0-5)".encode_utf16());
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &message,
            )));
        }
        let mut result = Vec::new();
        result
            .try_reserve_exact(7)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.resize(7, 0);
        // Allocation/initialization completes before the first original virtual call.
        let mut result: Box<[i32; 7]> = result
            .into_boxed_slice()
            .try_into()
            .ok()
            .expect("seven fixed cells");
        for column in 0..7 {
            result[column] = self.get_day_at(row, column as i32)?;
        }
        Ok(result)
    }
    /// Original arithmetic and its deliberately unchecked row/column values.
    fn get_day_at(&self, row: i32, column: i32) -> Result<i32> {
        let base = self.month_base();
        if row == 0 && column < base.offset.get() {
            return Ok(base
                .previous_days
                .get()
                .wrapping_add(column)
                .wrapping_sub(base.offset.get())
                .wrapping_add(1));
        }
        let day = 7i32
            .wrapping_mul(row)
            .wrapping_add(column)
            .wrapping_sub(base.offset.get())
            .wrapping_add(1);
        Ok(if day > base.days.get() {
            day.wrapping_sub(base.days.get())
        } else {
            day
        })
    }
    /// Original Java signed division, including inputs outside the current month.
    fn get_row_of(&self, day: i32) -> Result<i32> {
        Ok(day
            .wrapping_add(self.month_base().offset.get())
            .wrapping_sub(1)
            / 7)
    }
    /// Original Java signed remainder.
    fn get_column_of(&self, day: i32) -> Result<i32> {
        Ok(day
            .wrapping_add(self.month_base().offset.get())
            .wrapping_sub(1)
            % 7)
    }
    /// Original Calendar.add(MONTH,-1) followed by private recalculate.
    fn previous_month(&self) -> Result<()> {
        self.month_base().calendar.add_field(2, -1)?;
        recalculate(self)
    }
    /// Original Calendar.add(MONTH,1) followed by private recalculate.
    fn next_month(&self) -> Result<()> {
        self.month_base().calendar.add_field(2, 1)?;
        recalculate(self)
    }
    /// Original bounds, first-row offset and final-day checks, in that order.
    fn is_within_current_month(&self, row: i32, column: i32) -> Result<bool> {
        if row < 0 || column < 0 || row > 5 || column > 6 {
            return Ok(false);
        }
        let base = self.month_base();
        if row == 0 && column < base.offset.get() {
            return Ok(false);
        }
        let day = 7i32
            .wrapping_mul(row)
            .wrapping_add(column)
            .wrapping_sub(base.offset.get())
            .wrapping_add(1);
        Ok(day <= base.days.get())
    }
}
impl MonthDisplay for MonthDisplayHelper {
    fn month_base(&self) -> &Self {
        self
    }
}
pub(super) fn recalculate<R: MonthDisplay + ?Sized>(receiver: &R) -> Result<()> {
    let base = receiver.month_base();
    base.days.set(base.calendar.actual_maximum(5)?);
    base.calendar.add_field(2, -1)?;
    base.previous_days.set(base.calendar.actual_maximum(5)?);
    base.calendar.add_field(2, 1)?;
    // The original virtual call occurs only after the calendar returns to this month.
    let first = receiver.get_first_day_of_month()?;
    let mut offset = first.wrapping_sub(base.week_start);
    if offset < 0 {
        offset = offset.wrapping_add(7);
    }
    base.offset.set(offset);
    Ok(())
}
