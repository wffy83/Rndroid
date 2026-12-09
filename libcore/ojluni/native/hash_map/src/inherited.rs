// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! HashMap's original node operations across virtual key calls. The declaring
//! HashMap/LinkedHashMap keeps its own fields and monitor; only short primitive
//! storage loans enter the same table/Nodes implementation here.
use super::{Entry, Resize, Table, TableMap, TreeMutationError};
use native_handler_runtime::CallbackFailure;
use std::{cmp::Ordering, collections::TryReserveError, sync::Arc};

/// The original stored key's comparison operations. The same inherited Node's
/// immutable key loan stays alive across these calls; reading it never clones
/// the object or its String/array value.
pub trait StoredKey {
    /// Positive original Comparable declaration, or known non-Comparable.
    fn comparable(&self, other: &Self) -> Result<Option<i32>, CallbackFailure>;
    /// Original tieBreakOrder, reached only after the original search/compare.
    fn tie_break(&self, other: &Self) -> Result<Ordering, CallbackFailure>;
}

/// This operation's already evaluated hash and original key receiver. A query
/// is borrowed; only a real newNode asks it to retain a stored key.
pub trait Query<K: StoredKey> {
    /// HashMap.hash after the original single virtual hashCode call.
    fn spread_hash(&self) -> i32;
    /// Original identity-or-equals expression with THIS query as receiver.
    fn matches(&self, stored: &K) -> Result<bool, CallbackFailure>;
    /// Positive original Comparable call, or known non-Comparable.
    fn comparable(&self, stored: &K) -> Result<Option<i32>, CallbackFailure>;
    /// Original nonzero tie direction after the required subtree search.
    fn tie_break(&self, stored: &K) -> Result<Ordering, CallbackFailure>;
    /// Retains the same key only at the original node construction point.
    fn stored(&self) -> K;
}

/// Same declaring object and its actual table, node fields and subclass hooks.
/// This is a Rust storage accessor, not an object/class protocol or state owner.
///
/// # Safety
/// Every loan must use the SAME map allocation and serialize all aliases of its
/// table. No map/node borrow may escape; Value cloning is a nonvirtual retain.
/// changed and node hooks run no application code under data loans. User calls,
/// allocation-failure construction and final key/value release run after loans.
pub unsafe trait Owner {
    /// Original stored key/capability.
    type Key: StoredKey;
    /// Actual stored node value or LinkedHashMap entry, cheaply retained.
    type Value: Clone;
    /// Original put input, kept independently through the operation.
    type Input;
    /// Original nullable value result, separate from a subclass's retained entry.
    type Output;
    /// Read-only short loan of this object's actual inherited HashMap fields.
    fn read<R>(&self, read: impl FnOnce(Option<&TableMap<Self::Key, Self::Value>>) -> R) -> R;
    /// Mutable short loan of those same fields.
    fn write<R>(&self, write: impl FnOnce(Option<&mut TableMap<Self::Key, Self::Value>>) -> R)
        -> R;
    /// Original modCount commit, without a second data loan or virtual callback.
    fn changed(&self);
    /// Original newNode/newTreeNode value and subclass link publication.
    fn new_value(
        &self,
        key: &Self::Key,
        value: &Self::Input,
        tree: bool,
    ) -> Result<Self::Value, CallbackFailure>;
    /// Original replacementNode/replacementTreeNode and subclass transferLinks.
    fn replacement_value(
        &self,
        key: &Self::Key,
        value: &Self::Value,
        tree: bool,
    ) -> Result<Self::Value, CallbackFailure>;
    /// Original in-place Node.value update; the previous value remains retained.
    fn replace(&self, index: usize, value: &Self::Input) -> Self::Output;
    /// Reads the same node's current value at the original return point.
    fn value(&self, stored: &Self::Value) -> Self::Output;
    /// Original afterNodeAccess, called while the captured node remains pinned.
    fn accessed(&self, value: &Self::Value);
    /// Original afterNodeRemoval, after its size/modCount commits.
    fn removed(&self, value: &Self::Value);
    /// Original afterNodeInsertion; ordinary put passes true, copy construction false.
    fn inserted(&self, evict: bool) -> Result<(), CallbackFailure>;
    /// Original declaring node class's reached internal tree error.
    fn tree_failure(&self, failure: TreeFailure) -> CallbackFailure;
}

/// A reached original internal tree operation failure, without guessed classes.
#[derive(Clone, Copy)]
pub enum TreeFailure {
    /// Original captured root was null at its field dereference.
    NullRoot,
    /// Actual non-TreeNode occupied an original required TreeNode position.
    ClassCast,
}
impl From<TreeMutationError> for TreeFailure {
    fn from(value: TreeMutationError) -> Self {
        match value {
            TreeMutationError::NullRoot => Self::NullRoot,
            TreeMutationError::ClassCast => Self::ClassCast,
        }
    }
}
fn allocation(_: TryReserveError) -> CallbackFailure {
    native_throwable_sdk::out_of_memory_failure()
}

pub(in crate::native_integer_hash_map) struct Read<K> {
    pub(in crate::native_integer_hash_map) hash: i32,
    pub(in crate::native_integer_hash_map) key: Arc<K>,
    pub(in crate::native_integer_hash_map) tree: bool,
    pub(in crate::native_integer_hash_map) left: Option<usize>,
    pub(in crate::native_integer_hash_map) right: Option<usize>,
}
/// owner / call borrow / original declaring object / operation RETURN.
/// table / same-array loan / original captured Node[] / scope DROP.
/// queries in the original map retain captured Nodes until the final scope ends;
/// final payload retirement is always after the declaring storage guard ends.
pub struct Scope<'a, O: Owner> {
    owner: &'a O,
    pub(in crate::native_integer_hash_map) table: Table,
    pinned: bool,
}
impl<'a, O: Owner> Scope<'a, O> {
    /// Captures the original table AFTER the caller has evaluated key.hashCode.
    pub fn new(owner: &'a O) -> Self {
        let (table, pinned) = owner.write(|map| match map {
            Some(map) => {
                map.queries += 1;
                (map.bins.original_clone(), true)
            }
            None => (Table::empty(), false),
        });
        Self {
            owner,
            table,
            pinned,
        }
    }
    pub(in crate::native_integer_hash_map) fn with_read<R>(
        &self,
        operation: impl FnOnce(&TableMap<O::Key, O::Value>) -> R,
    ) -> R {
        self.owner
            .read(|map| operation(map.expect("pinned original map")))
    }
    pub(in crate::native_integer_hash_map) fn with_write<R>(
        &self,
        operation: impl FnOnce(&mut TableMap<O::Key, O::Value>) -> R,
    ) -> R {
        self.owner.write(|map| {
            let map = map.expect("pinned original map");
            map.tree_dirty = true;
            operation(map)
        })
    }
    fn replace_table(&mut self, table: Table) {
        let old = std::mem::replace(&mut self.table, table);
        self.with_write(|map| {
            map.release_table(&old);
            drop(old);
        });
    }
    pub(in crate::native_integer_hash_map) fn prepare(&mut self, pre_resize: bool) -> Result<(), CallbackFailure> {
        if !self.pinned {
            self.table = self.owner.write(|map| {
                let map = map.expect("initialized original map");
                map.queries += 1;
                map.bins.original_clone()
            });
            self.pinned = true;
        }
        if self
            .with_read(|map| map.bins.is_empty() || (pre_resize && map.size > map.threshold as i32))
        {
            let table = self.resize()?;
            self.replace_table(table);
        }
        Ok(())
    }
    fn replacement_chain(
        &self,
        mut at: Option<usize>,
        tree: bool,
    ) -> Result<Option<usize>, CallbackFailure> {
        let mut head = None;
        let mut tail = None;
        let result = (|| {
            while let Some(index) = at {
                let (key, value, hash, next) = self.with_read(|map| {
                    let node = &map.entries[index];
                    (node.key.clone(), node.value.clone(), node.hash, node.next)
                });
                at = next;
                self.with_write(|map| map.entries.reserve_node())
                    .map_err(allocation)?;
                let value = self.owner.replacement_value(&key, &value, tree)?;
                let new = self.with_write(|map| {
                    let new = map.entries.push(Entry {
                        key: key.clone(),
                        value: value.clone(),
                        hash,
                        next: None,
                        prev: tail,
                        parent: None,
                        left: None,
                        right: None,
                        red: false,
                        tree,
                    });
                    if let Some(tail) = tail {
                        map.entries.set_next(tail, Some(new));
                    } else {
                        head = Some(new);
                        map.entries.retain(head);
                    }
                    new
                });
                tail = Some(new);
            }
            Ok(head)
        })();
        self.with_write(|map| map.entries.release(head));
        result
    }
    fn treeify_existing(&self, table: &Table, bin: usize) -> Result<(), CallbackFailure> {
        self.with_write(|_| {
            let mut entry = table[bin];
            entry.tree = true;
            table.set(bin, entry);
        });
        let mut at = self.with_read(|_| table[bin].first);
        let mut root = None;
        while let Some(index) = at {
            let key = self.with_write(|map| {
                at = map.entries[index].next;
                let node = &mut map.entries[index];
                node.left = None;
                node.right = None;
                node.parent = None;
                node.key.clone()
            });
            if let Some(mut parent) = root {
                loop {
                    let other = self.read(parent);
                    let hash = self.with_read(|map| map.entries[index].hash);
                    let direction = if hash < other.hash {
                        Ordering::Less
                    } else if hash > other.hash {
                        Ordering::Greater
                    } else if let Some(order) =
                        key.comparable(&other.key)?.filter(|order| *order != 0)
                    {
                        order.cmp(&0)
                    } else {
                        key.tie_break(&other.key)?
                    };
                    // Original reads p.left/p.right AFTER compareTo/tieBreakOrder.
                    let child = self.with_read(|map| {
                        if direction == Ordering::Less {
                            map.entries[parent].left
                        } else {
                            map.entries[parent].right
                        }
                    });
                    if let Some(child) = child {
                        parent = child;
                    } else {
                        self.with_write(|map| {
                            map.entries[index].parent = Some(parent);
                            if direction == Ordering::Less {
                                map.entries[parent].left = Some(index);
                            } else {
                                map.entries[parent].right = Some(index);
                            }
                        });
                        break;
                    }
                }
                root = Some(self.with_write(|map| {
                    map.balance_insertion(root.expect("original tree root"), index)
                }));
            } else {
                self.with_write(|map| map.entries[index].red = false);
                root = Some(index);
            }
        }
        if let Some(root) = root {
            self.with_write(|map| map.move_root_to_front_in(table, bin, root))
                .map_err(|failure| self.owner.tree_failure(failure.into()))?;
        }
        Ok(())
    }
    pub(in crate::native_integer_hash_map) fn resize(&self) -> Result<Table, CallbackFailure> {
        let resize = self
            .with_write(|map| map.begin_resize())
            .map_err(allocation)?;
        let Some(resize) = resize else {
            return Ok(self.with_read(|map| map.bins.original_clone()));
        };
        let resize = ResizeLoan {
            owner: self.owner,
            resize: Some(resize),
        };
        let data = resize.resize.as_ref().expect("original resize locals");
        for index in 0..data.old.len() {
            let split = self
                .with_write(|map| map.split_resize_bin(data, index))
                .map_err(|failure| self.owner.tree_failure(failure.into()))?;
            let Some(split) = split else { continue };
            for side in 0..2 {
                self.with_write(|map| {
                    if let Some(tail) = split.tails[side] {
                        map.entries.set_next(tail, None);
                    }
                });
                let destination = split.index + side * data.old_capacity;
                let Some(head) = split.heads[side] else {
                    continue;
                };
                if split.tree && split.counts[side] <= 6 {
                    let head = self.replacement_chain(Some(head), false)?;
                    self.with_write(|map| map.set_table_first(&data.new, destination, head));
                } else {
                    self.with_write(|map| {
                        map.set_table_first(&data.new, destination, Some(head));
                        if split.tree {
                            let mut bin = data.new[destination];
                            bin.tree = true;
                            data.new.set(destination, bin);
                        }
                    });
                    if split.tree && split.counts[1 - side] > 0 {
                        self.treeify_existing(&data.new, destination)?;
                    }
                }
            }
        }
        // Return THIS resize's original newTab, even if comparison reentered
        // and published a different map.table before this invocation completed.
        Ok(data.new.original_clone())
    }
    pub(in crate::native_integer_hash_map) fn treeify(&self, bin: usize) -> Result<(), CallbackFailure> {
        if self.table.len() < 64 {
            let table = self.resize()?;
            self.with_write(|map| {
                map.release_table(&table);
                drop(table);
            });
            return Ok(());
        }
        let first = self.with_read(|_| self.table[bin].first);
        let first = self.replacement_chain(first, true)?;
        self.with_write(|map| map.set_table_first(&self.table, bin, first));
        self.treeify_existing(&self.table, bin)
    }
    pub(in crate::native_integer_hash_map) fn allocate(
        &self,
        query: &impl Query<O::Key>,
        input: &O::Input,
        next: Option<usize>,
        tree: bool,
    ) -> Result<usize, CallbackFailure> {
        let key = Arc::new(query.stored());
        self.with_write(|map| map.entries.reserve_node())
            .map_err(allocation)?;
        let value = self.owner.new_value(&key, input, tree)?;
        Ok(self.with_write(|map| {
            map.entries.push(Entry {
                key: key.clone(),
                value: value.clone(),
                hash: query.spread_hash(),
                next,
                prev: None,
                parent: None,
                left: None,
                right: None,
                red: false,
                tree,
            })
        }))
    }
    pub(in crate::native_integer_hash_map) fn tree_put(
        &self,
        first: usize,
        query: &impl Query<O::Key>,
        input: &O::Input,
    ) -> Result<Option<usize>, CallbackFailure> {
        let root = self.root(first);
        let mut at = root;
        let mut searched = false;
        let hash = query.spread_hash();
        loop {
            let node = self.read(at);
            let direction = if hash < node.hash {
                Ordering::Less
            } else if hash > node.hash {
                Ordering::Greater
            } else if query.matches(&node.key)? {
                return Ok(Some(at));
            } else if let Some(order) = query.comparable(&node.key)?.filter(|order| *order != 0) {
                order.cmp(&0)
            } else {
                if !searched {
                    searched = true;
                    // putTreeVal reads the left child after equals/compare,
                    // and reads the right child only after left find returns.
                    let left = self.with_read(|map| map.entries[at].left);
                    if let Some(found) = self.tree_find(left, query)? {
                        return Ok(Some(found));
                    }
                    let right = self.with_read(|map| map.entries[at].right);
                    if let Some(found) = self.tree_find(right, query)? {
                        return Ok(Some(found));
                    }
                }
                query.tie_break(&node.key)?
            };
            let child = self.with_read(|map| {
                if direction != Ordering::Greater {
                    map.entries[at].left
                } else {
                    map.entries[at].right
                }
            });
            if let Some(child) = child {
                at = child;
                continue;
            }
            let next = self.next(at);
            let index = self.allocate(query, input, next, true)?;
            self.with_write(|map| {
                if direction != Ordering::Greater {
                    map.entries[at].left = Some(index);
                } else {
                    map.entries[at].right = Some(index);
                }
                map.entries.set_next(at, Some(index));
                map.entries[index].parent = Some(at);
                map.entries[index].prev = Some(at);
                if let Some(next) = next {
                    if !map.entries[next].tree {
                        return Err(TreeMutationError::ClassCast);
                    }
                    map.entries[next].prev = Some(index);
                }
                let root = map.balance_insertion(root, index);
                let bin = hash as usize & (self.table.len() - 1);
                map.move_root_to_front_in(&self.table, bin, root)
            })
            .map_err(|failure| self.owner.tree_failure(failure.into()))?;
            return Ok(None);
        }
    }
    // Original computeIfAbsent/merge locals. These methods differ from putVal:
    // they pre-grow and prepend a new plain node, but share tree and node steps.
    pub(in crate::native_integer_hash_map) fn computed_lookup(
        &self,
        query: &impl Query<O::Key>,
    ) -> Result<(Option<usize>, Option<usize>, Option<usize>, usize), CallbackFailure> {
        let first = self.first(query.spread_hash());
        let mut count = 0;
        let mut old = None;
        let mut tree = None;
        if let Some(first) = first {
            if self.read(first).tree {
                tree = Some(first);
                old = self.tree_find(Some(self.root(first)), query)?;
            } else {
                let mut at = Some(first);
                while let Some(index) = at {
                    let node = self.read(index);
                    if node.hash == query.spread_hash() && query.matches(&node.key)? {
                        old = Some(index);
                        break;
                    }
                    count += 1;
                    at = self.next(index);
                }
            }
        }
        Ok((first, tree, old, count))
    }
    pub(in crate::native_integer_hash_map) fn computed_insert(
        &self,
        query: &impl Query<O::Key>,
        input: &O::Input,
        first: Option<usize>,
        tree: Option<usize>,
        count: usize,
    ) -> Result<(), CallbackFailure> {
        if let Some(tree) = tree {
            let _existing = self.tree_put(tree, query, input)?;
        } else {
            let index = self.allocate(query, input, first, false)?;
            let bin = query.spread_hash() as usize & (self.table.len() - 1);
            self.with_write(|map| map.set_table_first(&self.table, bin, Some(index)));
            if count >= 7 {
                self.treeify(bin)?;
            }
        }
        Ok(())
    }
    /// HashMap.clear field commits. The subclass clears its own head/tail after
    /// this call; same-scope retirement remains outside all storage loans.
    pub fn clear(&self) {
        if !self.pinned {
            return;
        }
        self.with_write(|map| {
            self.owner.changed();
            map.mod_count = map.mod_count.wrapping_add(1);
            map.clear_membership();
        });
    }
    /// Original putVal, with the same table/node locals across key callbacks.
    /// On replacement the old value precedes afterNodeAccess; on insertion the
    /// modCount/size/resize commits precede afterNodeInsertion.
    pub fn put(
        &mut self,
        query: &impl Query<O::Key>,
        input: &O::Input,
        evict: bool,
    ) -> Result<Option<O::Output>, CallbackFailure> {
        self.prepare(false)?;
        let hash = query.spread_hash();
        let bin = hash as usize & (self.table.len() - 1);
        let first = self.first(hash);
        let mut found = None;
        if let Some(mut at) = first {
            let node = self.read(at);
            if node.hash == hash && query.matches(&node.key)? {
                found = Some(at);
            } else if node.tree {
                found = self.tree_put(at, query, input)?;
            } else {
                let mut count: i32 = 0;
                loop {
                    let next = self.next(at);
                    let Some(next) = next else {
                        let index = self.allocate(query, input, None, false)?;
                        self.with_write(|map| map.entries.set_next(at, Some(index)));
                        if count >= 7 {
                            self.treeify(bin)?;
                        }
                        break;
                    };
                    let node = self.read(next);
                    if node.hash == hash && query.matches(&node.key)? {
                        found = Some(next);
                        break;
                    }
                    at = next;
                    count = count.wrapping_add(1);
                }
            }
        } else {
            let index = self.allocate(query, input, None, false)?;
            self.with_write(|map| map.set_table_first(&self.table, bin, Some(index)));
        }
        if let Some(index) = found {
            let old = self.owner.replace(index, input);
            let stored = self.with_read(|map| map.entries[index].value.clone());
            self.owner.accessed(&stored);
            return Ok(Some(old));
        }
        let grow = self.with_write(|map| {
            self.owner.changed();
            map.mod_count = map.mod_count.wrapping_add(1);
            map.size = map.size.wrapping_add(1);
            map.size > map.threshold as i32
        });
        if grow {
            let table = self.resize()?;
            self.with_write(|map| {
                map.release_table(&table);
                drop(table);
            });
        }
        self.owner.inserted(evict)?;
        Ok(None)
    }
    /// Original removeNode then afterNodeRemoval and the node's current value.
    /// Internal tree failures keep their preceding link writes and do not reach
    /// the original modCount/size commits.
    pub fn remove(&self, query: &impl Query<O::Key>) -> Result<Option<O::Output>, CallbackFailure> {
        let hash = query.spread_hash();
        let Some(mut previous) = self.first(hash) else {
            return Ok(None);
        };
        let first = previous;
        let node = self.read(first);
        let mut found = None;
        if node.hash == hash && query.matches(&node.key)? {
            found = Some(first);
        } else if let Some(next) = self.next(first) {
            if node.tree {
                found = self.tree_find(Some(self.root(first)), query)?;
            } else {
                let mut at = next;
                loop {
                    let node = self.read(at);
                    if node.hash == hash && query.matches(&node.key)? {
                        found = Some(at);
                        break;
                    }
                    previous = at;
                    let Some(next) = self.next(at) else { break };
                    at = next;
                }
            }
        }
        let Some(index) = found else { return Ok(None) };
        let bin = hash as usize & (self.table.len() - 1);
        if self.read(index).tree {
            let action = self
                .with_write(|map| map.unlink_tree_node(&self.table, bin, index))
                .map_err(|failure| self.owner.tree_failure(failure.into()))?;
            match action {
                super::TreeRemoval::Empty => {}
                super::TreeRemoval::Untreeify(first) => {
                    let first = self.replacement_chain(Some(first), false)?;
                    self.with_write(|map| {
                        map.set_table_first(&self.table, bin, first);
                        let mut node = self.table[bin];
                        node.tree = false;
                        self.table.set(bin, node);
                    });
                }
                super::TreeRemoval::Balance(root) => {
                    self.with_write(|map| map.balance_removed_tree(&self.table, bin, index, root))
                        .map_err(|failure| self.owner.tree_failure(failure.into()))?;
                }
            }
        } else {
            self.with_write(|map| {
                let next = map.entries[index].next;
                if index == previous {
                    map.set_table_first(&self.table, bin, next);
                } else {
                    map.entries.set_next(previous, next);
                }
            });
        }
        let stored = self.with_write(|map| {
            self.owner.changed();
            map.mod_count = map.mod_count.wrapping_add(1);
            map.size = map.size.wrapping_sub(1);
            map.entries[index].value.clone()
        });
        self.owner.removed(&stored);
        Ok(Some(self.owner.value(&stored)))
    }
    pub(in crate::native_integer_hash_map) fn read(&self, index: usize) -> Read<O::Key> {
        self.with_read(|map| {
            let node = &map.entries[index];
            Read {
                hash: node.hash,
                key: node.key.clone(),
                tree: node.tree,
                left: node.left,
                right: node.right,
            }
        })
    }
    pub(in crate::native_integer_hash_map) fn next(&self, index: usize) -> Option<usize> {
        self.with_read(|map| map.entries[index].next)
    }
    pub(in crate::native_integer_hash_map) fn root(&self, mut index: usize) -> usize {
        self.with_read(|map| {
            while let Some(parent) = map.entries[index].parent {
                index = parent;
            }
            index
        })
    }
    pub(in crate::native_integer_hash_map) fn first(&self, hash: i32) -> Option<usize> {
        if self.table.is_empty() {
            None
        } else {
            self.with_read(|_| self.table[hash as usize & (self.table.len() - 1)].first)
        }
    }
    pub(in crate::native_integer_hash_map) fn tree_find(
        &self,
        mut at: Option<usize>,
        query: &impl Query<O::Key>,
    ) -> Result<Option<usize>, CallbackFailure> {
        let hash = query.spread_hash();
        while let Some(index) = at {
            let node = self.read(index); // BOTH children precede the original equals.
            if node.hash > hash {
                at = node.left;
            } else if node.hash < hash {
                at = node.right;
            } else if query.matches(&node.key)? {
                return Ok(Some(index));
            } else if node.left.is_none() {
                at = node.right;
            } else if node.right.is_none() {
                at = node.left;
            } else if let Some(direction) = query.comparable(&node.key)?.filter(|dir| *dir != 0) {
                at = if direction < 0 { node.left } else { node.right };
            } else {
                if let Some(found) = self.tree_find(node.right, query)? {
                    return Ok(Some(found));
                }
                at = node.left;
            }
        }
        Ok(None)
    }
    pub(in crate::native_integer_hash_map) fn find(
        &self,
        query: &impl Query<O::Key>,
    ) -> Result<Option<usize>, CallbackFailure> {
        let hash = query.spread_hash();
        let Some(first) = self.first(hash) else {
            return Ok(None);
        };
        let node = self.read(first);
        if node.hash == hash && query.matches(&node.key)? {
            return Ok(Some(first));
        }
        let Some(next) = self.next(first) else {
            return Ok(None);
        };
        if node.tree {
            return self.tree_find(Some(self.root(first)), query);
        }
        let mut at = Some(next);
        while let Some(index) = at {
            let node = self.read(index);
            if node.hash == hash && query.matches(&node.key)? {
                return Ok(Some(index));
            }
            at = self.next(index); // plain Node.next is read AFTER unsuccessful equals.
        }
        Ok(None)
    }
    /// Original getNode result, retained with the original table through the
    /// continuation (including LinkedHashMap's afterNodeAccess/value read).
    pub fn get<R>(
        &self,
        query: &impl Query<O::Key>,
        receive: impl FnOnce(Option<O::Value>) -> R,
    ) -> Result<R, CallbackFailure> {
        let value = self
            .find(query)?
            .map(|index| self.with_read(|map| map.entries[index].value.clone()));
        Ok(receive(value))
    }
}
impl<O: Owner> Drop for Scope<'_, O> {
    fn drop(&mut self) {
        if !self.pinned {
            return;
        }
        let table = std::mem::replace(&mut self.table, Table::empty());
        self.owner.write(|map| {
            let map = map.expect("pinned original map");
            map.release_table(&table);
            drop(table);
            map.queries -= 1;
        });
        loop {
            let retired = self.owner.write(|map| {
                let map = map.expect("pinned original map");
                map.refresh_tree_ownership();
                map.pop_retired()
            });
            match retired {
                Some(node) => drop(node),
                None => break,
            }
        }
    }
}

struct ResizeLoan<'a, O: Owner> {
    owner: &'a O,
    resize: Option<Resize>,
}
impl<O: Owner> Drop for ResizeLoan<'_, O> {
    fn drop(&mut self) {
        if let Some(resize) = self.resize.take() {
            self.owner.write(|map| {
                map.expect("same original resizing map")
                    .finish_resize(resize)
            });
        }
    }
}
