// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUResourceBundle WholeBundle, container/parent nodes and BUNDLE_CACHE.
//! Only native reference bookkeeping uses the cache lock. Reader operations,
//! loading, user callbacks and fallible MemoryRef cleanup run outside that lock.

use super::values::{Error, View};
use native_icu_resource_reader_abi as reader;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    ffi::c_void,
    ptr,
    sync::{Arc, Weak},
};

enum Cached {
    Missing,
    Node(Weak<Node>),
}
static CACHE: Lazy<Mutex<HashMap<Vec<u16>, Cached>>> = Lazy::new(|| Mutex::new(HashMap::new()));

pub(super) struct WholeBundle {
    pub base_name: Vec<u16>,
    pub locale: Vec<u16>,
    reader: *const c_void,
}
// A WholeBundle holds one explicitly owned reference to the immutable Reader.
// Its final release is transferred to Cleanup, never performed by an infallible Drop.
unsafe impl Send for WholeBundle {}
unsafe impl Sync for WholeBundle {}

pub(super) struct Node {
    pub whole: Arc<WholeBundle>,
    pub key: Vec<u16>,
    resource: i32,
    string: Option<Vec<u16>>,
    container: Option<Arc<Node>>,
    // The original field can be replaced when constructing an alias's parent
    // chain. Children copy its value at their construction, not a live indirection.
    parent: Mutex<Option<Arc<Node>>>,
}

/// An owned Arc reference, represented as a raw pointer to make fallible final
/// Reader cleanup explicit. Every acquired Link must be transferred or drained.
pub(super) type Link = *const Node;

impl Node {
    pub fn reader_value(&self) -> reader::ResourceValue {
        reader::ResourceValue {
            reader: self.whole.reader,
            resource: self.resource,
        }
    }
    pub fn view(&self) -> View<'_> {
        // The returned view cannot outlive this retained node/WholeBundle.
        unsafe { View::from_word(self.whole.reader, self.resource) }
    }
    pub fn string(&self) -> Result<Vec<u16>, Error> {
        match &self.string {
            Some(value) => Ok(value.clone()),
            None => self.view().string(),
        }
    }
    pub fn equal_bundle(&self, other: &Self) -> bool {
        self.whole.base_name == other.whole.base_name && self.whole.locale == other.whole.locale
    }
}

/// Transfers the reader reference only on success. On error the caller still
/// owns it (normally through the original Reader Open result).
pub(super) unsafe fn root(
    reader: *const c_void,
    base_name: Vec<u16>,
    locale: Vec<u16>,
) -> Result<Link, Error> {
    let resource = View::root(reader)?.word();
    Ok(Arc::into_raw(Arc::new(Node {
        whole: Arc::new(WholeBundle {
            base_name,
            locale,
            reader,
        }),
        key: Vec::new(),
        resource,
        string: None,
        container: None,
        parent: Mutex::new(None),
    })))
}

pub(super) unsafe fn child(container: Link, key: Vec<u16>, resource: i32) -> Result<Link, Error> {
    let base = &*container;
    // Original ResourceString constructs eagerly. Large strings can be served
    // by the reader cache on demand; SoftReference storage itself is VM-only.
    let string = View::from_word(base.whole.reader, resource).construct()?;
    let string = string.filter(|value| value.len() < 12); // Reader.LARGE_SIZE / 2
    let _cache = CACHE.lock();
    Arc::increment_strong_count(container);
    Ok(Arc::into_raw(Arc::new(Node {
        whole: base.whole.clone(),
        key,
        resource,
        string,
        container: Some(Arc::from_raw(container)),
        parent: Mutex::new(base.parent.lock().clone()),
    })))
}

pub(super) unsafe fn retain(node: Link) -> Link {
    let _cache = CACHE.lock();
    Arc::increment_strong_count(node);
    node
}

/// Returns a separately retained parent, or null. The caller holds node live.
pub(super) unsafe fn parent(node: Link) -> Link {
    let _cache = CACHE.lock();
    (*node)
        .parent
        .lock()
        .as_ref()
        .map_or(ptr::null(), |parent| Arc::into_raw(parent.clone()))
}

/// Returns a borrowed container; the caller's retained node keeps it alive.
pub(super) unsafe fn container(node: Link) -> Link {
    (*node).container.as_ref().map_or(ptr::null(), Arc::as_ptr)
}

/// Transfers the replaced parent's reference to the caller for explicit cleanup.
/// Passing null is the original setParent(null), not a missing dependency value.
pub(super) unsafe fn set_parent(node: Link, parent: Link) -> Link {
    let _cache = CACHE.lock();
    let new_parent = if parent.is_null() {
        None
    } else {
        Arc::increment_strong_count(parent);
        Some(Arc::from_raw(parent))
    };
    // Ordinary Option::drop could lose the final reader's fallible cleanup.
    std::mem::replace(&mut *(*node).parent.lock(), new_parent).map_or(ptr::null(), Arc::into_raw)
}

pub(super) unsafe fn path(mut node: Link) -> Vec<Vec<u16>> {
    let mut path = Vec::new();
    while !container(node).is_null() {
        path.push((*node).key.clone());
        node = container(node);
    }
    path.reverse();
    path
}

/// None: no live cached entry; Some(null): original cached null result;
/// Some(node): separately retained live cached instance.
pub(super) fn cached(key: &[u16]) -> Option<Link> {
    let cache = CACHE.lock();
    match cache.get(key) {
        Some(Cached::Missing) => Some(ptr::null()),
        Some(Cached::Node(value)) => value.upgrade().map(Arc::into_raw),
        None => None,
    }
}

/// Called after loading and parent construction, outside the cache lock.
/// The input reference remains caller-owned. The result is a separately owned
/// reference, including when the candidate wins; a racing winner is returned.
pub(super) unsafe fn publish(key: Vec<u16>, candidate: Link) -> Result<Link, Error> {
    let mut cache = CACHE.lock();
    match cache.get(&key) {
        Some(Cached::Missing) => return Ok(ptr::null()),
        Some(Cached::Node(value)) => {
            if let Some(winner) = value.upgrade() {
                return Ok(Arc::into_raw(winner));
            }
        }
        None => (),
    }
    cache.try_reserve(1).map_err(|_| Error::Allocation)?;
    let entry = if candidate.is_null() {
        Cached::Missing
    } else {
        // Borrow the caller's strong reference without decrementing it.
        let candidate_arc = Arc::from_raw(candidate);
        let weak = Arc::downgrade(&candidate_arc);
        let _ = Arc::into_raw(candidate_arc);
        Arc::increment_strong_count(candidate);
        Cached::Node(weak)
    };
    cache.insert(key, entry);
    Ok(candidate)
}

/// Operation-local cleanup, not a new process-wide finalizer. The owner result
/// cannot be destroyed until this is drained; each failure is sent to the
/// existing Cleaner/Runtime boundary before the next release is attempted.
#[must_use]
#[derive(Default)]
pub(super) struct Cleanup {
    pub nodes: Vec<Link>,
    pub readers: Vec<*const c_void>,
}
impl Cleanup {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.readers.is_empty()
    }

    pub unsafe fn next(&mut self) -> Option<reader::Failure> {
        while self.readers.is_empty() {
            let node = self.nodes.pop()?;
            if node.is_null() {
                continue;
            }
            let _cache = CACHE.lock();
            // All Node/WholeBundle strong transitions and weak upgrades use
            // this lock, including the failed-try_unwrap decrement below.
            let node = match Arc::try_unwrap(Arc::from_raw(node)) {
                Ok(node) => node,
                Err(shared) => {
                    drop(shared);
                    continue;
                }
            };
            if let Some(container) = node.container {
                self.nodes.push(Arc::into_raw(container));
            }
            if let Some(parent) = node.parent.into_inner() {
                self.nodes.push(Arc::into_raw(parent));
            }
            match Arc::try_unwrap(node.whole) {
                Ok(whole) => self.readers.push(whole.reader),
                Err(shared) => drop(shared),
            }
        }
        // No bundle/cache lock spans Reader release or the final MemoryRef cleanup.
        let mut pool = ptr::null();
        let result =
            reader::native_icu_resource_reader_release(self.readers.pop().unwrap(), &mut pool);
        if !pool.is_null() {
            self.readers.push(pool);
        }
        Some(result)
    }
}
