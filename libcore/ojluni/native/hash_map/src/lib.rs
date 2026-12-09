// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original HashMap<Integer/String, V> representation selected by platform color
//! consumers. Each original map still owns its own table/nodes. Only observable
//! iteration and replacement order are exposed, not the full collection surface.
//! Integer spread hashes are distinct. String compares its actual UTF-16 code
//! units in equal-hash tree bins; neither selected class needs VM identity ties.

#[cfg(not(native_framework_libcore))]
extern crate self as native_integer_hash_map;

use std::collections::TryReserveError;
use std::{cell::UnsafeCell, cmp::Ordering, ops::{Index, IndexMut}, sync::Arc};

/// Statically bound immutable Native key projection. These operations do not
/// call application code or throw Android failures. Actual virtual keys use the
/// inherited operation body's fallible query and subclass hooks.
pub trait Key: Eq {
    /// Original class hash before HashMap's high-bit spread.
    fn class_hash(&self) -> i32;
    /// Original Comparable order, or the declared non-Comparable class's identity tieBreakOrder.
    fn compare(&self, other: &Self) -> Ordering;
    /// Positive original Comparable order, or a known non-Comparable declaration.
    fn comparable_order(&self,other:&Self)->Option<Ordering>;
}
impl Key for i32 {
    fn class_hash(&self) -> i32 { *self }
    fn compare(&self, other: &Self) -> Ordering { self.cmp(other) }
    fn comparable_order(&self,other:&Self)->Option<Ordering>{Some(self.compare(other))}
}
impl Key for str {
    fn class_hash(&self) -> i32 {
        self.encode_utf16().fold(0i32, |hash, value| hash.wrapping_mul(31).wrapping_add(i32::from(value)))
    }
    fn compare(&self, other: &Self) -> Ordering { self.encode_utf16().cmp(other.encode_utf16()) }
    fn comparable_order(&self,other:&Self)->Option<Ordering>{Some(self.compare(other))}
}
impl Key for String {
    fn class_hash(&self) -> i32 { self.as_str().class_hash() }
    fn compare(&self, other: &Self) -> Ordering { self.as_str().compare(other.as_str()) }
    fn comparable_order(&self,other:&Self)->Option<Ordering>{Some(self.compare(other))}
}

struct Entry<K, V> {
    key: Arc<K>, value: V, hash: i32,
    next: Option<usize>, prev: Option<usize>,
    parent: Option<usize>, left: Option<usize>, right: Option<usize>, red: bool, tree: bool,
}
#[derive(Clone, Copy)]
struct Bin{first:Option<usize>,tree:bool,tree_next:u32}
impl Default for Bin{fn default()->Self{Self{first:None,tree:false,tree_next:u32::MAX}}}

// A slot plus its immutable key loan are the original Native Node storage,
// not a key/object identity or another lookup index. The loan makes the SAME
// key stable across Vec growth without cloning a String on every traversal. Only
// table slots, Node.next and the selected iterator's next/current own nodes.
// Current tree-field reachability has a finite same-owner membership root;
// short query scopes also freeze captured old graphs until their final read.
struct Slot<K,V>{node:Option<Entry<K,V>>,roots:usize,queued:bool,link:Option<usize>,
    // Intrusive, allocation-free ownership work for this map's actual tree bins.
    visited:bool,work_next:Option<usize>,member_next:Option<usize>,
}
struct Nodes<K,V> { slots: Vec<Slot<K,V>>, free: Option<usize>, retired: Option<usize> }
impl<K,V> Nodes<K,V> {
    fn new()->Self{Self{slots:Vec::new(),free:None,retired:None}}
    fn reserve_node(&mut self)->Result<(),TryReserveError>{
        if self.free.is_none(){self.slots.try_reserve(1)?;}Ok(())
    }
    fn push(&mut self,node:Entry<K,V>)->usize{
        let next=node.next;
        let index=if let Some(index)=self.free{
            self.free=self.slots[index].link;
            self.slots[index]=Slot{node:Some(node),roots:0,queued:false,link:None,visited:false,work_next:None,member_next:None};index
        }else{let index=self.slots.len();self.slots.push(Slot{node:Some(node),roots:0,queued:false,link:None,visited:false,work_next:None,member_next:None});index};
        self.retain(next);self.enqueue(index);index
    }
    fn enqueue(&mut self,index:usize){
        if !self.slots[index].queued{
            self.slots[index].queued=true;self.slots[index].link=self.retired;self.retired=Some(index);
        }
    }
    fn retain(&mut self,index:Option<usize>){if let Some(index)=index{self.slots[index].roots+=1;}}
    fn release(&mut self,index:Option<usize>){if let Some(index)=index{
        self.slots[index].roots-=1;if self.slots[index].roots==0{self.enqueue(index);}
    }}
    fn set_next(&mut self,index:usize,next:Option<usize>){
        let old=self[index].next;if old==next{return;}
        self.retain(next);self[index].next=next;self.release(old);
    }
    fn pop_retired(&mut self)->Option<(usize,Entry<K,V>)>{
        while let Some(index)=self.retired{
            self.retired=self.slots[index].link;self.slots[index].queued=false;self.slots[index].link=None;
            if self.slots[index].roots!=0{continue;}
            let node=self.slots[index].node.take().expect("occupied retirement slot");
            self.slots[index].link=self.free;self.free=Some(index);self.release(node.next);return Some((index,node));
        }None
    }
}
impl<K,V> Index<usize> for Nodes<K,V>{type Output=Entry<K,V>;
    fn index(&self,index:usize)->&Self::Output{self.slots[index].node.as_ref().expect("rooted original node")}}
impl<K,V> IndexMut<usize> for Nodes<K,V>{
    fn index_mut(&mut self,index:usize)->&mut Self::Output{self.slots[index].node.as_mut().expect("rooted original node")}}

// An original Node[] alias is allocation-free. All accesses, including alias
// destruction, are serialized by &mut HashMap or the declaring Object mutex.
// No borrowed entry/table data crosses a virtual call.
struct Table(Option<Arc<Vec<UnsafeCell<Bin>>>>);
// Only the original table's individual cells are interior-mutable. Its vector
// header is immutable after publication; cell access stays under the SAME
// declaring Object mutex (or a non-escaping Rust HashMap borrow).
unsafe impl Send for Table{}
unsafe impl Sync for Table{}
impl Table{
    fn empty()->Self{Self(None)}
    fn new(bins:Vec<UnsafeCell<Bin>>)->Self{Self(Some(Arc::new(bins)))}
    fn len(&self)->usize{self.0.as_ref().map_or(0,|table|table.len())}
    fn is_empty(&self)->bool{self.len()==0}
    fn original_clone(&self)->Self{Self(self.0.clone())}
    fn same_array(&self,other:&Self)->bool{match(&self.0,&other.0){
        (Some(first),Some(second))=>Arc::ptr_eq(first,second),_=>false,
    }}
    fn last_alias(&self)->bool{self.0.as_ref().map_or(false,|table|Arc::strong_count(table)==1)}
    fn set(&self,index:usize,value:Bin){unsafe{*self.0.as_ref().expect("present original table")[index].get()=value;}}
}
impl Index<usize> for Table{type Output=Bin;fn index(&self,index:usize)->&Bin{
    unsafe{&*self.0.as_ref().expect("present original table")[index].get()}
}}

#[derive(Debug)]
enum TreeMutationError{NullRoot,ClassCast}
enum TreeRemoval { Empty, Untreeify(usize), Balance(usize) }

// Original resize locals, retained across the declaring key's virtual comparison.
// They own only same-array aliases and primitive cursors, never another table.
struct Resize { old:Table, new:Table, old_capacity:usize }
struct SplitBin { index:usize, heads:[Option<usize>;2], tails:[Option<usize>;2], counts:[usize;2], tree:bool }

/// Original inherited fields, not another map or key index.
/// bins / member / actual Node[] cells / growth, clear, or final owner.
/// entries / member / actual Nodes and immutable key loans / final primitive root.
/// captured Table aliases / call loan / same cells across callbacks / operation RETURN.
/// Live cursors own only next/current Node roots; final payload drops are unlocked.
#[doc(hidden)]
pub struct TableMap<K, V> {
    bins: Table, entries: Nodes<K,V>, threshold: usize, size: i32, queries:usize, mod_count:u32,
    // Native ownership metadata of current live TreeNode bins only. It is not
    // another key index or a business-object graph/collector. Multiple current
    // bins may reach the SAME failed/reentrant tree graph; members form a union.
    tree_bins:u32,tree_members:Option<usize>,tree_dirty:bool,
}
/// Existing selected Integer-key owner, preserving its source API.
pub type IntegerMap<V> = HashMap<i32, V>;
/// The same original owner for AppSearch's actual String-key maps.
pub type StringMap<V> = HashMap<String, V>;
// Original HashMap.hash, shared by the generic key path and the reached API
// boundary after its actual allocating class has evaluated hashCode.
fn spread_hash(class_hash: i32) -> i32 {
    let code = class_hash as u32;
    (code ^ (code >> 16)) as i32
}
impl<K, V> TableMap<K, V> {
    /// Original default constructor, allocating its table lazily.
    pub fn new() -> Self {
        Self { bins: Table::empty(), entries: Nodes::new(), threshold: 0, size:0, queries:0,mod_count:0,tree_bins:u32::MAX,tree_members:None,tree_dirty:false }
    }
    /// Original initial-capacity constructor, before its first table allocation.
    pub fn with_capacity(capacity: usize) -> Self {
        Self { bins: Table::empty(), entries: Nodes::new(),
            threshold: capacity.clamp(1, 1 << 30).next_power_of_two(),size:0,queries:0,mod_count:0,tree_bins:u32::MAX,tree_members:None,tree_dirty:false }
    }
    /// Number of actual distinct keys.
    pub fn len(&self) -> usize { self.size as u32 as usize }
    /// Whether there are no actual keys.
    pub fn is_empty(&self) -> bool { self.size == 0 }
    // Original removeNode first tests the actual table and selected bucket.
    // A vacant bucket needs no key equality or Animator production facility.

    /// Current original modCount, for the original subclass iterator.
    pub fn modification_count(&self)->u32{self.mod_count}
    /// Original subclass afterNodeAccess modification, without allocating state.
    pub fn modified(&mut self){self.mod_count=self.mod_count.wrapping_add(1);}
    /// Same pinned inherited node's field; only subclass storage wiring borrows it.
    pub fn entry_value(&self,index:usize)->&V{&self.entries[index].value}
    fn remove_bucket_present(&self,hash:i32)->bool{
        !self.bins.is_empty()&&self.bins[hash as usize&(self.bins.len()-1)].first.is_some()
    }
    fn clear_membership(&mut self){
        if self.size>0{self.size=0;
            for bin in 0..self.bins.len(){self.set_first(bin,None);self.set_tree(bin,false);}
        }
    }
    fn set_first(&mut self,bin:usize,first:Option<usize>){
        let table=self.bins.original_clone();self.set_table_first(&table,bin,first);
    }
    fn set_table_first(&mut self,table:&Table,bin:usize,first:Option<usize>){
        let mut value=table[bin];let tree=first.map_or(false,|index|self.entries[index].tree);
        if table.same_array(&self.bins){
            self.tree_dirty=true;
            if tree&&!value.tree{value.tree_next=self.tree_bins;self.tree_bins=bin as u32;}
            else if !tree&&value.tree{
                if self.tree_bins==bin as u32{self.tree_bins=value.tree_next;}
                else{let mut previous=self.tree_bins;while previous!=u32::MAX{
                    let mut cell=table[previous as usize];
                    if cell.tree_next==bin as u32{cell.tree_next=value.tree_next;table.set(previous as usize,cell);break;}
                    previous=cell.tree_next;
                }}value.tree_next=u32::MAX;
            }
        }
        value.tree=tree;
        if value.first==first{table.set(bin,value);return;}
        self.entries.retain(first);let old=value.first;value.first=first;table.set(bin,value);self.entries.release(old);
    }
    fn refresh_tree_ownership(&mut self){
        if self.queries!=0||!self.tree_dirty{return;}
        self.tree_dirty=false;
        // Retiring the old membership never destroys a payload here. Rebuild
        // the exact CURRENT tree-field union before any zero-root slot is taken.
        let mut old=self.tree_members.take();
        while let Some(index)=old{
            old=self.entries.slots[index].member_next.take();self.entries.release(Some(index));
        }
        let mut work=None;let mut bin=self.tree_bins;
        while bin!=u32::MAX{
            let value=self.bins[bin as usize];bin=value.tree_next;
            if let Some(first)=value.first{if self.entries[first].tree{self.tree_work_push(first,&mut work);}}
        }
        while let Some(index)=work{
            work=self.entries.slots[index].work_next.take();
            self.entries.slots[index].member_next=self.tree_members;self.tree_members=Some(index);
            self.entries.retain(Some(index));
            let node=&self.entries[index];
            let links=if node.tree{[node.parent,node.left,node.right,node.prev,node.next]}
                else{[None,None,None,None,node.next]};
            for next in links.into_iter().flatten(){self.tree_work_push(next,&mut work);}
        }
        let mut at=self.tree_members;while let Some(index)=at{
            self.entries.slots[index].visited=false;at=self.entries.slots[index].member_next;
        }
    }
    fn tree_work_push(&mut self,index:usize,work:&mut Option<usize>){
        if !self.entries.slots[index].visited{
            self.entries.slots[index].visited=true;self.entries.slots[index].work_next= *work;*work=Some(index);
        }
    }
    fn set_tree(&self,bin:usize,tree:bool){let mut value=self.bins[bin];value.tree=tree;self.bins.set(bin,value);}
    fn release_table(&mut self,table:&Table){
        if table.last_alias(){for bin in 0..table.len(){self.set_table_first(table,bin,None);}}
    }
    fn pop_retired(&mut self)->Option<Entry<K,V>>{
        if self.queries!=0{None}else{self.entries.pop_retired().map(|(_,node)|node)}
    }

}
impl<K, V> TableMap<K, V> {
    fn begin_resize(&mut self) -> Result<Option<Resize>, TryReserveError> {
        let capacity=self.bins.len();
        if capacity>=1<<30{self.threshold=i32::MAX as usize;return Ok(None);}
        let new_capacity=if capacity==0{if self.threshold==0{16}else{self.threshold}}else{capacity*2};
        self.threshold=if capacity>=16&&new_capacity<1<<30{
            (self.threshold as i32).wrapping_shl(1) as u32 as usize}
            else if new_capacity<1<<30{new_capacity*3/4}else{i32::MAX as usize};
        let mut bins=Vec::new();bins.try_reserve_exact(new_capacity)?;bins.resize_with(new_capacity,||UnsafeCell::new(Bin::default()));
        let old=std::mem::replace(&mut self.bins,Table::new(bins));
        self.tree_bins=u32::MAX;
        self.tree_dirty=true;
        Ok(Some(Resize{old,new:self.bins.original_clone(),old_capacity:capacity}))
    }
    fn split_resize_bin(&mut self,resize:&Resize,bin_index:usize)->Result<Option<SplitBin>,TreeMutationError>{
        let bin=resize.old[bin_index];let Some(first)=bin.first else{return Ok(None)};
        self.set_table_first(&resize.old,bin_index,None);
        if self.entries[first].next.is_none(){
            let destination=self.entries[first].hash as usize&(resize.new.len()-1);
            self.set_table_first(&resize.new,destination,Some(first));return Ok(None);
        }
        let mut tails:[Option<usize>;2]=[None,None];let mut counts=[0,0];let mut heads=[None,None];
        let mut entry=Some(first);
        while let Some(index)=entry{
            entry=self.entries[index].next;
            if bin.tree{
                if entry.is_some_and(|next|!self.entries[next].tree){return Err(TreeMutationError::ClassCast);}
                // Original split's next cast precedes clearing next and prev/link writes.
                self.entries.set_next(index,None);
            }
            let side=usize::from(self.entries[index].hash as usize&resize.old_capacity!=0);
            if bin.tree{self.entries[index].prev=tails[side];}
            if let Some(tail)=tails[side]{self.entries.set_next(tail,Some(index));}else{heads[side]=Some(index);}
            tails[side]=Some(index);counts[side]+=1;
        }
        Ok(Some(SplitBin{index:bin_index,heads,tails,counts,tree:bin.tree}))
    }
    fn finish_resize(&mut self,resize:Resize){
        self.release_table(&resize.old);self.release_table(&resize.new);
        drop(resize);
    }
    fn move_root_to_front_in(&mut self,table:&Table,_bin:usize,root:usize)->Result<(),TreeMutationError>{
        // The original static helper indexes by ROOT.hash, even after reentry
        // left that root reachable from a different captured bin.
        let bin=self.entries[root].hash as usize&(table.len()-1);
        let first=table[bin].first;
        if first.map_or(false,|first|!self.entries[first].tree){return Err(TreeMutationError::ClassCast);}
        if first==Some(root){return Ok(());}
        self.set_table_first(table,bin,Some(root));
        let previous=self.entries[root].prev;let next=self.entries[root].next;
        if let Some(next)=next{
            if !self.entries[next].tree{return Err(TreeMutationError::ClassCast);}
            self.entries[next].prev=previous;
        }
        if let Some(previous)=previous{self.entries.set_next(previous,next);}
        if let Some(first)=first{self.entries[first].prev=Some(root);}
        self.entries.set_next(root,first);self.entries[root].prev=None;Ok(())
    }
    fn rotate_left(&mut self, mut root: usize, parent: usize) -> usize {
        if let Some(right) = self.entries[parent].right {
            let middle = self.entries[right].left;
            self.entries[parent].right = middle;
            if let Some(middle) = middle { self.entries[middle].parent = Some(parent); }
            let previous = self.entries[parent].parent;
            self.entries[right].parent = previous;
            if let Some(previous) = previous {
                if self.entries[previous].left == Some(parent) { self.entries[previous].left = Some(right); }
                else { self.entries[previous].right = Some(right); }
            } else { root = right; self.entries[right].red = false; }
            self.entries[right].left = Some(parent);
            self.entries[parent].parent = Some(right);
        }
        root
    }
    fn unlink_tree_node(&mut self,table:&Table,bin:usize,node:usize)->Result<TreeRemoval,TreeMutationError>{
        let mut first=table[bin].first;
        if first.map_or(false,|first|!self.entries[first].tree){return Err(TreeMutationError::ClassCast);}
        let root=first;let successor=self.entries[node].next;
        if successor.map_or(false,|next|!self.entries[next].tree){return Err(TreeMutationError::ClassCast);}
        let predecessor=self.entries[node].prev;
        if let Some(predecessor)=predecessor{self.entries.set_next(predecessor,successor);}
        else{self.set_table_first(table,bin,successor);first=successor;}
        if let Some(successor)=successor{self.entries[successor].prev=predecessor;}
        let Some(first)=first else{return Ok(TreeRemoval::Empty);};
        // Original removeTreeNode dereferences its captured root AFTER those
        // link writes. A reentrant clear may leave root null but resurrect succ;
        // preserve that prefix and original NPE before modCount/size commit.
        let Some(mut root)=root else{return Err(TreeMutationError::NullRoot);};
        while let Some(parent)=self.entries[root].parent{root=parent;}
        let too_small=self.entries[root].right.is_none()||self.entries[root].left.is_none()
            ||self.entries[root].left.and_then(|left|self.entries[left].left).is_none();
        if too_small{
            return Ok(TreeRemoval::Untreeify(first));
        }
        Ok(TreeRemoval::Balance(root))
    }
    fn balance_removed_tree(&mut self,table:&Table,bin:usize,node:usize,mut root:usize)
        ->Result<(),TreeMutationError>{
        let left = self.entries[node].left;
        let right = self.entries[node].right;
        let replacement = if let (Some(left), Some(right)) = (left, right) {
            let mut successor = right;
            while let Some(left) = self.entries[successor].left { successor = left; }
            let color = self.entries[successor].red;
            self.entries[successor].red = self.entries[node].red;
            self.entries[node].red = color;
            let successor_right = self.entries[successor].right;
            let parent = self.entries[node].parent;
            if successor == right {
                self.entries[node].parent = Some(successor);
                self.entries[successor].right = Some(node);
            } else {
                let successor_parent = self.entries[successor].parent;
                self.entries[node].parent = successor_parent;
                if let Some(successor_parent) = successor_parent {
                    if self.entries[successor_parent].left == Some(successor) { self.entries[successor_parent].left = Some(node); }
                    else { self.entries[successor_parent].right = Some(node); }
                }
                self.entries[successor].right = Some(right);
                self.entries[right].parent = Some(successor);
            }
            self.entries[node].left = None;
            self.entries[node].right = successor_right;
            if let Some(successor_right) = successor_right { self.entries[successor_right].parent = Some(node); }
            self.entries[successor].left = Some(left);
            self.entries[left].parent = Some(successor);
            self.entries[successor].parent = parent;
            if let Some(parent) = parent {
                if self.entries[parent].left == Some(node) { self.entries[parent].left = Some(successor); }
                else { self.entries[parent].right = Some(successor); }
            } else { root = successor; }
            successor_right.unwrap_or(node)
        } else { left.or(right).unwrap_or(node) };
        if replacement != node {
            let parent = self.entries[node].parent;
            self.entries[replacement].parent = parent;
            if let Some(parent) = parent {
                if self.entries[parent].left == Some(node) { self.entries[parent].left = Some(replacement); }
                else { self.entries[parent].right = Some(replacement); }
            } else { root = replacement; self.entries[replacement].red = false; }
            self.entries[node].left = None;
            self.entries[node].right = None;
            self.entries[node].parent = None;
        }
        let balanced = if self.entries[node].red { root } else { self.balance_deletion(root, replacement) };
        if replacement == node {
            let parent = self.entries[node].parent.take();
            if let Some(parent) = parent {
                if self.entries[parent].left == Some(node) { self.entries[parent].left = None; }
                else if self.entries[parent].right == Some(node) { self.entries[parent].right = None; }
            }
        }
        self.move_root_to_front_in(table,bin,balanced)
    }
    fn balance_deletion(&mut self, mut root: usize, mut node: usize) -> usize {
        loop {
            if node == root { return root; }
            let Some(mut parent) = self.entries[node].parent else { self.entries[node].red = false; return node; };
            if self.entries[node].red { self.entries[node].red = false; return root; }
            if self.entries[parent].left == Some(node) {
                let mut sibling = self.entries[parent].right;
                if let Some(index) = sibling.filter(|index| self.entries[*index].red) {
                    self.entries[index].red = false;
                    self.entries[parent].red = true;
                    root = self.rotate_left(root, parent);
                    parent = self.entries[node].parent.expect("same deletion parent");
                    sibling = self.entries[parent].right;
                }
                let Some(mut sibling) = sibling else { node = parent; continue; };
                let left = self.entries[sibling].left;
                let right = self.entries[sibling].right;
                if !right.map_or(false, |index| self.entries[index].red) && !left.map_or(false, |index| self.entries[index].red) {
                    self.entries[sibling].red = true;
                    node = parent;
                } else {
                    if !right.map_or(false, |index| self.entries[index].red) {
                        if let Some(left) = left { self.entries[left].red = false; }
                        self.entries[sibling].red = true;
                        root = self.rotate_right(root, sibling);
                        parent = self.entries[node].parent.expect("same deletion parent");
                        sibling = self.entries[parent].right.expect("rotated deletion sibling");
                    }
                    self.entries[sibling].red = self.entries[parent].red;
                    if let Some(right) = self.entries[sibling].right { self.entries[right].red = false; }
                    self.entries[parent].red = false;
                    root = self.rotate_left(root, parent);
                    node = root;
                }
            } else {
                let mut sibling = self.entries[parent].left;
                if let Some(index) = sibling.filter(|index| self.entries[*index].red) {
                    self.entries[index].red = false;
                    self.entries[parent].red = true;
                    root = self.rotate_right(root, parent);
                    parent = self.entries[node].parent.expect("same deletion parent");
                    sibling = self.entries[parent].left;
                }
                let Some(mut sibling) = sibling else { node = parent; continue; };
                let left = self.entries[sibling].left;
                let right = self.entries[sibling].right;
                if !left.map_or(false, |index| self.entries[index].red) && !right.map_or(false, |index| self.entries[index].red) {
                    self.entries[sibling].red = true;
                    node = parent;
                } else {
                    if !left.map_or(false, |index| self.entries[index].red) {
                        if let Some(right) = right { self.entries[right].red = false; }
                        self.entries[sibling].red = true;
                        root = self.rotate_left(root, sibling);
                        parent = self.entries[node].parent.expect("same deletion parent");
                        sibling = self.entries[parent].left.expect("rotated deletion sibling");
                    }
                    self.entries[sibling].red = self.entries[parent].red;
                    if let Some(left) = self.entries[sibling].left { self.entries[left].red = false; }
                    self.entries[parent].red = false;
                    root = self.rotate_right(root, parent);
                    node = root;
                }
            }
        }
    }
    fn rotate_right(&mut self, mut root: usize, parent: usize) -> usize {
        if let Some(left) = self.entries[parent].left {
            let middle = self.entries[left].right;
            self.entries[parent].left = middle;
            if let Some(middle) = middle { self.entries[middle].parent = Some(parent); }
            let previous = self.entries[parent].parent;
            self.entries[left].parent = previous;
            if let Some(previous) = previous {
                if self.entries[previous].right == Some(parent) { self.entries[previous].right = Some(left); }
                else { self.entries[previous].left = Some(left); }
            } else { root = left; self.entries[left].red = false; }
            self.entries[left].right = Some(parent);
            self.entries[parent].parent = Some(left);
        }
        root
    }
    fn balance_insertion(&mut self, mut root: usize, mut node: usize) -> usize {
        self.entries[node].red = true;
        loop {
            let Some(mut parent) = self.entries[node].parent else {
                self.entries[node].red = false; return node;
            };
            let Some(mut grandparent) = self.entries[parent].parent else { return root; };
            if !self.entries[parent].red { return root; }
            if self.entries[grandparent].left == Some(parent) {
                if let Some(uncle) = self.entries[grandparent].right.filter(|i| self.entries[*i].red) {
                    self.entries[uncle].red = false; self.entries[parent].red = false;
                    self.entries[grandparent].red = true; node = grandparent;
                } else {
                    if self.entries[parent].right == Some(node) {
                        node = parent; root = self.rotate_left(root, node);
                        parent = self.entries[node].parent.expect("rotation parent");
                        grandparent = self.entries[parent].parent.expect("rotation grandparent");
                    }
                    self.entries[parent].red = false; self.entries[grandparent].red = true;
                    root = self.rotate_right(root, grandparent);
                }
            } else if let Some(uncle) = self.entries[grandparent].left.filter(|i| self.entries[*i].red) {
                self.entries[uncle].red = false; self.entries[parent].red = false;
                self.entries[grandparent].red = true; node = grandparent;
            } else {
                if self.entries[parent].left == Some(node) {
                    node = parent; root = self.rotate_right(root, node);
                    parent = self.entries[node].parent.expect("rotation parent");
                    grandparent = self.entries[parent].parent.expect("rotation grandparent");
                }
                self.entries[parent].red = false; self.entries[grandparent].red = true;
                root = self.rotate_left(root, grandparent);
            }
        }
    }
}

impl<K, V> Default for TableMap<K, V> { fn default() -> Self { Self::new() } }

/// Original public HashMap constructor API; state/algorithm stays in the same CoreOj owner.
pub mod sdk_owner;
/// Finite platform ComponentName/Integer object-key maps, instantiated only in CoreOj.
pub mod component_keys;
pub mod string_int;
mod linked_string_map;
/// Original selected insertion-order map used by AccountManagerService's account cache.
pub use linked_string_map::LinkedStringMap;

/// Original live key cursor over the same actual HashMap nodes.
pub mod cursor;
mod map;
pub use map::{Entries, HashMap};
// This module exposes only original HashMap subclass node hooks to Core's
// LinkedHashMap owner. It is not an object-family or operation dispatch API.
#[doc(hidden)]
pub mod inherited;
