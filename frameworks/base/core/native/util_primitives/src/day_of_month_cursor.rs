// Copyright (C) 2007 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete DayOfMonthCursor.java, sharing its one actual MonthDisplayHelper parent.
//! month / base member / original Calendar and month caches / cursor end.
//! row,column / mutable scalar members / original selection / cursor end.
use super::month_display_helper::{self, MonthDisplay, MonthDisplayHelper, Result};
use std::cell::Cell;
/// Actual selected month-grid object; it is intentionally not thread safe.
pub struct DayOfMonthCursor {
    month: MonthDisplayHelper,
    row: Cell<i32>,
    column: Cell<i32>,
}
impl DayOfMonthCursor {
    /// Original parent construction, then separate virtual row and column calculations.
    pub fn new(year: i32, month: i32, day: i32, week_start: i32) -> Result<Self> {
        let result = Self {
            month: MonthDisplayHelper::construct_fields(year, month, week_start)?,
            row: Cell::new(0),
            column: Cell::new(0),
        };
        month_display_helper::recalculate(&result)?;
        result.row.set(result.get_row_of(day)?);
        result.column.set(result.get_column_of(day)?);
        Ok(result)
    }
}
impl MonthDisplay for DayOfMonthCursor {
    fn month_base(&self) -> &MonthDisplayHelper {
        &self.month
    }
}
/// Original public cursor operations. Inherited month calls remain virtual on
/// this same receiver; partial row/column and month changes are never rolled back.
pub trait DayCursor: MonthDisplay {
    /// Actual child member fields.
    fn cursor_base(&self) -> &DayOfMonthCursor;
    /// Original selected row.
    fn get_selected_row(&self) -> Result<i32> {
        Ok(self.cursor_base().row.get())
    }
    /// Original selected column.
    fn get_selected_column(&self) -> Result<i32> {
        Ok(self.cursor_base().column.get())
    }
    /// Original two assignments, without implicit range validation.
    fn set_selected_row_column(&self, row: i32, column: i32) -> Result<()> {
        self.cursor_base().row.set(row);
        self.cursor_base().column.set(column);
        Ok(())
    }
    /// Virtual getDayAt with the current row and column.
    fn get_selected_day_of_month(&self) -> Result<i32> {
        self.get_day_at(
            self.cursor_base().row.get(),
            self.cursor_base().column.get(),
        )
    }
    /// Original within-month call followed by first-row test.
    fn get_selected_month_offset(&self) -> Result<i32> {
        if self.is_within_current_month(
            self.cursor_base().row.get(),
            self.cursor_base().column.get(),
        )? {
            return Ok(0);
        }
        Ok(if self.cursor_base().row.get() == 0 {
            -1
        } else {
            1
        })
    }
    /// Original row computation/commit precedes the separately virtual column computation.
    fn set_selected_day_of_month(&self, day: i32) -> Result<()> {
        self.cursor_base().row.set(self.get_row_of(day)?);
        self.cursor_base().column.set(self.get_column_of(day)?);
        Ok(())
    }
    /// Original short-circuit comparison.
    fn is_selected(&self, row: i32, column: i32) -> Result<bool> {
        Ok(self.cursor_base().row.get() == row && self.cursor_base().column.get() == column)
    }
    /// Original upward move and previous-month scan, retaining the same column.
    fn up(&self) -> Result<bool> {
        let base = self.cursor_base();
        if self.is_within_current_month(base.row.get().wrapping_sub(1), base.column.get())? {
            base.row.set(base.row.get().wrapping_sub(1));
            return Ok(false);
        }
        self.previous_month()?;
        base.row.set(5);
        while !self.is_within_current_month(base.row.get(), base.column.get())? {
            base.row.set(base.row.get().wrapping_sub(1));
        }
        Ok(true)
    }
    /// Original downward move and next-month scan.
    fn down(&self) -> Result<bool> {
        let base = self.cursor_base();
        if self.is_within_current_month(base.row.get().wrapping_add(1), base.column.get())? {
            base.row.set(base.row.get().wrapping_add(1));
            return Ok(false);
        }
        self.next_month()?;
        base.row.set(0);
        while !self.is_within_current_month(base.row.get(), base.column.get())? {
            base.row.set(base.row.get().wrapping_add(1));
        }
        Ok(true)
    }
    /// Original precheck selection edits, then previous month's last day.
    fn left(&self) -> Result<bool> {
        let base = self.cursor_base();
        if base.column.get() == 0 {
            base.row.set(base.row.get().wrapping_sub(1));
            base.column.set(6);
        } else {
            base.column.set(base.column.get().wrapping_sub(1));
        }
        if self.is_within_current_month(base.row.get(), base.column.get())? {
            return Ok(false);
        }
        self.previous_month()?;
        let last = self.get_number_of_days_in_month()?;
        base.row.set(self.get_row_of(last)?);
        base.column.set(self.get_column_of(last)?);
        Ok(true)
    }
    /// Original precheck selection edits, then first valid cell of the next month.
    fn right(&self) -> Result<bool> {
        let base = self.cursor_base();
        if base.column.get() == 6 {
            base.row.set(base.row.get().wrapping_add(1));
            base.column.set(0);
        } else {
            base.column.set(base.column.get().wrapping_add(1));
        }
        if self.is_within_current_month(base.row.get(), base.column.get())? {
            return Ok(false);
        }
        self.next_month()?;
        base.row.set(0);
        base.column.set(0);
        while !self.is_within_current_month(base.row.get(), base.column.get())? {
            base.column.set(base.column.get().wrapping_add(1));
        }
        Ok(true)
    }
}
impl DayCursor for DayOfMonthCursor {
    fn cursor_base(&self) -> &Self {
        self
    }
}
