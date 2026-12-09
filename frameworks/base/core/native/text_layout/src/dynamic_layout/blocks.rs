// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original display-list block arrays. Returned arrays and IntegerSet are the
//! actual mutable objects; growth alone replaces a backing-array field.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

fn array(length: i32) -> Result<BlockArray, CallbackFailure> {
    if length < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
        &length.to_string().to_utf16_vec()))); }
    PrimitiveArray::new(length as usize)
}
fn read(values: &BlockArray, index: i32) -> Result<i32, CallbackFailure> {
    let value = values.elements().get(index as usize).copied();
    value.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(None))
}
fn write(values: &BlockArray, index: i32, value: i32) -> Result<(), CallbackFailure> {
    let written = {
        let mut values = values.elements();
        match values.get_mut(index as usize) { Some(slot) => { *slot = value; true }, None => false }
    };
    if written { Ok(()) } else { Err(native_throwable_sdk::array_index_out_of_bounds_message(None)) }
}
fn copy(source: &BlockArray, from: i32, destination: &BlockArray, to: i32, count: i32)
    -> Result<(), CallbackFailure> {
    let valid = from >= 0 && to >= 0 && count >= 0
        && i64::from(from) + i64::from(count) <= source.len() as i64
        && i64::from(to) + i64::from(count) <= destination.len() as i64;
    if !valid { return Err(native_throwable_sdk::array_index_out_of_bounds_message(None)); }
    let (from, to, count) = (from as usize, to as usize, count as usize);
    if Arc::ptr_eq(source, destination) {
        source.elements().copy_within(from..from + count, to);
    } else {
        destination.elements()[to..to + count].copy_from_slice(&source.elements()[from..from + count]);
    }
    Ok(())
}
impl DynamicLayout {
    fn ends(&self) -> Result<BlockArray, CallbackFailure> {
        let values = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).block_end_lines.clone();
        values.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn indices(&self) -> Result<BlockArray, CallbackFailure> {
        let values = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).block_indices.clone();
        values.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn create_blocks(&self) -> Result<(), CallbackFailure> {
        let mut offset = 400_i32;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).number_of_blocks = 0;
        let text = self.display();
        let result: Result<(), CallbackFailure> = (|| {
            loop {
                offset = crate::native_text_utils::index_of_from(text.as_ref().map(TextRef::text), 10, offset)?;
                if offset < 0 {
                    let length = text.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.text().len()?;
                    self.add_block_at_offset(length)?;
                    break;
                }
                self.add_block_at_offset(offset)?;
                offset = offset.wrapping_add(400);
            }
            let indices = array(self.ends()?.len() as i32)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).block_indices = Some(indices);
            let mut index = 0_i32;
            while (index as i64) < self.ends()?.len() as i64 {
                write(&self.indices()?, index, INVALID_BLOCK_INDEX)?;
                index = index.wrapping_add(1);
            }
            Ok(())
        })();
        // failure_source owns this validated text's saved source/selection;
        // no borrowed data, operation pin or new live support enters the CF.
        result
    }
    fn update_always_redrawn(&self, block: i32) -> Result<(), CallbackFailure> {
        let start = if block == 0 { 0 } else { read(&self.ends()?, block.wrapping_sub(1))?.wrapping_add(1) };
        let end = read(&self.ends()?, block)?;
        let mut line = start;
        while line <= end {
            if self.int_value(line, 4)? & 0x100 != 0 {
                let set = {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.blocks_always_redrawn.get_or_insert_with(crate::native_array_set::IntegerSet::new).clone()
                };
                set.try_add(Some(block))?;
                return Ok(());
            }
            line = line.wrapping_add(1);
        }
        let set = self.blocks_always_redrawn();
        if let Some(set) = set { set.try_remove(Some(block))?; }
        Ok(())
    }
    fn add_block_at_offset(&self, offset: i32) -> Result<(), CallbackFailure> {
        let line = self.line_for_offset(offset)?;
        let absent = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).block_end_lines.is_none();
        if absent {
            let values = array(1)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).block_end_lines = Some(values);
            let count = self.number_of_blocks();
            write(&self.ends()?, count, line)?;
            self.update_always_redrawn(self.number_of_blocks())?;
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.number_of_blocks = fields.number_of_blocks.wrapping_add(1);
            return Ok(());
        }
        let previous = read(&self.ends()?, self.number_of_blocks().wrapping_sub(1))?;
        if line > previous {
            let old = self.ends()?;
            let count = self.number_of_blocks();
            let values = if count.wrapping_add(1) as i64 > old.len() as i64 {
                let grown = array(if count <= 4 { 8 } else { count.wrapping_mul(2) })?;
                copy(&old, 0, &grown, 0, count)?;
                grown
            } else { old };
            write(&values, count, line)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).block_end_lines = Some(values);
            self.update_always_redrawn(self.number_of_blocks())?;
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.number_of_blocks = fields.number_of_blocks.wrapping_add(1);
        }
        Ok(())
    }
    /// Original edit splice, preserving each array write/field commit prefix.
    pub fn update_blocks(&self, start: i32, end: i32, new_lines: i32) -> Result<(), CallbackFailure> {
        let absent = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).block_end_lines.is_none();
        if absent { return self.create_blocks(); }
        let mut first = -1_i32;
        let mut last = -1_i32;
        let mut index = 0_i32;
        while index < self.number_of_blocks() {
            if read(&self.ends()?, index)? >= start { first = index; break; }
            index = index.wrapping_add(1);
        }
        index = first;
        while index < self.number_of_blocks() {
            if read(&self.ends()?, index)? >= end { last = index; break; }
            index = index.wrapping_add(1);
        }
        let last_end = read(&self.ends()?, last)?;
        let before = start > if first == 0 { 0 } else { read(&self.ends()?, first.wrapping_sub(1))?.wrapping_add(1) };
        let current = new_lines > 0;
        let after = end < read(&self.ends()?, last)?;
        let added = i32::from(before) + i32::from(current) + i32::from(after);
        let removed = last.wrapping_sub(first).wrapping_add(1);
        let new_count = self.number_of_blocks().wrapping_add(added).wrapping_sub(removed);
        if new_count == 0 {
            write(&self.ends()?, 0, 0)?;
            write(&self.indices()?, 0, INVALID_BLOCK_INDEX)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).number_of_blocks = 1;
            return Ok(());
        }
        if i64::from(new_count) > self.ends()?.len() as i64 {
            let ends = array((self.ends()?.len() as i32).wrapping_mul(2).max(new_count))?;
            let indices = array(ends.len() as i32)?;
            copy(&self.ends()?, 0, &ends, 0, first)?;
            copy(&self.indices()?, 0, &indices, 0, first)?;
            let suffix = self.number_of_blocks().wrapping_sub(last).wrapping_sub(1);
            copy(&self.ends()?, last.wrapping_add(1), &ends, first.wrapping_add(added), suffix)?;
            copy(&self.indices()?, last.wrapping_add(1), &indices, first.wrapping_add(added), suffix)?;
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.block_end_lines = Some(ends); fields.block_indices = Some(indices);
        } else if added.wrapping_add(removed) != 0 {
            let suffix = self.number_of_blocks().wrapping_sub(last).wrapping_sub(1);
            copy(&self.ends()?, last.wrapping_add(1), &self.ends()?, first.wrapping_add(added), suffix)?;
            copy(&self.indices()?, last.wrapping_add(1), &self.indices()?, first.wrapping_add(added), suffix)?;
        }
        if added.wrapping_add(removed) != 0 {
            if let Some(old) = self.blocks_always_redrawn() {
                let set = crate::native_array_set::IntegerSet::new();
                let changed = added.wrapping_sub(removed);
                let mut index = 0_i32;
                // No callback or mutation of old between its live size and
                // valueAt: exactly this internal IntegerSet safety contract.
                while index < old.size() {
                    let block = unsafe { old.value_at(index) }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if block < first { set.try_add(Some(block))?; }
                    if block > last { set.try_add(Some(block.wrapping_add(changed)))?; }
                    index = index.wrapping_add(1);
                }
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blocks_always_redrawn = Some(set);
            }
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).number_of_blocks = new_count;
        let delta = new_lines.wrapping_sub(end.wrapping_sub(start).wrapping_add(1));
        let first_changed = if delta != 0 {
            let changed = first.wrapping_add(added);
            let mut index = changed;
            while index < self.number_of_blocks() {
                let values = self.ends()?;
                let value = read(&values, index)?.wrapping_add(delta);
                write(&values, index, value)?;
                index = index.wrapping_add(1);
            }
            changed
        } else { self.number_of_blocks() };
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.index_first_changed_block = fields.index_first_changed_block.min(first_changed);
        }
        let mut block = first;
        if before {
            write(&self.ends()?, block, start.wrapping_sub(1))?;
            self.update_always_redrawn(block)?;
            write(&self.indices()?, block, INVALID_BLOCK_INDEX)?;
            block = block.wrapping_add(1);
        }
        if current {
            write(&self.ends()?, block, start.wrapping_add(new_lines).wrapping_sub(1))?;
            self.update_always_redrawn(block)?;
            write(&self.indices()?, block, INVALID_BLOCK_INDEX)?;
            block = block.wrapping_add(1);
        }
        if after {
            write(&self.ends()?, block, last_end.wrapping_add(delta))?;
            self.update_always_redrawn(block)?;
            write(&self.indices()?, block, INVALID_BLOCK_INDEX)?;
        }
        Ok(())
    }
    /// Same nullable original backing array, not copied visible entries.
    pub fn block_end_lines(&self) -> Option<BlockArray> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).block_end_lines.clone()
    }
    /// Same nullable original display-list index array.
    pub fn block_indices(&self) -> Option<BlockArray> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).block_indices.clone()
    }
    /// Actual shared ArraySet, including nullable boxed Integer values.
    pub fn blocks_always_redrawn(&self) -> Option<Arc<crate::native_array_set::IntegerSet>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).blocks_always_redrawn.clone()
    }
    /// Original direct array read.
    pub fn block_index(&self, index: i32) -> Result<i32, CallbackFailure> { read(&self.indices()?, index) }
    /// Original direct array write; no extra invalid-index compatibility policy.
    pub fn set_block_index(&self, index: i32, value: i32) -> Result<(), CallbackFailure> { write(&self.indices()?, index, value) }
    /// Original logical block count.
    pub fn number_of_blocks(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).number_of_blocks }
    /// Original renderer's first relocated block marker.
    pub fn index_first_changed_block(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).index_first_changed_block }
    /// Original assignment-only renderer marker setter.
    pub fn set_index_first_changed_block(&self, value: i32) { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).index_first_changed_block = value; }
    /// Original existing coretest setup method, not a new test runner. Each
    /// allocation/field commit/copy has the same partial-failure position.
    pub fn set_blocks_data_for_test(&self, ends: Option<&BlockArray>, indices: Option<&BlockArray>,
        number: i32, total_lines: i32) -> Result<(), CallbackFailure> {
        let ends = ends.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let copied_ends = array(ends.len() as i32)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).block_end_lines = Some(copied_ends);
        let indices = indices.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let copied_indices = array(indices.len() as i32)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).block_indices = Some(copied_indices);
        copy(ends, 0, &self.ends()?, 0, ends.len() as i32)?;
        copy(indices, 0, &self.indices()?, 0, indices.len() as i32)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).number_of_blocks = number;
        loop {
            let size = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .ints.as_ref().expect("original initialized packed ints").size();
            if size >= total_lines { break; }
            let values = zeroes(5)?;
            self.with_ints_mut(|ints| ints.insert(size, Some(&values)))?;
        }
        Ok(())
    }
}
