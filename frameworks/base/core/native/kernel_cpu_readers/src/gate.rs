// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Owner-private CPU-reader exclusion, with actual clock/source callback reentry and downgrade.
//! The short bookkeeping mutex never spans a callback or data operation. This is not a Java
//! lock/AQS compatibility type: only these readers' read/write scopes exist.
use std::{collections::HashMap, marker::PhantomData, rc::Rc, sync::{Mutex, Condvar}, thread::{self, ThreadId}};
#[derive(Default)]
struct State { readers: usize, read_holds: HashMap<ThreadId, usize>, waiting_writers: usize, writer: Option<ThreadId>, writes: usize }
#[derive(Default)]
pub(super) struct Gate { state: Mutex<State>, changed: Condvar }
pub(super) struct Read<'a> { gate: &'a Gate, _thread: PhantomData<Rc<()>> }
pub(super) struct Write<'a> { gate: &'a Gate, _thread: PhantomData<Rc<()>> }
impl Gate {
    pub fn read(&self) -> Read<'_> {
        let id = thread::current().id();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        while (state.writer.is_some() && state.writer != Some(id))
            || (state.waiting_writers != 0 && state.writer != Some(id) && !state.read_holds.contains_key(&id)) {
            state = self.changed.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        state.readers += 1; *state.read_holds.entry(id).or_default() += 1;
        Read { gate: self, _thread: PhantomData }
    }
    pub fn write(&self) -> Write<'_> {
        let id = thread::current().id();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.waiting_writers += 1;
        while state.writer != Some(id) && (state.writer.is_some() || state.readers != 0) {
            state = self.changed.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        state.waiting_writers -= 1;
        state.writer = Some(id); state.writes += 1;
        Write { gate: self, _thread: PhantomData }
    }
}
impl<'a> Write<'a> {
    pub fn downgrade(self) -> Read<'a> {
        let gate = self.gate;
        let mut state = gate.state.lock().unwrap_or_else(|e| e.into_inner());
        state.readers += 1; *state.read_holds.entry(thread::current().id()).or_default() += 1; state.writes -= 1;
        if state.writes == 0 { state.writer = None; }
        gate.changed.notify_all();
        std::mem::forget(self);
        Read { gate, _thread: PhantomData }
    }
}
impl Drop for Write<'_> {
    fn drop(&mut self) {
        let mut state = self.gate.state.lock().unwrap_or_else(|e| e.into_inner());
        state.writes -= 1; if state.writes == 0 { state.writer = None; }
        self.gate.changed.notify_all();
    }
}
impl Drop for Read<'_> {
    fn drop(&mut self) {
        let mut state = self.gate.state.lock().unwrap_or_else(|e| e.into_inner());
        state.readers -= 1;
        let id = thread::current().id();
        let holds = state.read_holds.get_mut(&id).expect("same-thread read lease");
        *holds -= 1; if *holds == 0 { state.read_holds.remove(&id); }
        self.gate.changed.notify_all();
    }
}
