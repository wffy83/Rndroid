// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DiffUtil's original Myers midpoint/diagonal algorithm and detectMoves=false
//! result path, used by AlphabeticalAppsList. No business-local replacement diff.
use crate::batching_list_update_callback::{BatchingListUpdateCallback, ListUpdateCallback};
use native_handler_runtime::CallbackFailure;

pub trait Callback {
    fn old_list_size(&self) -> i32;
    fn new_list_size(&self) -> i32;
    fn are_items_the_same(&self, old: i32, new: i32) -> Result<bool, CallbackFailure>;
    fn are_contents_the_same(&self, old: i32, new: i32) -> Result<bool, CallbackFailure>;
}
#[derive(Clone, Copy)]
struct Range { old_start: i32, old_end: i32, new_start: i32, new_end: i32 }
impl Range {
    fn old_size(self) -> i32 { self.old_end - self.old_start }
    fn new_size(self) -> i32 { self.new_end - self.new_start }
}
struct Snake { start_x: i32, start_y: i32, end_x: i32, end_y: i32, reverse: bool }
impl Snake {
    fn size(&self) -> i32 { (self.end_x - self.start_x).min(self.end_y - self.start_y) }
    fn diagonal(&self) -> Diagonal {
        let mut x = self.start_x; let mut y = self.start_y;
        if !self.reverse && self.end_y - y != self.end_x - x {
            if self.end_y - y > self.end_x - x { y += 1; } else { x += 1; }
        }
        Diagonal { x, y, size: self.size() }
    }
}
struct Diagonal { x: i32, y: i32, size: i32 }
struct CenteredArray { data: Vec<i32>, midpoint: i32 }
impl CenteredArray {
    fn new(size: i32) -> Result<Self, CallbackFailure> {
        if size < 0 { return Err(native_throwable_sdk::negative_array_size_message(None)); }
        let mut data = Vec::new();
        data.try_reserve_exact(size as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        data.resize(size as usize, 0);
        Ok(Self { data, midpoint: size / 2 })
    }
    fn get(&self, index: i32) -> i32 { self.data[(index + self.midpoint) as usize] }
    fn set(&mut self, index: i32, value: i32) { self.data[(index + self.midpoint) as usize] = value; }
}
fn push<T>(values: &mut Vec<T>, value: T) -> Result<(), CallbackFailure> {
    values.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.push(value); Ok(())
}

/// The original selected boolean=false overload, not a true-move fallback.
pub fn calculate_diff_no_moves(callback: &dyn Callback) -> Result<DiffResult, CallbackFailure> {
    let old_size = callback.old_list_size();
    let new_size = callback.new_list_size();
    let mut diagonals = Vec::new(); let mut stack = Vec::new();
    push(&mut stack, Range { old_start: 0, old_end: old_size, new_start: 0, new_end: new_size })?;
    let max = old_size.wrapping_add(new_size).wrapping_add(1) / 2;
    let mut forward = CenteredArray::new(max.wrapping_mul(2).wrapping_add(1))?;
    let mut backward = CenteredArray::new(max.wrapping_mul(2).wrapping_add(1))?;
    // Range objects are plain internal values after language lowering. The
    // original explicit stack and left-then-right processing remain unchanged.
    while let Some(range) = stack.pop() {
        if let Some(snake) = midpoint(range, callback, &mut forward, &mut backward)? {
            if snake.size() > 0 { push(&mut diagonals, snake.diagonal())?; }
            push(&mut stack, Range { old_start: range.old_start, old_end: snake.start_x,
                new_start: range.new_start, new_end: snake.start_y })?;
            push(&mut stack, Range { old_start: snake.end_x, old_end: range.old_end,
                new_start: snake.end_y, new_end: range.new_end })?;
        }
    }
    diagonals.sort_by_key(|diagonal| diagonal.x);
    forward.data.fill(0); backward.data.fill(0);
    if diagonals.first().map_or(true, |value| value.x != 0 || value.y != 0) {
        diagonals.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        diagonals.insert(0, Diagonal { x: 0, y: 0, size: 0 });
    }
    push(&mut diagonals, Diagonal { x: old_size, y: new_size, size: 0 })?;
    for diagonal in &diagonals {
        for offset in 0..diagonal.size {
            let x = diagonal.x + offset; let y = diagonal.y + offset;
            let flag = if callback.are_contents_the_same(x, y)? { 1 } else { 2 };
            forward.data[x as usize] = (y << 4) | flag;
            backward.data[y as usize] = (x << 4) | flag;
        }
    }
    Ok(DiffResult { diagonals, old_status: forward.data, _new_status: backward.data,
        old_size, new_size })
}
fn midpoint(range: Range, callback: &dyn Callback, forward: &mut CenteredArray,
    backward: &mut CenteredArray) -> Result<Option<Snake>, CallbackFailure> {
    if range.old_size() < 1 || range.new_size() < 1 { return Ok(None); }
    let max = (range.old_size() + range.new_size() + 1) / 2;
    forward.set(1, range.old_start); backward.set(1, range.old_end);
    for d in 0..max {
        if let Some(snake) = walk_forward(range, callback, forward, backward, d)? { return Ok(Some(snake)); }
        if let Some(snake) = walk_backward(range, callback, forward, backward, d)? { return Ok(Some(snake)); }
    }
    Ok(None)
}
fn walk_forward(range: Range, callback: &dyn Callback, forward: &mut CenteredArray,
    backward: &CenteredArray, d: i32) -> Result<Option<Snake>, CallbackFailure> {
    let delta = range.old_size() - range.new_size();
    let check = delta.abs() % 2 == 1;
    for k in (-d..=d).step_by(2) {
        let start_x; let mut x;
        if k == -d || (k != d && forward.get(k + 1) > forward.get(k - 1)) {
            start_x = forward.get(k + 1); x = start_x;
        } else { start_x = forward.get(k - 1); x = start_x + 1; }
        let mut y = range.new_start + (x - range.old_start) - k;
        let start_y = if d == 0 || x != start_x { y } else { y - 1 };
        while x < range.old_end && y < range.new_end && callback.are_items_the_same(x, y)? { x += 1; y += 1; }
        forward.set(k, x);
        let backwards_k = delta - k;
        if check && backwards_k >= -d + 1 && backwards_k <= d - 1 && backward.get(backwards_k) <= x {
            return Ok(Some(Snake { start_x, start_y, end_x: x, end_y: y, reverse: false }));
        }
    }
    Ok(None)
}
fn walk_backward(range: Range, callback: &dyn Callback, forward: &CenteredArray,
    backward: &mut CenteredArray, d: i32) -> Result<Option<Snake>, CallbackFailure> {
    let delta = range.old_size() - range.new_size();
    let check = delta % 2 == 0;
    for k in (-d..=d).step_by(2) {
        let start_x; let mut x;
        if k == -d || (k != d && backward.get(k + 1) < backward.get(k - 1)) {
            start_x = backward.get(k + 1); x = start_x;
        } else { start_x = backward.get(k - 1); x = start_x - 1; }
        let mut y = range.new_end - ((range.old_end - x) - k);
        let start_y = if d == 0 || x != start_x { y } else { y + 1 };
        while x > range.old_start && y > range.new_start && callback.are_items_the_same(x - 1, y - 1)? { x -= 1; y -= 1; }
        backward.set(k, x);
        let forwards_k = delta - k;
        if check && forwards_k >= -d && forwards_k <= d && forward.get(forwards_k) >= x {
            return Ok(Some(Snake { start_x: x, start_y: y, end_x: start_x,
                end_y: start_y, reverse: true }));
        }
    }
    Ok(None)
}
pub struct DiffResult {
    diagonals: Vec<Diagonal>, old_status: Vec<i32>, _new_status: Vec<i32>, old_size: i32, new_size: i32,
}
impl DiffResult {
    /// Original reverse-diagonal dispatch; default getChangePayload is null.
    pub fn dispatch_updates_to(&self, updates: &dyn ListUpdateCallback) -> Result<(), CallbackFailure> {
        let mut updates = BatchingListUpdateCallback::new(updates);
        let mut x = self.old_size; let mut y = self.new_size;
        for diagonal in self.diagonals.iter().rev() {
            while x > diagonal.x + diagonal.size { x -= 1; updates.on_removed(x, 1)?; }
            while y > diagonal.y + diagonal.size { y -= 1; updates.on_inserted(x, 1)?; }
            x = diagonal.x;
            for _ in 0..diagonal.size {
                if self.old_status[x as usize] & 15 == 2 { updates.on_changed(x, 1)?; }
                x += 1;
            }
            x = diagonal.x; y = diagonal.y;
        }
        updates.dispatch_last_event()
    }
}
