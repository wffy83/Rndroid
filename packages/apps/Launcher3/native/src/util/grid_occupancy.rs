// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original GridOccupancy cell allocation and selected loading operations.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;

pub struct GridOccupancy { count_x: i32, count_y: i32, pub cells: Vec<Vec<bool>> }
impl GridOccupancy {
    pub fn new(count_x: i32, count_y: i32) -> Result<Self, CallbackFailure> {
        for count in [count_x, count_y] {
            if count < 0 { return Err(native_throwable_sdk::negative_array_size_message(
                Some(&count.to_string().to_utf16_vec()))); }
        }
        Ok(Self { count_x, count_y, cells: vec![vec![false; count_y as usize]; count_x as usize] })
    }
    pub fn cell(&self, x: i32, y: i32) -> Result<bool, CallbackFailure> {
        let row = self.cells.get(x as usize).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(x))?;
        row.get(y as usize).copied().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(y))
    }
    pub fn set_cell(&mut self, x: i32, y: i32, value: bool) -> Result<(), CallbackFailure> {
        let row = self.cells.get_mut(x as usize).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(x))?;
        let cell = row.get_mut(y as usize).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(y))?;
        *cell = value;
        Ok(())
    }
    pub fn is_region_vacant(&self, x: i32, y: i32, span_x: i32, span_y: i32) -> bool {
        let x2 = x.wrapping_add(span_x).wrapping_sub(1);
        let y2 = y.wrapping_add(span_y).wrapping_sub(1);
        if x < 0 || y < 0 || x2 >= self.count_x || y2 >= self.count_y { return false; }
        let mut column = x;
        while column <= x2 {
            let mut row = y;
            while row <= y2 {
                if self.cells[column as usize][row as usize] { return false; }
                row = row.wrapping_add(1);
            }
            column = column.wrapping_add(1);
        }
        true
    }
    pub fn mark_cells(&mut self, x: i32, y: i32, span_x: i32, span_y: i32, value: bool) {
        if x < 0 || y < 0 { return; }
        let mut column = x;
        while column < x.wrapping_add(span_x) && column < self.count_x {
            let mut row = y;
            while row < y.wrapping_add(span_y) && row < self.count_y {
                self.cells[column as usize][row as usize] = value;
                row = row.wrapping_add(1);
            }
            column = column.wrapping_add(1);
        }
    }
    pub fn clear(&mut self) { self.mark_cells(0, 0, self.count_x, self.count_y, false); }
    pub fn copy_to(&self, destination: &mut Self) -> Result<(), CallbackFailure> {
        for x in 0..self.count_x {
            for y in 0..self.count_y {
                // Preserve original partially copied prefix on short destination.
                destination.set_cell(x, y, self.cell(x, y)?)?;
            }
        }
        Ok(())
    }
}
