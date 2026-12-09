// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Stateless UResourceBundle C client. Nodes and original failures belong to
//! the operation that acquired them; no cache, loader or cleanup policy here.
#![allow(missing_docs)]
use native_icu_resource_bundle_abi as abi;
use std::{ffi::c_void, mem::MaybeUninit, ptr};
pub type Node = *const c_void;
#[derive(Debug)]
pub enum Error {
    Bundle(*mut c_void),
    Query { code: i32, detail: i32 },
    Allocation,
}
impl Error {
    pub fn is_missing(&self) -> bool {
        match self {
            Self::Bundle(p) => unsafe { view(*p).code == 1 },
            _ => false,
        }
    }
    pub unsafe fn take_data_error(&self) -> *mut c_void {
        match self {
            Self::Bundle(p) => abi::native_icu_bundle_take_data_error(*p),
            _ => ptr::null_mut(),
        }
    }
}
unsafe fn view(p: *const c_void) -> abi::View {
    let mut value = MaybeUninit::uninit();
    abi::native_icu_bundle_view(p, value.as_mut_ptr());
    value.assume_init()
}
fn query(q: abi::Query) -> Result<i32, Error> {
    if q.code == 0 {
        Ok(q.value)
    } else {
        Err(Error::Query {
            code: q.code,
            detail: q.detail,
        })
    }
}
unsafe fn append<T: Copy>(context: *mut c_void, data: *const T, length: usize) {
    let output = &mut *context.cast::<Result<Vec<T>, Error>>();
    if let Ok(value) = output {
        if value.try_reserve(length).is_err() {
            *output = Err(Error::Allocation);
        } else {
            value.extend_from_slice(std::slice::from_raw_parts(data, length));
        }
    }
}
unsafe extern "C" fn text(c: *mut c_void, p: *const u16, n: usize) {
    append(c, p, n);
}
unsafe extern "C" fn ints(c: *mut c_void, p: *const i32, n: usize) {
    append(c, p, n);
}
unsafe extern "C" fn bytes(c: *mut c_void, p: *const u8, n: usize) {
    append(c, p, n);
}
unsafe extern "C" fn strings(
    c: *mut c_void,
    _index: usize,
    _total: usize,
    p: *const u16,
    n: usize,
) {
    let all = &mut *c.cast::<Result<Vec<Vec<u16>>, Error>>();
    if let Ok(all) = all {
        let mut item = Ok(Vec::<u16>::new());
        append((&mut item as *mut Result<Vec<u16>, Error>).cast(), p, n);
        match item {
            Ok(item) if all.try_reserve(1).is_ok() => all.push(item),
            _ => *c.cast::<Result<Vec<Vec<u16>>, Error>>() = Err(Error::Allocation),
        }
    }
}
#[derive(Default)]
pub struct Access {
    nodes: Vec<Node>,
    results: Vec<*mut c_void>,
    next: usize,
}
impl Access {
    unsafe fn take_nullable(&mut self, result: *mut c_void) -> Result<Option<Node>, Error> {
        self.results.push(result);
        if view(result).code != 0 {
            return Err(Error::Bundle(result));
        }
        let node = abi::native_icu_bundle_take(result);
        if node.is_null() {
            Ok(None)
        } else {
            self.nodes.push(node);
            Ok(Some(node))
        }
    }
    pub unsafe fn find(
        &mut self,
        node: Node,
        key: &[u16],
        mode: u8,
    ) -> Result<Option<Node>, Error> {
        self.take_nullable(abi::native_icu_bundle_find(
            node,
            key.as_ptr(),
            key.len(),
            mode,
        ))
    }
    pub unsafe fn at_index(&mut self, node: Node, index: i32) -> Result<Option<Node>, Error> {
        self.take_nullable(abi::native_icu_bundle_at_index(node, index))
    }
    pub unsafe fn size(&self, node: Node) -> Result<i32, Error> {
        query(abi::native_icu_bundle_size(node))
    }
    /// Caller retains the original callback error if the sink returns false.
    pub unsafe fn all_items(
        &mut self,
        node: Node,
        path: &[u16],
        context: *mut c_void,
        sink: abi::Sink,
    ) -> Result<(), Error> {
        let result =
            abi::native_icu_bundle_all_items(node, path.as_ptr(), path.len(), context, sink);
        self.results.push(result);
        if view(result).code == 0 {
            Ok(())
        } else {
            Err(Error::Bundle(result))
        }
    }
    pub unsafe fn locale_id(&self, node: Node) -> Result<Vec<u16>, Error> {
        let mut out = Ok(Vec::<u16>::new());
        abi::native_icu_bundle_locale_id(
            node,
            (&mut out as *mut Result<Vec<u16>, Error>).cast(),
            text,
        );
        out
    }
    unsafe fn take(&mut self, result: *mut c_void) -> Result<Node, Error> {
        self.results.push(result);
        if view(result).code != 0 {
            return Err(Error::Bundle(result));
        }
        let node = abi::native_icu_bundle_take(result);
        assert!(!node.is_null());
        self.nodes.push(node);
        Ok(node)
    }
    pub fn open(&mut self, name: &[u16], kind: u8) -> Result<Node, Error> {
        unsafe { self.take(abi::native_icu_bundle_open(name.as_ptr(), name.len(), kind)) }
    }
    pub fn open_in(&mut self, base: &[u16], name: &[u16], kind: u8) -> Result<Node, Error> {
        unsafe {
            self.take(abi::native_icu_bundle_open_in(
                base.as_ptr(),
                base.len(),
                name.as_ptr(),
                name.len(),
                kind,
            ))
        }
    }
    /// Transfer one operation-owned node into the original caller's retained field.
    pub fn take_node(&mut self, node: Node) -> Node {
        let index = self
            .nodes
            .iter()
            .position(|p| *p == node)
            .expect("owned node reference");
        self.nodes.remove(index)
    }
    /// Consume a retained field without losing the original fallible release outcome.
    pub unsafe fn release_node(&mut self, node: Node) {
        self.results.push(abi::native_icu_bundle_release(node));
    }
    pub unsafe fn get(&mut self, node: Node, name: &[u16]) -> Result<Node, Error> {
        self.take(abi::native_icu_bundle_get(node, name.as_ptr(), name.len()))
    }
    pub unsafe fn index(&mut self, node: Node, index: i32) -> Result<Node, Error> {
        self.take(abi::native_icu_bundle_index(node, index))
    }
    pub unsafe fn get_with_fallback(&mut self, node: Node, path: &[u16]) -> Result<Node, Error> {
        self.take(abi::native_icu_bundle_get_with_fallback(
            node,
            path.as_ptr(),
            path.len(),
        ))
    }
    pub unsafe fn string_with_fallback(
        &mut self,
        node: Node,
        path: &[u16],
        required: bool,
    ) -> Result<Option<Vec<u16>>, Error> {
        let result =
            abi::native_icu_bundle_string_with_fallback(node, path.as_ptr(), path.len(), required);
        self.results.push(result);
        if view(result).code != 0 {
            return Err(Error::Bundle(result));
        }
        let mut out = Ok(Vec::<u16>::new());
        let present = abi::native_icu_bundle_path_text(
            result,
            (&mut out as *mut Result<Vec<u16>, Error>).cast(),
            text,
        );
        out.map(|value| if present { Some(value) } else { None })
    }
    pub unsafe fn kind(&self, node: Node) -> i32 {
        abi::native_icu_bundle_type(node)
    }
    pub unsafe fn int(&self, node: Node) -> Result<i32, Error> {
        query(abi::native_icu_bundle_int(node))
    }
    pub unsafe fn string(&self, node: Node) -> Result<Vec<u16>, Error> {
        let mut out = Ok(Vec::<u16>::new());
        query(abi::native_icu_bundle_string(
            node,
            (&mut out as *mut Result<Vec<u16>, Error>).cast(),
            text,
        ))?;
        out
    }
    pub unsafe fn strings(&self, node: Node) -> Result<Vec<Vec<u16>>, Error> {
        let mut out = Ok(Vec::<Vec<u16>>::new());
        query(abi::native_icu_bundle_strings(
            node,
            (&mut out as *mut Result<Vec<Vec<u16>>, Error>).cast(),
            strings,
        ))?;
        out
    }
    pub unsafe fn vector(&self, node: Node) -> Result<Vec<i32>, Error> {
        let mut out = Ok(Vec::<i32>::new());
        query(abi::native_icu_bundle_vector(
            node,
            (&mut out as *mut Result<Vec<i32>, Error>).cast(),
            ints,
        ))?;
        out
    }
    pub unsafe fn binary(&self, node: Node) -> Result<Vec<u8>, Error> {
        let mut out = Ok(Vec::<u8>::new());
        query(abi::native_icu_bundle_binary(
            node,
            (&mut out as *mut Result<Vec<u8>, Error>).cast(),
            bytes,
        ))?;
        out
    }
    /// Consumes node references, retaining every fallible cleanup outcome.
    pub unsafe fn finish(&mut self) {
        while let Some(node) = self.nodes.pop() {
            self.results.push(abi::native_icu_bundle_release(node));
        }
    }
    pub unsafe fn cleanup(&mut self, failure: *mut abi::Failure) -> bool {
        while let Some(result) = self.results.get(self.next) {
            if abi::native_icu_bundle_cleanup_next(*result, failure) {
                return true;
            }
            self.next += 1;
        }
        false
    }
    pub unsafe fn drained(&self) -> bool {
        self.nodes.is_empty()
            && self
                .results
                .iter()
                .all(|r| abi::native_icu_bundle_result_drained(*r))
    }
    /// Call only after drained(); failure metadata is borrowed until this point.
    pub unsafe fn release(&mut self) {
        assert!(self.drained());
        for result in self.results.drain(..) {
            assert!(abi::native_icu_bundle_result_release(result));
        }
    }
}
