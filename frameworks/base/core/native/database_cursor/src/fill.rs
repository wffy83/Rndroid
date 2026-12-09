// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DatabaseUtils.cursorFillWindow; its position restoration is a NORMAL tail.
use crate::native_database_cursor::contract::{CrossProcessCursor, CursorFailure, CursorWindow};

pub(in crate::native_database_cursor) fn fill(cursor: &dyn CrossProcessCursor, mut position: i32, window: &dyn CursorWindow)
    -> Result<(), CursorFailure> {
    if position < 0 || position >= cursor.count()? { return Ok(()); }
    let old_position = cursor.position();
    let columns = cursor.columns()?.len() as i32;
    window.clear()?;
    window.set_start(position);
    window.set_columns(columns)?;
    if cursor.move_to(position)? {
        'rows: loop {
            if !window.alloc_row()? { break; }
            for column in 0..columns {
                // Java evaluates the actual type-selected getter before the window put.
                let value = cursor.cell(column)?;
                if !window.put(position, column, value)? {
                    window.free_last_row()?;
                    break 'rows;
                }
            }
            position = position.wrapping_add(1);
            if !cursor.move_to(cursor.position().wrapping_add(1))? { break; }
        }
    }
    cursor.move_to(old_position)?;
    Ok(())
}
