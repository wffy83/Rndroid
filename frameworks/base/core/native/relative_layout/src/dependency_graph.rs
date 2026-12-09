// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/RelativeLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original RelativeLayout.DependencyGraph and its one Framework Node pool.
//! Generic values call the original shared ArrayMap/SparseArray/Pools owners;
//! none of their algorithms are reproduced in RelativeLayout or the APP.
use native_array_map::{ArrayMap, KeyHash};
#[cfg(native_framework_libcore)]
use crate::native_array_map;
use native_handler_runtime::CallbackFailure;
use crate::native_pools::SynchronizedPool;
use crate::native_sparse_array::SparseArray;
use crate::native_view::ViewBinding;
use std::{collections::VecDeque, sync::{Arc, Mutex, Weak}};

/// The original Object hash/equals on the whole Node allocation, not its View,
/// an inherited field, trait vtable or an escaping source envelope.
#[derive(Clone)]
struct NodeKey(Weak<Node>);
impl PartialEq for NodeKey { fn eq(&self, other: &Self) -> bool { Weak::ptr_eq(&self.0, &other.0) } }
impl Eq for NodeKey {}
impl KeyHash for NodeKey { fn original_hash(&self) -> i32 { self.0.as_ptr() as usize as u32 as i32 } }

struct NodeFields {
    view: Option<ViewBinding>,
    dependents: ArrayMap<NodeKey, Weak<Node>>,
    dependencies: SparseArray<Weak<Node>>,
}
pub(super) struct Node { fields: Mutex<NodeFields> }
// Only this original class-static pool is shared. Node values contain no APP
// code when pooled; release below clears the same view/dependency fields first.
static NODE_POOL: Mutex<Option<Arc<SynchronizedPool<Node>>>> = Mutex::new(None);
fn pool() -> Result<Arc<SynchronizedPool<Node>>, CallbackFailure> {
    let mut slot = NODE_POOL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(pool) = slot.as_ref() { return Ok(pool.clone()); }
    let pool = Arc::new(SynchronizedPool::new(100)?);
    *slot = Some(pool.clone()); Ok(pool)
}
impl Node {
    fn acquire(view: ViewBinding) -> Result<Arc<Self>, CallbackFailure> {
        let node = pool()?.acquire()?.unwrap_or_else(|| Arc::new(Node { fields: Mutex::new(NodeFields {
            view: None, dependents: ArrayMap::new(), dependencies: SparseArray::new(),
        }) }));
        node.set_view(Some(view))?; Ok(node)
    }
    fn set_view(&self, view: Option<ViewBinding>) -> Result<(), CallbackFailure> {
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).view, view);
        drop(old); Ok(())
    }
    pub(super) fn view(&self) -> Option<ViewBinding> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone()
    }
    fn clear_edges(&self) {
        // These dependencies contain only nonvirtual Weak<Node> handles.
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.dependencies.clear().expect("valid private SparseArray prefix");
            std::mem::replace(&mut fields.dependents, ArrayMap::new())
        };
        drop(old);
    }

    fn release(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.set_view(None)?;
        self.clear_edges();
        let _ = pool()?.release(Some(self))?; Ok(())
    }
}

struct GraphFields {
    nodes: Vec<Arc<Node>>, key_nodes: SparseArray<Arc<Node>>, roots: VecDeque<Arc<Node>>,
}
pub(super) struct Graph { fields: Mutex<GraphFields> }
impl Graph {
    pub(super) fn new() -> Self {
        Self { fields: Mutex::new(GraphFields {
            nodes: Vec::new(), key_nodes: SparseArray::new(), roots: VecDeque::new(),
        }) }
    }
    pub(super) fn bindings(&self) -> Vec<ViewBinding> {
        let nodes = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut nodes = fields.nodes.clone();
            // An mNodes.add OOM occurs after mKeyNodes.put. Preserve that
            // actual key-only Node prefix rather than weakening it away.
            for node in fields.key_nodes.resident_values() {
                if !nodes.iter().any(|prior| Arc::ptr_eq(prior, &node)) { nodes.push(node.clone()); }
            }
            nodes
        };
        nodes.iter().filter_map(|node| node.view()).collect()
    }
    pub(super) fn clear(&self) -> Result<(), CallbackFailure> {
        let nodes = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).nodes.clone();
        for node in &nodes { node.release()?; }
        let retired_nodes = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut fields.nodes)
        };
        drop(retired_nodes);
        // mKeyNodes is fixed in this Graph. Final Node/View retirement runs
        // outside Graph's field guard, on the captured original Object[].
        SparseArray::clear_with(|operation| {
            operation(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).key_nodes);
        })?;
        let roots = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut fields.roots)
        };
        drop(roots); Ok(())
    }

    pub(super) fn add(&self, view: ViewBinding, id: i32) -> Result<(), CallbackFailure> {
        let node = Node::acquire(view)?;
        if id != -1 {
            // Original mKeyNodes.put; an OOM after the put keeps that prefix.
            let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .key_nodes.put(id, node.clone())?;
            drop(old);
        }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.nodes.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        fields.nodes.push(node);
        Ok(())
    }
    pub(super) fn node(&self, id: i32) -> Option<Arc<Node>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .key_nodes.get(id)
    }
    /// Original findRoots consumes the current unresolved mRules, not a new
    /// getRules(direction) call. The caller supplies the actual same-param read
    /// outside Graph/Node storage guards with the container's field root live.
    pub(super) fn find_roots(&self, filter: &[usize], rules: &[[i32; 22]])
        -> Result<(), CallbackFailure> {
        let nodes = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).nodes.clone();
        for node in &nodes { node.clear_edges(); }
        for (node, rules) in nodes.iter().zip(rules) {
            for relation in filter {
                let rule = rules[*relation];
                // ResourceId.isValid additionally admits package IDs with the
                // high bit set; negative boolean TRUE has no valid entry/type.
                let valid_resource = rule != -1 && (rule as u32 & 0xff00_0000 != 0)
                    && (rule as u32 & 0x00ff_0000 != 0);
                if rule <= 0 && !valid_resource { continue; }
                let Some(dependency) = self.node(rule) else { continue; };
                if Arc::ptr_eq(&dependency, node) { continue; }
                let old = dependency.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .dependents.insert(NodeKey(Arc::downgrade(node)), Arc::downgrade(node));
                drop(old);
                let old = node.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .dependencies.put(rule, Arc::downgrade(&dependency))?;
                drop(old);
            }
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).roots.clear();
        for node in &nodes {
            if node.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .dependencies.size_compacted() == 0 {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .roots.push_back(node.clone());
            }
        }
        Ok(())
    }
    pub(super) fn poll_last_root(&self) -> Option<Arc<Node>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).roots.pop_back()
    }
    /// Called after the original sorted[index++] = view store. The original
    /// dependents ArrayMap's signed hash order, and root LIFO order, stay intact.
    pub(super) fn visit_dependents(&self, node: &Arc<Node>, view_id: i32) {
        let count = node.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dependents.len();
        for index in 0..count {
            let dependent = {
                let fields = node.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                // Declared after the guard: this iterator retires first, and
                // only the same upgraded Node is returned from the locked scope.
                let mut dependents=fields.dependents.values();
                dependents.nth(index).and_then(Weak::upgrade)
            };
            let dependent = dependent.expect("same graph's mNodes owns every internal dependent");
            let empty = {
                let mut fields = dependent.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                drop(fields.dependencies.delete(view_id));
                fields.dependencies.size_compacted() == 0
            };
            if empty { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .roots.push_back(dependent); }
        }
    }
}
impl Drop for Graph {
    fn drop(&mut self) {
        // Language retirement of this private graph cannot make its inward
        // dependency edges roots. Shared pooled nodes are already clear on
        // explicit graph.clear; a failed sort's nodes retire with this owner.
        let fields = self.fields.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner);
        for node in &fields.nodes {
            let view = node.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.take();
            drop(view); node.clear_edges();
        }
    }
}
