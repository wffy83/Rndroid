// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/ShortcutInfo.java
// Copyright (C) 2016 The Android Open Source Project

//! One original Framework ShortcutInfo allocation. Service maps hold this object;
//! async AppSearch conversion retains its identity and observes its current fields.
//! Parcelable projections explicitly clone Fields rather than clone this object.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard}};
use crate::native_array_set::Utf16StringSet;
use super::intent::ShortcutIntent;
use native_handler_runtime::CallbackFailure;

/// ShortcutInfo's dynamic shortcut membership bit.
pub const FLAG_DYNAMIC: u32 = 1;
/// ShortcutInfo's pinned shortcut membership bit.
pub const FLAG_PINNED: u32 = 1 << 1;
/// Icon resource metadata is present.
pub const FLAG_HAS_ICON_RES: u32 = 1 << 2;
/// A persisted bitmap icon file is present.
pub const FLAG_HAS_ICON_FILE: u32 = 1 << 3;
/// This clone retains only the original key fields.
pub const FLAG_KEY_FIELDS_ONLY: u32 = 1 << 4;
/// Shortcut was declared by the package's manifest.
pub const FLAG_MANIFEST: u32 = 1 << 5;
/// Original disabled shortcut flag.
pub const FLAG_DISABLED: u32 = 1 << 6;
/// Original label/resource strings have been resolved.
pub const FLAG_STRINGS_RESOLVED: u32 = 1 << 7;
/// Original immutable manifest shortcut flag.
pub const FLAG_IMMUTABLE: u32 = 1 << 8;
/// Stored icon bitmap has adaptive-icon semantics.
pub const FLAG_ADAPTIVE_BITMAP: u32 = 1 << 9;
/// Original flag added to a service-returned clone.
pub const FLAG_RETURNED_BY_SERVICE: u32 = 1 << 10;
/// Original icon-file write is pending.
pub const FLAG_ICON_FILE_PENDING_SAVE: u32 = 1 << 11;
/// Original restored shadow shortcut flag.
pub const FLAG_SHADOW: u32 = 1 << 12;
/// Original long-lived shortcut flag.
pub const FLAG_LONG_LIVED: u32 = 1 << 13;
/// Shortcut is cached for notifications.
pub const FLAG_CACHED_NOTIFICATIONS: u32 = 1 << 14;
/// Original icon URI metadata is present.
pub const FLAG_HAS_ICON_URI: u32 = 1 << 15;
/// Shortcut is cached for a People tile.
pub const FLAG_CACHED_PEOPLE_TILE: u32 = 1 << 29;
/// Shortcut is cached for bubbles.
pub const FLAG_CACHED_BUBBLES: u32 = 1 << 30;
/// Union of the three original cache membership flags.
pub const FLAG_CACHED_ALL: u32 =
    FLAG_CACHED_NOTIFICATIONS | FLAG_CACHED_PEOPLE_TILE | FLAG_CACHED_BUBBLES;

/// Original clone flag removing the in-memory Icon.
pub const CLONE_REMOVE_ICON: u32 = 1;
/// Original clone flag removing intent fields.
pub const CLONE_REMOVE_INTENT: u32 = 1 << 1;
/// Original clone flag retaining only key information.
pub const CLONE_REMOVE_NON_KEY_INFO: u32 = 1 << 2;
/// Original clone flag removing resource-name fields.
pub const CLONE_REMOVE_RES_NAMES: u32 = 1 << 3;
/// Original clone flag removing Person fields.
pub const CLONE_REMOVE_PERSON: u32 = 1 << 4;
/// Original creator-facing clone mask.
pub const CLONE_REMOVE_FOR_CREATOR: u32 = CLONE_REMOVE_ICON | CLONE_REMOVE_RES_NAMES;
/// Original launcher-facing clone mask.
pub const CLONE_REMOVE_FOR_LAUNCHER: u32 =
    CLONE_REMOVE_ICON | CLONE_REMOVE_INTENT | CLONE_REMOVE_RES_NAMES | CLONE_REMOVE_PERSON;
/// Original launcher-approval clone mask.
pub const CLONE_REMOVE_FOR_LAUNCHER_APPROVAL: u32 =
    CLONE_REMOVE_INTENT | CLONE_REMOVE_RES_NAMES | CLONE_REMOVE_PERSON;
/// Original app-prediction clone mask.
pub const CLONE_REMOVE_FOR_APP_PREDICTION: u32 = CLONE_REMOVE_ICON | CLONE_REMOVE_RES_NAMES;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
/// Original component's package and class value fields.
pub struct ComponentName {
    /// Original package-name field.
    pub package_name: String,
    /// Original class-name field.
    pub class_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Selected original Bundle value representation.
pub enum Value {
    /// Original null value.
    Null,
    /// Original selected String value.
    String(String),
    /// Original long value.
    Long(i64),
    /// Original boolean value.
    Boolean(bool),
    /// Original selected byte-array value.
    Bytes(Vec<u8>),
    /// Original selected String-array value.
    StringArray(Vec<String>),
}

/// Selected original Bundle entries; no package or persistence authority.
pub type Bundle = BTreeMap<String, Value>;

#[derive(Clone, Debug, Eq, PartialEq)]
/// Original selected Icon type.
pub enum IconKind {
    /// Original resource Icon type.
    Resource,
    /// Original bitmap Icon type.
    Bitmap,
    /// Original adaptive bitmap Icon type.
    AdaptiveBitmap,
    /// Original URI Icon type.
    Uri,
    /// Original adaptive URI Icon type.
    AdaptiveUri,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Selected original Icon fields, without copying an icon owner or engine.
pub struct IconSpec {
    /// Original Icon type.
    pub kind: IconKind,
    /// Original icon resource identifier.
    pub resource_id: u32,
    /// Original nullable icon resource package.
    pub resource_package: Option<String>,
    /// Original nullable URI field.
    pub uri: Option<String>,
    /// Original selected encoded icon data.
    pub encoded_data: Vec<u8>,
    /// Original selected bitmap width.
    pub width: u32,
    /// Original selected bitmap height.
    pub height: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Selected original Person fields held by ShortcutInfo.
pub struct Person {
    /// Original nullable Person name.
    pub name: Option<String>,
    /// Original nullable URI field.
    pub uri: Option<String>,
    /// Original nullable Person key.
    pub key: Option<String>,
    /// Original selected nullable Person icon data.
    pub icon_png: Option<Vec<u8>>,
    /// Original Person bot flag.
    pub is_bot: bool,
    /// Original Person importance flag.
    pub is_important: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Original capability parameter/value binding.
pub struct CapabilityBinding {
    /// Original capability name.
    pub capability: String,
    /// Original parameter name.
    pub parameter: String,
    /// Original ordered parameter values.
    pub values: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Original mutable ShortcutInfo fields. Snapshot cloning is explicit.
pub struct Fields {
    /// Original shortcut user identifier.
    pub user_id: u32,
    /// Original shortcut identifier.
    pub id: String,
    /// Original package-name field.
    pub package_name: String,
    /// Original nullable associated activity.
    pub activity: Option<ComponentName>,
    /// Original nullable short label.
    pub short_label: Option<String>,
    /// Original nullable long label.
    pub long_label: Option<String>,
    /// Original nullable disabled message.
    pub disabled_message: Option<String>,
    /// Original short-label resource identifier.
    pub short_label_resource_id: u32,
    /// Original long-label resource identifier.
    pub long_label_resource_id: u32,
    /// Original disabled-message resource identifier.
    pub disabled_message_resource_id: u32,
    /// Original nullable short-label resource name.
    pub short_label_resource_name: Option<String>,
    /// Original nullable long-label resource name.
    pub long_label_resource_name: Option<String>,
    /// Original nullable disabled-message resource name.
    pub disabled_message_resource_name: Option<String>,
    /// Original shared ArraySet<String>, preserving UTF-16/hash iteration order.
    pub categories: Utf16StringSet,
    /// Original ordered Intent stack.
    pub intents: Vec<ShortcutIntent>,
    /// Original explicit rank.
    pub rank: u32,
    /// Original selected Bundle entries.
    pub extras: Bundle,
    /// Original last-change timestamp.
    pub last_changed_timestamp: i64,
    /// Original flag bits.
    pub flags: u32,
    /// Original nullable in-memory Icon.
    pub icon: Option<IconSpec>,
    /// Original persisted icon resource identifier.
    pub icon_resource_id: u32,
    /// Original nullable icon bitmap path.
    pub bitmap_path: Option<String>,
    /// Original nullable icon resource name.
    pub icon_resource_name: Option<String>,
    /// Original nullable persisted icon URI.
    pub icon_uri: Option<String>,
    /// Original nullable LocusId value.
    pub locus_id: Option<String>,
    /// Original nullable starting-theme resource name.
    pub starting_theme_resource_name: Option<String>,
    /// Original ordered Person values.
    pub persons: Vec<Person>,
    /// Original ordered capability bindings.
    pub capability_bindings: Vec<CapabilityBinding>,
    /// Original disabled reason code.
    pub disabled_reason: i32,
    /// Original excluded-surface bits.
    pub excluded_surfaces: u32,
    /// Original implicit rank.
    pub implicit_rank: u32,
    /// Original rank-change bookkeeping flag.
    pub rank_changed: bool,
}

impl Fields {
    /// Original hasFlags tests whether any requested bit is set.
    pub fn has_flags(&self, flags: u32) -> bool {
        self.flags & flags != 0
    }

    /// Original isEnabled tests the disabled flag.
    pub fn is_enabled(&self) -> bool {
        self.flags & FLAG_DISABLED == 0
    }

    /// Original isAlive tests dynamic, pinned, manifest or cached membership.
    pub fn is_alive(&self) -> bool {
        self.flags & (FLAG_DYNAMIC | FLAG_PINNED | FLAG_MANIFEST | FLAG_CACHED_ALL) != 0
    }

    /// Original floating predicate excludes dynamic and manifest membership.
    pub fn is_floating(&self) -> bool {
        self.flags & (FLAG_DYNAMIC | FLAG_MANIFEST) == 0
    }

    /// Original immutable-flag predicate.
    pub fn is_immutable(&self) -> bool {
        self.flags & FLAG_IMMUTABLE != 0
    }

    /// Clears the original icon fields and associated persistence flags.
    pub fn clear_icon(&mut self) {
        self.icon = None;
        self.icon_resource_id = 0;
        self.bitmap_path = None;
        self.icon_resource_name = None;
        self.icon_uri = None;
        self.flags &= !(FLAG_HAS_ICON_RES
            | FLAG_HAS_ICON_FILE
            | FLAG_ADAPTIVE_BITMAP
            | FLAG_ICON_FILE_PENDING_SAVE
            | FLAG_HAS_ICON_URI);
    }

    /// Creates the explicit filtered clone and adds RETURNED_BY_SERVICE.
    pub fn projected(&self, clone_flags: u32) -> Self {
        let mut result = self.clone_filtered(clone_flags);
        result.flags |= FLAG_RETURNED_BY_SERVICE;
        result
    }

    /// Clones original fields and applies the requested original removal masks.
    pub fn clone_filtered(&self, clone_flags: u32) -> Self {
        // Original ShortcutInfo619–678 copies the always-kept fields first.
        // Do not clone an Intent/API resident and clear it afterwards: selected
        // launcher clones never acquire those removed fields in the first place.
        let full = clone_flags & CLONE_REMOVE_NON_KEY_INFO == 0;
        let icons = full && clone_flags & CLONE_REMOVE_ICON == 0;
        let names = full && clone_flags & CLONE_REMOVE_RES_NAMES == 0;
        Self {
            user_id: self.user_id, id: self.id.clone(), package_name: self.package_name.clone(),
            activity: self.activity.clone(), flags: self.flags | if full { 0 } else { FLAG_KEY_FIELDS_ONLY },
            last_changed_timestamp: self.last_changed_timestamp, disabled_reason: self.disabled_reason,
            locus_id: self.locus_id.clone(), excluded_surfaces: self.excluded_surfaces,
            icon_resource_id: self.icon_resource_id,
            icon: if icons { self.icon.clone() } else { None },
            bitmap_path: if icons { self.bitmap_path.clone() } else { None },
            icon_uri: if icons { self.icon_uri.clone() } else { None },
            short_label: if full { self.short_label.clone() } else { None },
            long_label: if full { self.long_label.clone() } else { None },
            disabled_message: if full { self.disabled_message.clone() } else { None },
            short_label_resource_id: if full { self.short_label_resource_id } else { 0 },
            long_label_resource_id: if full { self.long_label_resource_id } else { 0 },
            disabled_message_resource_id: if full { self.disabled_message_resource_id } else { 0 },
            categories: if full { self.categories.clone() } else { Utf16StringSet::new() },
            persons: if full && clone_flags & CLONE_REMOVE_PERSON == 0 { self.persons.clone() } else { Vec::new() },
            intents: if full && clone_flags & CLONE_REMOVE_INTENT == 0 { self.intents.clone() } else { Vec::new() },
            rank: if full { self.rank } else { 0 },
            extras: if full { self.extras.clone() } else { Bundle::new() },
            short_label_resource_name: if names { self.short_label_resource_name.clone() } else { None },
            long_label_resource_name: if names { self.long_label_resource_name.clone() } else { None },
            disabled_message_resource_name: if names { self.disabled_message_resource_name.clone() } else { None },
            icon_resource_name: if names { self.icon_resource_name.clone() } else { None },
            capability_bindings: self.capability_bindings.clone(),
            starting_theme_resource_name: self.starting_theme_resource_name.clone(),
            implicit_rank: 0, rank_changed: false,
        }
    }
}

/// Same mutable ShortcutInfo class, with short native memory-safe field borrows.
#[derive(Clone, Debug)]
pub struct Object { fields: Arc<Mutex<Fields>> }
impl Object {
    /// Original class constructor allocation; inputs transfer actual field values.
    pub fn new(fields: Fields) -> Self { Self { fields: Arc::new(Mutex::new(fields)) } }
    /// A short borrow; never the Package monitor or an escaped copied snapshot.
    pub fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Original immutable ID value; the short storage loan ends before return.
    pub fn id(&self)->String{self.fields().id.clone()}
    /// Original immutable package value, from this same class allocation.
    pub fn package_name(&self)->String{self.fields().package_name.clone()}
    /// Original immutable user identifier.
    pub fn user_id(&self)->u32{self.fields().user_id}
    /// Replaces the actual Intent array; old API references retire only after
    /// the short ShortcutInfo storage guard has ended.
    pub fn replace_intents(&mut self,intents:Vec<ShortcutIntent>){
        let retired={std::mem::replace(&mut self.fields_mut().intents,intents)};drop(retired);
    }
    /// Reads the original activity field on this same allocation.
    pub fn activity(&self)->Option<ComponentName>{self.fields().activity.clone()}
    /// Reads the original short_label field on this same allocation.
    pub fn short_label(&self)->Option<String>{self.fields().short_label.clone()}
    /// Reads the original long_label field on this same allocation.
    pub fn long_label(&self)->Option<String>{self.fields().long_label.clone()}
    /// Reads the original disabled_message field on this same allocation.
    pub fn disabled_message(&self)->Option<String>{self.fields().disabled_message.clone()}
    /// Reads the original short_label_resource_id field on this same allocation.
    pub fn short_label_resource_id(&self)->u32{self.fields().short_label_resource_id}
    /// Reads the original long_label_resource_id field on this same allocation.
    pub fn long_label_resource_id(&self)->u32{self.fields().long_label_resource_id}
    /// Reads the original disabled_message_resource_id field on this same allocation.
    pub fn disabled_message_resource_id(&self)->u32{self.fields().disabled_message_resource_id}
    /// Reads the original short_label_resource_name field on this same allocation.
    pub fn short_label_resource_name(&self)->Option<String>{self.fields().short_label_resource_name.clone()}
    /// Reads the original long_label_resource_name field on this same allocation.
    pub fn long_label_resource_name(&self)->Option<String>{self.fields().long_label_resource_name.clone()}
    /// Reads the original disabled_message_resource_name field on this same allocation.
    pub fn disabled_message_resource_name(&self)->Option<String>{self.fields().disabled_message_resource_name.clone()}
    /// Reads the original categories field on this same allocation.
    pub fn categories(&self)->Utf16StringSet{self.fields().categories.clone()}
    /// Reads the original intents field on this same allocation.
    pub fn intents(&self)->Vec<ShortcutIntent>{self.fields().intents.clone()}
    /// Reads the original rank field on this same allocation.
    pub fn rank(&self)->u32{self.fields().rank}
    /// Reads the original extras field on this same allocation.
    pub fn extras(&self)->Bundle{self.fields().extras.clone()}
    /// Reads the original last_changed_timestamp field on this same allocation.
    pub fn last_changed_timestamp(&self)->i64{self.fields().last_changed_timestamp}
    /// Reads the original flags field on this same allocation.
    pub fn flags(&self)->u32{self.fields().flags}
    /// Reads the original icon field on this same allocation.
    pub fn icon(&self)->Option<IconSpec>{self.fields().icon.clone()}
    /// Reads the original icon_resource_id field on this same allocation.
    pub fn icon_resource_id(&self)->u32{self.fields().icon_resource_id}
    /// Reads the original bitmap_path field on this same allocation.
    pub fn bitmap_path(&self)->Option<String>{self.fields().bitmap_path.clone()}
    /// Reads the original icon_resource_name field on this same allocation.
    pub fn icon_resource_name(&self)->Option<String>{self.fields().icon_resource_name.clone()}
    /// Reads the original icon_uri field on this same allocation.
    pub fn icon_uri(&self)->Option<String>{self.fields().icon_uri.clone()}
    /// Reads the original locus_id field on this same allocation.
    pub fn locus_id(&self)->Option<String>{self.fields().locus_id.clone()}
    /// Reads the original starting_theme_resource_name field on this same allocation.
    pub fn starting_theme_resource_name(&self)->Option<String>{self.fields().starting_theme_resource_name.clone()}
    /// Reads the original persons field on this same allocation.
    pub fn persons(&self)->Vec<Person>{self.fields().persons.clone()}
    /// Reads the original capability_bindings field on this same allocation.
    pub fn capability_bindings(&self)->Vec<CapabilityBinding>{self.fields().capability_bindings.clone()}
    /// Reads the original disabled_reason field on this same allocation.
    pub fn disabled_reason(&self)->i32{self.fields().disabled_reason}
    /// Reads the original excluded_surfaces field on this same allocation.
    pub fn excluded_surfaces(&self)->u32{self.fields().excluded_surfaces}
    /// Reads the original implicit_rank field on this same allocation.
    pub fn implicit_rank(&self)->u32{self.fields().implicit_rank}
    /// Reads the original rank_changed field on this same allocation.
    pub fn rank_changed(&self)->bool{self.fields().rank_changed}
    /// Original category membership through the same lossless ArraySet.
    pub fn has_category(&self,category:&str)->bool{
        let units=category.to_utf16_vec();self.fields().categories.contains(&units)
    }
    /// Mutable field spelling for callers already holding the original owner
    /// monitor; this is the same allocation and same short native storage lock.
    pub fn fields_mut(&mut self)->MutexGuard<'_,Fields>{self.fields()}
    /// Original flag membership on this same object's current fields.
    pub fn has_flags(&self,flags:u32)->bool{self.fields().has_flags(flags)}
    /// Original enabled predicate on the current fields.
    pub fn is_enabled(&self)->bool{self.fields().is_enabled()}
    /// Original alive predicate on the current fields.
    pub fn is_alive(&self)->bool{self.fields().is_alive()}
    /// Original floating predicate on the current fields.
    pub fn is_floating(&self)->bool{self.fields().is_floating()}
    /// Original immutable predicate on the current fields.
    pub fn is_immutable(&self)->bool{self.fields().is_immutable()}
    /// Clears current icon state on the same original allocation.
    pub fn clear_icon(&mut self){self.fields_mut().clear_icon();}
    /// The explicit Android clone(flags), allocating a different ShortcutInfo.
    pub fn clone_filtered(&self,flags:u32)->Result<Self,CallbackFailure>{
        let mut fields={self.fields().clone_filtered(flags)};
        // cloneIntents constructs new Intent objects. A map/list clone instead
        // clones Object handles and never takes this constructor path.
        fields.intents=fields.intents.iter().map(ShortcutIntent::copy_original).collect::<Result<_,_>>()?;
        Ok(Self::new(fields))
    }
    /// Original getIntents makes independent Intent copies at the getter call.
    /// No full ShortcutInfo snapshot is captured for delayed AppSearch work.
    pub fn get_intents(&self)->Result<Vec<ShortcutIntent>,CallbackFailure>{
        let intents={self.fields().intents.clone()};
        let mut copies=Vec::new();
        copies.try_reserve_exact(intents.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        for intent in &intents{
            let copy=intent.copy_original()?;
            // Every currently admitted constructor rejects positive extras
            // before publishing; an unpaired raw-fields producer must not turn
            // a nonnull Bundle into this known null PersistableBundle element.
            if intent.has_extras(){return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,"ShortcutInfo positive intent PersistableBundle source is not paired")));}
            copy.restore_null_extras();copies.push(copy);
        }Ok(copies)
    }
    /// Original service-returned explicit clone with RETURNED_BY_SERVICE.
    pub fn projected(&self,flags:u32)->Result<Self,CallbackFailure>{
        let mut object=self.clone_filtered(flags)?;object.fields_mut().flags|=FLAG_RETURNED_BY_SERVICE;Ok(object)
    }
    /// Same class identity across a delayed Runnable and the resident map.
    pub fn same_object(&self, other: &Self) -> bool { Arc::ptr_eq(&self.fields, &other.fields) }
}

impl PartialEq for Object{fn eq(&self,other:&Self)->bool{self.same_object(other)}}
impl Eq for Object{}
