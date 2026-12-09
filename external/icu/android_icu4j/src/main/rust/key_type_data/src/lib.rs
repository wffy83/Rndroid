// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! Original KeyTypeData resource construction and immutable mapping values.
//! No static replacement table or consumer-local KEYMAP. The shared KeyTypeData
//! owner must load this through the actual resource-bundle owner and publish it.
#![allow(missing_docs)]

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

type Text = Vec<u16>;
fn text(s: &str) -> Text {
    s.encode_utf16().collect()
}
fn lower(s: &[u16]) -> Text {
    s.iter()
        .map(|c| if (65..=90).contains(c) { c + 32 } else { *c })
        .collect()
}
fn slash(s: &[u16]) -> Text {
    s.iter().map(|c| if *c == 58 { 47 } else { *c }).collect()
}
fn equal(s: &[u16], literal: &str) -> bool {
    s.iter().copied().eq(literal.encode_utf16())
}

/// The original UResourceBundle operations used by this constructor. Node
/// references remain retained by the enclosing real bundle operation, including
/// on failure; its Outcome must drain Reader/Data/Cleaner releases explicitly.
/// No default implementation, file reader, alias resolver or replacement table.
pub trait ResourceBundle {
    type Node: Copy;
    type Error;
    fn open_direct(&mut self, locale: &[u16]) -> Result<Self::Node, Self::Error>;
    fn get(&mut self, node: Self::Node, key: &[u16]) -> Result<Self::Node, Self::Error>;
    fn index(&mut self, node: Self::Node, index: i32) -> Result<Self::Node, Self::Error>;
    fn size(&mut self, node: Self::Node) -> Result<i32, Self::Error>;
    /// Root keys are null. Do not turn getKey into an eager dereference.
    fn key(&mut self, node: Self::Node) -> Result<Option<Text>, Self::Error>;
    fn string(&mut self, node: Self::Node) -> Result<Text, Self::Error>;
    fn is_missing(error: &Self::Error) -> bool;
}

#[derive(Debug)]
pub enum Error<E> {
    Resource(E),
    /// Original Enum.valueOf failure, not a missing resource or ignored entry.
    Enum {
        class: &'static str,
        value: Text,
    },
    /// Original legacyTypeId.charAt(0), preserving an empty key as an error.
    EmptyTypeKey,
    /// Null is rejected only where the original consumer dereferences it.
    /// 1 Enum.valueOf name; 2 legacy key equals; 3 timezone alias replace;
    /// 4 legacy type charAt; 5 alias lowercase conversion.
    NullKey(u8),
}
impl<E> From<E> for Error<E> {
    fn from(e: E) -> Self {
        Self::Resource(e)
    }
}
fn optional<R: ResourceBundle>(
    r: &mut R,
    node: R::Node,
    key: &[u16],
) -> Result<Option<R::Node>, Error<R::Error>> {
    match r.get(node, key) {
        Ok(node) => Ok(Some(node)),
        Err(error) if R::is_missing(&error) => Ok(None),
        Err(error) => Err(Error::Resource(error)),
    }
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum Special {
    Codepoints,
    ReorderCode,
    RgKeyValue,
    ScriptCode,
    SubdivisionCode,
    PrivateUse,
}
impl Special {
    fn parse<E>(value: &[u16]) -> Result<Self, Error<E>> {
        for (name, kind) in [
            ("CODEPOINTS", Self::Codepoints),
            ("REORDER_CODE", Self::ReorderCode),
            ("RG_KEY_VALUE", Self::RgKeyValue),
            ("SCRIPT_CODE", Self::ScriptCode),
            ("SUBDIVISION_CODE", Self::SubdivisionCode),
            ("PRIVATE_USE", Self::PrivateUse),
        ] {
            if equal(value, name) {
                return Ok(kind);
            }
        }
        Err(Error::Enum {
            class: "android.icu.impl.locale.KeyTypeData$SpecialType",
            value: value.to_vec(),
        })
    }
    fn matches(self, value: &[u16]) -> bool {
        fn alpha(c: &u16) -> bool {
            (65..=90).contains(c) || (97..=122).contains(c)
        }
        fn digit(c: &u16) -> bool {
            (48..=57).contains(c)
        }
        fn region(s: &[u16]) -> bool {
            (s.len() == 2 && s.iter().all(alpha)) || (s.len() == 3 && s.iter().all(digit))
        }
        match self {
            Self::Codepoints => value.split(|c| *c == 45).all(|s| {
                (4..=6).contains(&s.len())
                    && s.iter()
                        .all(|c| digit(c) || (97..=102).contains(c) || (65..=70).contains(c))
            }),
            Self::ReorderCode => value
                .split(|c| *c == 45)
                .all(|s| (3..=8).contains(&s.len()) && s.iter().all(alpha)),
            Self::RgKeyValue => {
                value.len() >= 4
                    && region(&value[..value.len() - 4])
                    && value[value.len() - 4..]
                        .iter()
                        .all(|c| matches!(c, 90 | 122))
            }
            Self::ScriptCode => value
                .split(|c| *c == 45)
                .all(|s| s.len() == 4 && s.iter().all(alpha)),
            Self::SubdivisionCode => region(value),
            Self::PrivateUse => value
                .split(|c| *c == 45)
                .all(|s| (3..=8).contains(&s.len()) && s.iter().all(|c| alpha(c) || digit(c))),
        }
    }
}

#[derive(Clone, Copy)]
pub enum ValueType {
    Single,
    Multiple,
    Incremental,
    Any,
}
fn value_type<E>(value: &[u16]) -> Result<ValueType, Error<E>> {
    for (name, kind) in [
        ("single", ValueType::Single),
        ("multiple", ValueType::Multiple),
        ("incremental", ValueType::Incremental),
        ("any", ValueType::Any),
    ] {
        if equal(value, name) {
            return Ok(kind);
        }
    }
    Err(Error::Enum {
        class: "android.icu.impl.locale.KeyTypeData$ValueType",
        value: value.to_vec(),
    })
}

struct Type {
    legacy: Text,
    bcp: Text,
}
struct Key {
    legacy: Text,
    bcp: Text,
    types: BTreeMap<Text, Arc<Type>>,
    special: BTreeSet<Special>,
}
#[derive(Clone)]
pub struct Data {
    keys: BTreeMap<Text, Arc<Key>>,
    // Preserve original linked-map/set order without creating unused public APIs.
    bcp_keys: Vec<(Text, Vec<Text>)>,
    deprecated_keys: Vec<Option<Text>>,
    value_types: Vec<(Option<Text>, ValueType)>,
    deprecated_types: Vec<(Option<Text>, Vec<Option<Text>>)>,
}
fn add_once<T: PartialEq>(set: &mut Vec<T>, value: T) {
    if !set.contains(&value) {
        set.push(value);
    }
}
fn put<K: PartialEq, V>(map: &mut Vec<(K, V)>, key: K, value: V) {
    if let Some((_, current)) = map.iter_mut().find(|(k, _)| *k == key) {
        *current = value;
    } else {
        map.push((key, value));
    }
}

fn aliases<R: ResourceBundle>(
    r: &mut R,
    root: Option<R::Node>,
    key: &[u16],
    tz: bool,
) -> Result<BTreeMap<Text, BTreeSet<Option<Text>>>, Error<R::Error>> {
    let mut result = BTreeMap::<Text, BTreeSet<Option<Text>>>::new();
    let Some(root) = root else { return Ok(result); };
    let Some(root) = optional(r, root, key)? else { return Ok(result); };
    for index in 0..r.size(root)? {
        let item = r.index(root, index)?;
        let mut from = r.key(item)?;
        let to = r.string(item)?;
        // Only the legacy alias's FROM spelling changes ':' to '/'.
        if tz {
            from = Some(slash(from.as_deref().ok_or(Error::NullKey(3))?));
        }
        result.entry(to).or_default().insert(from);
    }
    Ok(result)
}

impl Data {
    pub fn empty() -> Self {
        Self {
            keys: BTreeMap::new(),
            bcp_keys: Vec::new(),
            deprecated_keys: Vec::new(),
            value_types: Vec::new(),
            deprecated_types: Vec::new(),
        }
    }
    /// Executes initFromResourceBundle in source order. The caller publishes the
    /// successful value once in KeyTypeData's own shared owner, never per consumer.
    pub fn load<R: ResourceBundle>(
        r: &mut R,
        mut publish: impl FnMut(&Self),
    ) -> Result<Self, Error<R::Error>> {
        let root = r.open_direct(&text("keyTypeData"))?;
        let mut data = Self {
            keys: BTreeMap::new(),
            bcp_keys: Vec::new(),
            deprecated_keys: Vec::new(),
            value_types: Vec::new(),
            deprecated_types: Vec::new(),
        };
        let key_info = r.get(root, &text("keyInfo"))?;
        for index in 0..r.size(key_info)? {
            let entry = r.index(key_info, index)?;
            let kind = r.key(entry)?.ok_or(Error::NullKey(1))?;
            let deprecated = equal(&kind, "deprecated");
            if !deprecated && !equal(&kind, "valueType") {
                return Err(Error::Enum {
                    class: "android.icu.impl.locale.KeyTypeData$KeyInfoType",
                    value: kind,
                });
            }
            for index in 0..r.size(entry)? {
                let item = r.index(entry, index)?;
                let key = r.key(item)?;
                let value = r.string(item)?;
                if deprecated {
                    add_once(&mut data.deprecated_keys, key);
                } else {
                    put(&mut data.value_types, key, value_type(&value)?);
                }
            }
        }
        publish(&data);
        let type_info = r.get(root, &text("typeInfo"))?;
        for index in 0..r.size(type_info)? {
            let entry = r.index(type_info, index)?;
            let kind = r.key(entry)?.ok_or(Error::NullKey(1))?;
            if !equal(&kind, "deprecated") {
                return Err(Error::Enum {
                    class: "android.icu.impl.locale.KeyTypeData$TypeInfoType",
                    value: kind,
                });
            }
            for index in 0..r.size(entry)? {
                let item = r.index(entry, index)?;
                let key = r.key(item)?;
                let mut types = Vec::new();
                for index in 0..r.size(item)? {
                    let child = r.index(item, index)?;
                    add_once(&mut types, r.key(child)?);
                    // getTypeInfo does NOT read these children as strings.
                }
                put(&mut data.deprecated_types, key, types);
            }
        }
        publish(&data);
        let key_map = r.get(root, &text("keyMap"))?;
        let type_map = r.get(root, &text("typeMap"))?;
        let type_alias = optional(r, root, &text("typeAlias"))?;
        let bcp_alias = optional(r, root, &text("bcpTypeAlias"))?;
        for index in 0..r.size(key_map)? {
            let entry = r.index(key_map, index)?;
            let legacy = r.key(entry)?;
            let mut bcp = r.string(entry)?;
            let same_key = bcp.is_empty();
            // getString precedes the original legacyKeyId.equals dereference.
            let legacy = legacy.ok_or(Error::NullKey(2))?;
            if same_key {
                bcp = legacy.clone();
            }
            let tz = equal(&legacy, "timezone");
            let legacy_aliases = aliases(r, type_alias, &legacy, tz)?;
            let bcp_aliases = aliases(r, bcp_alias, &bcp, false)?;
            let mut types = BTreeMap::new();
            let mut special = BTreeSet::new();
            let mut bcp_types = Vec::new();
            // AOSP catches MissingResource here and otherwise leaves the map
            // empty (apart from its Java assertion). No invented type fallback.
            if let Some(map) = optional(r, type_map, &legacy)? {
                for index in 0..r.size(map)? {
                    let entry = r.index(map, index)?;
                    let legacy_type = r.key(entry)?;
                    let mut bcp_type = r.string(entry)?;
                    let mut legacy_type = legacy_type.ok_or(Error::NullKey(4))?;
                    let first = *legacy_type.first().ok_or(Error::EmptyTypeKey)?;
                    if 57 < first && first < 97 && bcp_type.is_empty() {
                        special.insert(Special::parse(&legacy_type)?);
                        add_once(&mut bcp_types, legacy_type);
                        continue;
                    }
                    if tz {
                        legacy_type = slash(&legacy_type);
                    }
                    let same_type = bcp_type.is_empty();
                    if same_type {
                        bcp_type = legacy_type.clone();
                    }
                    add_once(&mut bcp_types, bcp_type.clone());
                    let value = Arc::new(Type {
                        legacy: legacy_type,
                        bcp: bcp_type,
                    });
                    types.insert(lower(&value.legacy), value.clone());
                    if !same_type {
                        types.insert(lower(&value.bcp), value.clone());
                    }
                    for aliases in [
                        legacy_aliases.get(&value.legacy),
                        bcp_aliases.get(&value.bcp),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        for alias in aliases {
                            types.insert(
                                lower(alias.as_deref().ok_or(Error::NullKey(5))?),
                                value.clone(),
                            );
                        }
                    }
                }
            }
            put(&mut data.bcp_keys, bcp.clone(), bcp_types);
            let value = Arc::new(Key {
                legacy,
                bcp,
                types,
                special,
            });
            data.keys.insert(lower(&value.legacy), value.clone());
            if !same_key {
                data.keys.insert(lower(&value.bcp), value);
            }
            // Original KEYMAP is populated one completed KeyData at a time.
            // A same-thread reentrant lookup observes the already-built entries.
            publish(&data);
        }
        Ok(data)
    }

    pub fn legacy_key(&self, key: &[u16]) -> Option<Text> {
        self.keys.get(&lower(key)).map(|data| data.legacy.clone())
    }
    /// Current ULocale callers pass null for isKnownKey/isSpecialType; no new
    /// outputs or unused BCP/public metadata APIs are admitted by this path.
    pub fn legacy_type(&self, key: &[u16], value: &[u16]) -> Option<Text> {
        let key = self.keys.get(&lower(key))?;
        let value = lower(value);
        if let Some(found) = key.types.get(&value) {
            return Some(found.legacy.clone());
        }
        key.special
            .iter()
            .any(|kind| kind.matches(&value))
            .then_some(value)
    }
}
