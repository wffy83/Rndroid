// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AdapterHelper non-predictive layout and UPDATE-only pre-layout dispatch.
//! Pending and postponed entries hold the same UpdateOp that the pool recycles.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_androidx_core::pools::SimplePool;
use native_handler_runtime::CallbackFailure;
use std::{cell::{Cell, RefCell}, rc::Rc};
pub const ADD: i32 = 1;
pub const REMOVE: i32 = 2;
pub const UPDATE: i32 = 4;
pub const MOVE: i32 = 8;
#[derive(Clone, Copy)]
pub struct Update { pub command: i32, pub start: i32, pub count: i32 }
struct UpdateOp { fields: Cell<Update> }
pub trait Callback {
    fn dispatch_update(&self, update: Update) -> Result<(), CallbackFailure>;
    fn is_update_position_laid_out(&self, position: i32) -> Result<bool, CallbackFailure>;
    fn offset_positions_for_add(&self, start: i32, count: i32) -> Result<(), CallbackFailure>;
    fn offset_positions_for_removing_invisible(&self, start: i32, count: i32) -> Result<(), CallbackFailure>;
    fn mark_view_holders_updated(&self, start: i32, count: i32) -> Result<(), CallbackFailure>;
    fn offset_positions_for_move(&self, from: i32, to: i32) -> Result<(), CallbackFailure>;
    fn on_item_processed(&self) -> Result<(), CallbackFailure> { Ok(()) }
}
pub struct AdapterHelper {
    pool: SimplePool<Rc<UpdateOp>>,
    pending: RefCell<Vec<Rc<UpdateOp>>>,
    postponed: RefCell<Vec<Rc<UpdateOp>>>,
    disable_recycler: bool, existing_update_types: Cell<i32>, 
}
impl AdapterHelper {
    pub fn new() -> Result<Self, CallbackFailure> {
        // Original field initializers precede constructor mCallback/mDisableRecycler.
        let pool = SimplePool::new(30)?;
        let pending = RefCell::new(Vec::new());
        let postponed = RefCell::new(Vec::new());
        Ok(Self { pool, pending, postponed, disable_recycler: false,
            existing_update_types: Cell::new(0) })
    }
    fn obtain(&self, command: i32, start: i32, count: i32) -> Rc<UpdateOp> {
        let update = Update { command, start, count };
        if let Some(value) = self.pool.acquire() {
            value.fields.set(update);
            return value;
        }
        Rc::new(UpdateOp { fields: Cell::new(update) })
    }
    fn append(list: &RefCell<Vec<Rc<UpdateOp>>>, op: Rc<UpdateOp>) -> Result<(), CallbackFailure> {
        let mut list = list.borrow_mut();
        if list.len() == i32::MAX as usize || list.try_reserve(1).is_err() {
            drop(list);
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        list.push(op);
        Ok(())
    }
    fn enqueue(&self, command: i32, start: i32, count: i32) -> Result<bool, CallbackFailure> {
        let op = self.obtain(command, start, count);
        Self::append(&self.pending, op)?;
        self.existing_update_types.set(self.existing_update_types.get() | command);
        Ok(self.pending.borrow().len() == 1)
    }
    pub fn on_item_range_changed(&self, start: i32, count: i32) -> Result<bool, CallbackFailure> {
        if count < 1 { return Ok(false); } self.enqueue(UPDATE, start, count)
    }
    pub fn on_item_range_inserted(&self, start: i32, count: i32) -> Result<bool, CallbackFailure> {
        if count < 1 { return Ok(false); } self.enqueue(ADD, start, count)
    }
    pub fn on_item_range_removed(&self, start: i32, count: i32) -> Result<bool, CallbackFailure> {
        if count < 1 { return Ok(false); } self.enqueue(REMOVE, start, count)
    }
    pub fn on_item_range_moved(&self, from: i32, to: i32, count: i32) -> Result<bool, CallbackFailure> {
        if from == to { return Ok(false); }
        if count != 1 { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Moving more than 1 item is not supported yet".to_utf16_vec()))); }
        self.enqueue(MOVE, from, to)
    }
    fn op(list: &RefCell<Vec<Rc<UpdateOp>>>, index: usize) -> Result<Rc<UpdateOp>, CallbackFailure> {
        let (op, length) = {
            let list = list.borrow();
            (list.get(index).cloned(), list.len())
        };
        op.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
            &format!("Index {index} out of bounds for length {length}").to_utf16_vec())))
    }
    fn recycle_and_clear(&self, list: &RefCell<Vec<Rc<UpdateOp>>>) -> Result<(), CallbackFailure> {
        let count = list.borrow().len();
        for index in 0..count {
            let value = Self::op(list, index)?;
            if !self.disable_recycler { let _ = self.pool.release(&value, Rc::ptr_eq)?; }
        }
        list.borrow_mut().clear();
        Ok(())
    }
    pub fn reset(&self) -> Result<(), CallbackFailure> {
        self.recycle_and_clear(&self.pending)?;
        self.recycle_and_clear(&self.postponed)?;
        self.existing_update_types.set(0); Ok(())
    }
    pub fn has_pending_updates(&self) -> bool { !self.pending.borrow().is_empty() }
    pub fn has_updates(&self) -> bool { !self.postponed.borrow().is_empty() && self.has_pending_updates() }
    pub fn find_position_offset(&self,mut position:i32)->Result<i32,CallbackFailure>{
        let count=self.postponed.borrow().len();
        for index in 0..count{let op=Self::op(&self.postponed,index)?;
            let update=op.fields.get();
            if update.command==MOVE{
                if update.start==position{position=update.count;}
                else{if update.start<position{position=position.wrapping_sub(1);}
                    if update.count<=position{position=position.wrapping_add(1);}}
            }else if update.start<=position{
                if update.command==REMOVE{
                    if position<update.start.wrapping_add(update.count){return Ok(-1);}
                    position=position.wrapping_sub(update.count);
                }else if update.command==ADD{position=position.wrapping_add(update.count);}
            }
        }Ok(position)
    }
    pub fn has_any_update_types(&self, mask: i32) -> bool { self.existing_update_types.get() & mask != 0 }

    /// RecyclerView uses the original preProcess UPDATE path when no structural
    /// operations are pending or postponed. Existing positions therefore need no translation.
    pub fn preprocess_item_changes(&self, callback: &dyn Callback) -> Result<(), CallbackFailure> {
        let size = self.pending.borrow().len();
        for index in 0..size {
            let op = Self::op(&self.pending, index)?;
            let update = op.fields.get();
            self.apply_item_change(op, update, callback)?;
            callback.on_item_processed()?;
        }
        self.pending.borrow_mut().clear();
        Ok(())
    }

    fn apply_item_change(&self, op: Rc<UpdateOp>, update: Update, callback: &dyn Callback)
        -> Result<(), CallbackFailure> {
        debug_assert_eq!(update.command, UPDATE);
        let mut start = update.start;
        let end = update.start.wrapping_add(update.count);
        let mut laid_out = callback.is_update_position_laid_out(start)?;
        for position in start.wrapping_add(1)..end {
            let visible = callback.is_update_position_laid_out(position)?;
            if visible == laid_out {
                continue;
            }
            self.dispatch_item_change(start, position - start, laid_out, None, callback)?;
            start = position;
            laid_out = visible;
        }
        let same_range = start == update.start;
        if !same_range && !self.disable_recycler {
            self.pool.release(&op, Rc::ptr_eq)?;
        }
        self.dispatch_item_change(start, end.wrapping_sub(start), laid_out, same_range.then_some(op), callback)
    }

    fn dispatch_item_change(&self, start: i32, count: i32, laid_out: bool, original: Option<Rc<UpdateOp>>,
        callback: &dyn Callback) -> Result<(), CallbackFailure> {
        if laid_out {
            let op = original.unwrap_or_else(|| self.obtain(UPDATE, start, count));
            Self::append(&self.postponed, op)?;
            return callback.mark_view_holders_updated(start, count);
        }
        if !self.disable_recycler {
            if let Some(original) = original.as_ref() {
                self.pool.release(original, Rc::ptr_eq)?;
            }
        }
        // Original dispatchAndUpdateViewHolders compares each UPDATE position
        // to the chunk's first position plus one. These contiguous chunks are at most two.
        let end = start.wrapping_add(count);
        let mut position = start;
        while position < end {
            let count = (end - position).min(2);
            callback.dispatch_update(Update { command: UPDATE, start: position, count })?;
            callback.mark_view_holders_updated(position, count)?;
            position += count;
        }
        Ok(())
    }

    pub fn consume_postponed_updates(&self, callback: &dyn Callback) -> Result<(), CallbackFailure> {
        let count = self.postponed.borrow().len();
        for index in 0..count {
            let op = Self::op(&self.postponed, index)?;
            let update = op.fields.get();
            callback.dispatch_update(update)?;
        }
        self.recycle_and_clear(&self.postponed)?;
        self.existing_update_types.set(0); Ok(())
    }
    pub fn consume_updates_in_one_pass(&self, callback: &dyn Callback) -> Result<(), CallbackFailure> {
        self.consume_postponed_updates(callback)?;
        let count = self.pending.borrow().len();
        for index in 0..count {
            let op = Self::op(&self.pending, index)?;
            let update = op.fields.get();
            callback.dispatch_update(update)?;
            match update.command {
                ADD => callback.offset_positions_for_add(update.start, update.count)?,
                REMOVE => callback.offset_positions_for_removing_invisible(update.start, update.count)?,
                UPDATE => callback.mark_view_holders_updated(update.start, update.count)?,
                MOVE => callback.offset_positions_for_move(update.start, update.count)?,
                _ => {},
            }
            callback.on_item_processed()?;
        }
        self.recycle_and_clear(&self.pending)?;
        self.existing_update_types.set(0); Ok(())
    }
    pub fn apply_pending_updates_to_position(&self, mut position: i32) -> Result<i32, CallbackFailure> {
        let count = self.pending.borrow().len();
        for index in 0..count {
            let op = Self::op(&self.pending, index)?;
            let update = op.fields.get();
            match update.command {
                ADD if update.start <= position => position = position.wrapping_add(update.count),
                REMOVE if update.start <= position => {
                    if update.start.wrapping_add(update.count) > position { return Ok(-1); }
                    position = position.wrapping_sub(update.count);
                }
                MOVE => {
                    if update.start == position { position = update.count; }
                    else { if update.start < position { position = position.wrapping_sub(1); }
                        if update.count <= position { position = position.wrapping_add(1); } }
                }
                _ => {},
            }
        }
        Ok(position)
    }
}
