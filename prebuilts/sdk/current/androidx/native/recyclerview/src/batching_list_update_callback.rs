// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BatchingListUpdateCallback. The selected caller's change payload
//! is the original default null; batching retains notification/failure order.
use native_handler_runtime::CallbackFailure;

pub trait ListUpdateCallback {
    fn on_inserted(&self, position: i32, count: i32) -> Result<(), CallbackFailure>;
    fn on_removed(&self, position: i32, count: i32) -> Result<(), CallbackFailure>;
    fn on_changed(&self, position: i32, count: i32) -> Result<(), CallbackFailure>;
}
pub struct BatchingListUpdateCallback<'a> {
    wrapped: &'a dyn ListUpdateCallback, kind: i32, position: i32, count: i32,
}
impl<'a> BatchingListUpdateCallback<'a> {
    pub fn new(wrapped: &'a dyn ListUpdateCallback) -> Self {
        Self { wrapped, kind: 0, position: -1, count: -1 }
    }
    pub fn dispatch_last_event(&mut self) -> Result<(), CallbackFailure> {
        match self.kind {
            0 => return Ok(()),
            1 => self.wrapped.on_inserted(self.position, self.count)?,
            2 => self.wrapped.on_removed(self.position, self.count)?,
            3 => self.wrapped.on_changed(self.position, self.count)?,
            _ => unreachable!("original batching event type"),
        }
        // A thrown callback leaves the original pending event unchanged.
        self.kind = 0;
        Ok(())
    }
    pub fn on_inserted(&mut self, position: i32, count: i32) -> Result<(), CallbackFailure> {
        if self.kind == 1 && position >= self.position
            && position <= self.position.wrapping_add(self.count) {
            self.count = self.count.wrapping_add(count);
            self.position = position.min(self.position);
            return Ok(());
        }
        self.dispatch_last_event()?;
        self.position = position; self.count = count; self.kind = 1; Ok(())
    }
    pub fn on_removed(&mut self, position: i32, count: i32) -> Result<(), CallbackFailure> {
        if self.kind == 2 && self.position >= position
            && self.position <= position.wrapping_add(count) {
            self.count = self.count.wrapping_add(count); self.position = position;
            return Ok(());
        }
        self.dispatch_last_event()?;
        self.position = position; self.count = count; self.kind = 2; Ok(())
    }
    pub fn on_changed(&mut self, position: i32, count: i32) -> Result<(), CallbackFailure> {
        // Both payloads are null in the selected original Callback overload.
        if self.kind == 3 && !(position > self.position.wrapping_add(self.count)
            || position.wrapping_add(count) < self.position) {
            let end = self.position.wrapping_add(self.count);
            self.position = position.min(self.position);
            self.count = end.max(position.wrapping_add(count)).wrapping_sub(self.position);
            return Ok(());
        }
        self.dispatch_last_event()?;
        self.position = position; self.count = count; self.kind = 3; Ok(())
    }
}
