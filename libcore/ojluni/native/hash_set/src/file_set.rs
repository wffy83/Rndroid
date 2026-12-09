// Copyright (C) 1997, 2013, Oracle and/or its affiliates.
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Original HashSet<File>, not a Framework pathname set or copied hash table.
use native_file_path_client::FileReference;
use crate::native_core_oj::native_file_path_owner::FilePath;
use native_handler_runtime::CallbackFailure;
use crate::native_integer_hash_map::{HashMap, Key};
use std::{cmp::Ordering, sync::Arc};

#[derive(Clone)]
struct FileKey(Arc<FilePath>);
impl PartialEq for FileKey {
    fn eq(&self, other: &Self) -> bool { self.0.compare_to(&other.0) == Ordering::Equal }
}
impl Eq for FileKey {}
impl Key for FileKey {
    fn class_hash(&self) -> i32 { self.0.hash_code() }
    fn compare(&self, other: &Self) -> Ordering { self.0.compare_to(&other.0) }
    fn comparable_order(&self,other:&Self)->Option<Ordering>{Some(self.compare(other))}
}
/// Original independent HashSet allocation. Private PRESENT values are folded
/// to unit; keys retain the actual original File objects and class initialization
/// still constructs the one original PRESENT at its original constructor point.
pub struct FileSet { map: HashMap<FileKey, ()> }
impl FileSet {
    /// HashSet(int initialCapacity), not HashSet(Collection)'s adjusted capacity.
    /// The backing table is still allocated lazily by the original HashMap.put.
    pub fn with_capacity(capacity: usize) -> Self {
        let present = super::main_object::present_reference();
        // Unit values have no callbacks, allocation or object retirement.
        let set = Self { map: unsafe { HashMap::with_capacity(capacity) } };
        drop(present);
        set
    }
    /// Original add: File.hashCode/equals and same map.put(key, PRESENT).
    /// # Safety
    /// Canonical same-process Core File reference retained through adoption.
    pub unsafe fn add(&mut self, file: &FileReference) -> Result<bool, CallbackFailure> {
        let key = FileKey(crate::native_core_oj::native_file_sdk_owner::original_file(file)?);
        self.map.put(key, ())
            .map(|previous| previous.is_none())

    }
    /// Original contains probes the same original map using the supplied File.
    /// # Safety
    /// Canonical same-process Core File reference retained through adoption.
    pub unsafe fn contains(&self, file: &FileReference) -> Result<bool, CallbackFailure> {
        let key = FileKey(crate::native_core_oj::native_file_sdk_owner::original_file(file)?);
        Ok(self.map.get_key(&key).is_some())
    }
}
