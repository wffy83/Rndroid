// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! This Map's live MapCollections adapter. Roles are its two field offsets,
//! not a type registry. A typed view binds only operations it actually uses.
use super::{
    element::{Element, Result},
    operations,
    raw_map::RawMap,
    storage::lock,
};
use native_array_map_data_abi::{EqualsPlan, HashPlan, TextPlan};
use crate::native_map_collections::{self as collections, Cursor, MapAccess, Owner};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
pub(super) enum Role {
    Key,
    Value,
}
#[derive(Clone)]
pub(super) struct Member {
    pub value: Element,
    pub role: Role,
}

#[derive(Default)]
struct Capabilities {
    value_equals: Option<EqualsPlan>,
    value_hash: Option<HashPlan>,
    key_text: Option<TextPlan>,
    value_text: Option<TextPlan>,
}

/// map / external hold / same physical Map across live view and callbacks / last view.
/// collections / member / original three cached view identities / adapter end.
/// capabilities / immutable declarations / only operations requested by typed methods / adapter end.
///
/// The Map keeps only a Weak adapter. Escaping views own this adapter and Map;
/// no inward strong cycle or per-entry allocation is introduced.
pub(super) struct ViewOwner {
    map: Arc<RawMap>,
    collections: collections::MapCollections<Self>,
    capabilities: Mutex<Capabilities>,
}
impl ViewOwner {
    pub fn for_map(map: &Arc<RawMap>) -> Arc<Self> {
        let mut cache = lock(&map.collections);
        if let Some(owner) = cache.upgrade() {
            return owner;
        }
        let owner = Arc::new_cyclic(|weak| Self {
            map: map.clone(),
            collections: collections::MapCollections::new(weak.clone()),
            capabilities: Mutex::new(Capabilities::default()),
        });
        *cache = Arc::downgrade(&owner);
        owner
    }
    // Setters receive only canonical same-K/V declarations from the typed
    // method. Each operation is read after its short guard, before callbacks.
    pub fn compare(&self, operation: EqualsPlan) {
        lock(&self.capabilities).value_equals = Some(operation);
    }
    pub fn hash(&self, operation: HashPlan) {
        lock(&self.capabilities).value_hash = Some(operation);
    }
    pub fn text(&self, key: TextPlan, value: TextPlan) {
        let mut caps = lock(&self.capabilities);
        caps.key_text = Some(key);
        caps.value_text = Some(value);
    }
    pub fn key_set(&self) -> Result<collections::KeySet<Self>> {
        self.collections.key_set()
    }
    pub fn values(&self) -> Result<collections::ValuesCollection<Self>> {
        self.collections.values()
    }
    pub fn entry_set(&self) -> Result<collections::EntrySet<Self>> {
        self.collections.entry_set()
    }
}
fn data(member: Option<&Member>) -> Option<&Element> {
    member.map(|member| &member.value)
}
fn wrap(member: Option<Element>, role: Role) -> Option<Member> {
    member.map(|value| Member { value, role })
}

impl Owner<Member> for ViewOwner {
    fn col_get_size(&self) -> i32 {
        self.map.size()
    }
    fn col_get_entry(&self, index: i32, offset: i32) -> Result<Option<Member>> {
        match offset {
            0 => Ok(wrap(self.map.key_at(index)?, Role::Key)),
            1 => Ok(wrap(self.map.value_at(index)?, Role::Value)),
            _ => unreachable!("MapCollections has only original key/value offsets"),
        }
    }
    fn col_index_of_key(&self, key: Option<&Member>) -> Result<i32> {
        self.map.index_of_key(data(key))
    }
    fn col_index_of_value(&self, value: Option<&Member>) -> Result<i32> {
        let operation = lock(&self.capabilities)
            .value_equals
            .expect("typed value comparison bound before use");
        self.map.index_of_value(data(value), operation)
    }
    fn col_get_map(&self) -> Result<&dyn MapAccess<Member>> {
        Ok(self)
    }
    fn col_put(&self, key: Option<Member>, value: Option<Member>) -> Result<()> {
        drop(
            self.map
                .put(key.map(|key| key.value), value.map(|value| value.value))?,
        );
        Ok(())
    }
    fn col_set_value(&self, index: i32, value: Option<Member>) -> Result<Option<Member>> {
        Ok(wrap(
            self.map
                .set_value_at(index, value.map(|value| value.value))?,
            Role::Value,
        ))
    }
    fn col_remove_at(&self, index: i32) -> Result<()> {
        drop(self.map.remove_at(index)?);
        Ok(())
    }
    fn col_clear(&self) -> Result<()> {
        self.map.clear()
    }
    fn object_equals(&self, left: &Member, right: Option<&Member>) -> Result<bool> {
        let comparison = match left.role {
            Role::Key => None,
            Role::Value => Some(
                lock(&self.capabilities)
                    .value_equals
                    .expect("typed comparison bound before use"),
            ),
        };
        let compare = |right: Option<&native_array_map_data_abi::Borrowed<'_>>| {
            left.value.borrow(|left| match comparison {
                Some(plan) => operations::equal_borrowed(plan, left, right, true),
                None => operations::key_equal_borrowed(self.map.key_plan, left, right, true),
            })
        };
        match right {
            Some(right) => right.value.borrow(|right| compare(Some(right))),
            None => compare(None),
        }
    }
    fn object_hash(&self, value: &Member) -> Result<i32> {
        match value.role {
            Role::Key => operations::key_hash(self.map.key_plan, &value.value),
            Role::Value => {
                let plan = lock(&self.capabilities)
                    .value_hash
                    .expect("typed value hash bound before use");
                operations::value_hash(plan, &value.value)
            }
        }
    }
    fn object_text(&self, value: &Member) -> Result<Option<Vec<u16>>> {
        let plan = {
            let caps = lock(&self.capabilities);
            match value.role {
                Role::Key => caps.key_text,
                Role::Value => caps.value_text,
            }
            .expect("typed formatter bound before use")
        };
        operations::with_text(plan, &value.value, |text| {
            text.map(|text| {
                let mut out = Vec::new();
                out.try_reserve_exact(text.len())
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                out.extend_from_slice(text);
                Ok(out)
            })
            .transpose()
        })
    }
}
impl MapAccess<Member> for ViewOwner {
    fn map_size(&self) -> Result<i32> {
        Ok(self.map.size())
    }
    fn contains_key(&self, key: Option<&Member>) -> Result<bool> {
        self.map.contains_key(data(key))
    }
    fn remove_key(&self, key: Option<&Member>) -> Result<Option<Member>> {
        Ok(wrap(self.map.remove(data(key))?, Role::Value))
    }
    fn keys_iterator(&self) -> Result<Box<dyn Cursor<Member>>> {
        Ok(Box::new(self.key_set()?.iterator()))
    }
}
