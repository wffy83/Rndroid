// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.util.LinkedList's original empty-constructor state. The cold Launcher
//! swipe detectors allocate this Core object even though they enqueue no state
//! changes before a gesture. Nodes/elements and active deque operations are not
//! selected here; no APP container substitutes for this allocation.
pub mod sdk_owner;

/// Original AbstractList.modCount and LinkedList.size/first/last fields.
/// The selected constructor has no node allocation or collection callback.
pub struct LinkedList {
    _mod_count: i32,
    _size: i32,
    _first: Option<std::rc::Rc<Node>>,
    _last: Option<std::rc::Rc<Node>>,
}
struct Node {
    _item: Option<native_application_abi::Reference>,
    _next: Option<std::rc::Rc<Node>>,
    _prev: Option<std::rc::Weak<Node>>,
}
impl Default for LinkedList {
    fn default() -> Self { Self::new() }
}
impl LinkedList {
    /// Original empty constructor: modCount/size zero and first/last null.
    /// No element/node allocation, queue or gesture state is created.
    pub fn new() -> Self {
        Self { _mod_count: 0, _size: 0, _first: None, _last: None }
    }
}
