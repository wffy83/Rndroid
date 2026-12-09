// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor-only SDK for the SAME original LinkedList, not a queue algorithm.
use native_application_abi::Reference;
use std::{marker::PhantomData, mem::MaybeUninit, rc::Rc};
extern "C" { fn native_linked_list_sdk_new(output: *mut Reference); }
/// One original caller-owned empty Core LinkedList API object; not Send.
pub struct LinkedList { _object: Reference, _owner: PhantomData<Rc<()>> }
impl Default for LinkedList {
    fn default() -> Self { Self::new() }
}
impl LinkedList {
    /// Original LinkedList() on its caller's constructing owner. Active deque
    /// operations are not supplied merely because an empty instance is needed.
    pub fn new() -> Self {
        let mut output = MaybeUninit::uninit();
        unsafe { native_linked_list_sdk_new(output.as_mut_ptr());
            Self { _object: output.assume_init(), _owner: PhantomData } }
    }
}
