// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArrayMap.java
// Copyright (C) 2013 The Android Open Source Project

//! Data declarations used only by the shared ArrayMap and its typed SDK.
//!
//! These declarations own no table, cache, object model or error state. A
//! declaring Native type supplies one canonical representation for its Map
//! inputs and results. The SDK's invariant K/V markers keep that representation
//! paired with its transport; the physical implementation alone erases K/V.
#![deny(missing_docs)]

use native_application_abi::{LocalFieldValue, Reference};
use std::{ffi::c_void, marker::PhantomData, rc::Rc};

#[repr(C)]
#[derive(Clone, Copy)]
struct Span {
    data: *const u16,
    length: usize,
}

// Only the declaring K/V contract selects an active field. There is no
// runtime NativeValue kind/dispatch table. The scalar field also fits on a
// 32-bit target without an Integer/Long box or a synthetic owning Reference.
#[repr(C)]
#[derive(Clone, Copy)]
union Inline {
    span: Span,
    scalar: i64,
    interface_keys: *const KeyOps,
}

#[derive(Clone)]
enum Owner {
    Scalar,
    Resident(Reference),
    Local(LocalFieldValue),
}

/// The physical container's inseparable retained data, with no per-entry box.
///
/// Only this container transports it. It is not a new universal Object/Value
/// kind or method table. Private owner/inline fields move and retire together;
/// cloning retains the actual original carrier, or copies an actual scalar.
/// Inputs prove that these retains only increment existing ownership counts;
/// they cannot allocate, invoke user code, root MAIN data, or reenter the Map.
/// There is intentionally no blanket Send/Sync implementation for erased data.
/// The typed K/V owner must prove any transfer from its actual Native types.
#[derive(Clone)]
pub struct Stored {
    owner: Owner,
    inline: Inline,
    variant: u32,
    array_map: bool,
}

impl Stored {
    /// Borrows this same complete stored input without accessing MAIN data.
    /// # Safety
    /// The original typed K/V and full owning carrier remain held to RETURN;
    /// the resulting descriptor cannot escape or be relabelled.
    pub unsafe fn input(&self) -> Input<'_> {
        let (resident, local) = match &self.owner {
            Owner::Scalar => (std::ptr::null(), std::ptr::null()),
            Owner::Resident(owner) => (owner as *const Reference, std::ptr::null()),
            Owner::Local(owner) => (std::ptr::null(), owner as *const LocalFieldValue),
        };
        Input {
            resident,
            local,
            inline: self.inline,
            variant: self.variant,
            array_map: self.array_map,
            _loan: PhantomData,
            _thread: PhantomData,
        }
    }
    /// Retains exactly one complete canonical input for a physical slot.
    ///
    /// # Safety
    /// Input is a live same-version declaring-owner binding of the expected
    /// Native K/V. Resident/local are mutually exclusive, its actual retain/
    /// release functions do not unwind. Retains only increment existing
    /// ownership counts, without allocation, user callbacks, rooting or Map
    /// reentry; final release may run owner cleanup and stays outside guards.
    /// All original owner/span/enum and
    /// thread contracts remain true through retained storage and final release.
    /// Both owners being empty denotes a present scalar, never null absence.
    pub unsafe fn from_input(input: &Input<'_>) -> Self {
        let owner = match (input.resident.as_ref(), input.local.as_ref()) {
            (Some(owner), None) => Owner::Resident(owner.clone()),
            (None, Some(owner)) => Owner::Local(owner.clone()),
            (None, None) => Owner::Scalar,
            _ => unreachable!("one declaring input has only one owning carrier"),
        };
        Self {
            owner,
            inline: input.inline,
            variant: input.variant,
            array_map: input.array_map,
        }
    }

    /// Borrows the actual resident carrier without changing its Native type.
    ///
    /// # Safety
    /// The caller interprets only its admitted K/V and obeys its owning/thread
    /// contract; a raw Reference is not a safe re-labelling or escape route.
    pub unsafe fn resident_owner(&self) -> Option<&Reference> {
        match &self.owner {
            Owner::Resident(owner) => Some(owner),
            _ => None,
        }
    }

    /// Borrows the original MAIN owning capability for admission or readback.
    ///
    /// # Safety
    /// The caller keeps the full original source and Native K/V thread bounds.
    /// It never substitutes the descriptor's owner for its actual data receiver.
    pub unsafe fn local_owner(&self) -> Option<&LocalFieldValue> {
        match &self.owner {
            Owner::Local(owner) => Some(owner),
            _ => None,
        }
    }

    /// Declaring-owner fact used only to break this container's direct self edge.
    /// It is not a Map interface query or a declaration that other values are non-Map.
    pub fn is_array_map_owner(&self) -> bool {
        self.array_map
    }

    /// Separates a proven direct self-edge's strong hold from its inline data.
    ///
    /// # Safety
    /// Only the original ArrayMap owner may call this after proving the input
    /// is that actual Map and the destination array is its current owned field.
    /// The returned Reference retires outside all field/array guards. The
    /// remaining data must only be read under a promoted actual Weak<Map>.
    pub unsafe fn take_array_map_owner(&mut self) -> Reference {
        match std::mem::replace(&mut self.owner, Owner::Scalar) {
            Owner::Resident(owner) if self.array_map => owner,
            _ => unreachable!("declared actual ArrayMap resident self edge"),
        }
    }

    /// Forms one finite view after the container completes original admission.
    ///
    /// # Safety
    /// A local value requires the actual Reference obtained by its original
    /// borrow/root callback, and that complete admission stays held to RETURN.
    /// The supplied Reference cannot name the owning descriptor or another
    /// value. Resident/scalar cases supply no local receiver. This same-K/V
    /// view cannot escape or be sent/re-labelled as another Native type.
    pub unsafe fn borrowed<'a>(&'a self, local_receiver: Option<&'a Reference>) -> Borrowed<'a> {
        let (owner, local) = match &self.owner {
            Owner::Scalar => (std::ptr::null(), std::ptr::null()),
            Owner::Resident(owner) => (owner as *const Reference, std::ptr::null()),
            Owner::Local(local) => (
                local_receiver.expect("original MAIN admission supplies its data receiver")
                    as *const Reference,
                local as *const LocalFieldValue,
            ),
        };
        Borrowed {
            owner,
            local,
            inline: self.inline,
            variant: self.variant,
            _loan: PhantomData,
            _thread: PhantomData,
        }
    }

    /// Borrows this direct self-edge's data under its actually promoted Map.
    /// # Safety
    /// The original owner previously consumed its strong self edge, and owner
    /// is exactly that live promoted Map Reference through the complete call.
    pub unsafe fn borrowed_array_map<'a>(&'a self, owner: &'a Reference) -> Borrowed<'a> {
        Borrowed {
            owner,
            local: std::ptr::null(),
            inline: self.inline,
            variant: self.variant,
            _loan: PhantomData,
            _thread: PhantomData,
        }
    }

    /// Restores the actual owning hold when a direct self member leaves its
    /// inward slot, including copy into another Map and nullable API results.
    /// # Safety
    /// This is this Map owner's previously weakened self member. `owner` is
    /// the same actually promoted Map allocation, with one transferred hold.
    pub unsafe fn promoted_array_map(&self, owner: Reference) -> Self {
        debug_assert!(self.array_map);
        Self {
            owner: Owner::Resident(owner),
            inline: self.inline,
            variant: self.variant,
            array_map: true,
        }
    }
}

/// One input loan, with mutually exclusive resident and MAIN owning carriers.
///
/// Inline data is the actual immutable UTF16 span, or a copied native i32/i64
/// value. Only scalars have no owning carrier. Null is the outer nullable
/// input pointer, not an empty owner or scalar zero. Entity spans are empty.
/// `variant`
/// is a discriminator of an actual declaring owner's closed Native enum, not
/// a global type number. Plain types use zero. It never issues an identity.
///
/// The fields cannot be spliced by safe code. The input and all same-version
/// callbacks are valid only until this synchronous operation returns.
#[repr(C)]
pub struct Input<'a> {
    resident: *const Reference,
    local: *const LocalFieldValue,
    inline: Inline,
    variant: u32,
    array_map: bool,
    _loan: PhantomData<&'a Reference>,
    _thread: PhantomData<Rc<()>>,
}

impl<'a> Input<'a> {
    /// Binds this actual Native interface key's provider-specific operations.
    /// Used only by the finite PluginListener key domain, not all entities.
    /// # Safety
    /// The original declaring provider issues owner, its closed enum variant,
    /// and this static hash/equals pair together. The callbacks accept exactly
    /// that domain, positively admit each foreign variant before typed reads,
    /// and never use callback/table addresses as type or identity facts.
    /// Data, owning/thread constraints and every callback loan remain intact.
    pub unsafe fn resident_interface_key(
        owner: &'a Reference,
        operations: &'static KeyOps,
        variant: u32,
    ) -> Self {
        let mut input = Self::resident(owner, std::ptr::null(), 0, variant);
        input.inline = Inline {
            interface_keys: operations,
        };
        input
    }
    /// Same finite interface-key binding through its original MAIN capability.
    /// # Safety
    /// All `local` and `resident_interface_key` contracts apply. This retains
    /// the complete actual LocalFieldValue, not an unrooted MAIN Reference.
    pub unsafe fn local_interface_key(
        owner: &'a LocalFieldValue,
        operations: &'static KeyOps,
        variant: u32,
    ) -> Self {
        let mut input = Self::local(owner, std::ptr::null(), 0, variant);
        input.inline = Inline {
            interface_keys: operations,
        };
        input
    }
    /// Binds a declaring type's same resident owner and canonical representation.
    ///
    /// # Safety
    /// The actual typed issuing API or declaring owner proves the payload's
    /// representation. A nonempty span is the immutable UTF16 data owned by
    /// this same carrier, remains stable through all retained aliases, and is
    /// thread safe, aligned and readable for `length` units, with byte length
    /// at most isize::MAX. No unrelated reference, temporary slice, enum variant or
    /// another Native type's schema may be substituted. Entity spans are empty.
    /// `owner.retain` only increments an existing ownership count: it cannot
    /// allocate, invoke user code, root data, or reenter the Map. Its paired
    /// final release is performed outside the Map's data guard.
    pub unsafe fn resident(
        owner: &'a Reference,
        span: *const u16,
        length: usize,
        variant: u32,
    ) -> Self {
        Self {
            resident: owner,
            local: std::ptr::null(),
            inline: Inline {
                span: Span { data: span, length },
            },
            variant,
            array_map: false,
            _loan: PhantomData,
            _thread: PhantomData,
        }
    }

    /// Binds the same MAIN value through its existing owning field capability.
    ///
    /// # Safety
    /// The capability independently owns this exact Native value, rather than
    /// an inward weak edge. Its original borrow/root/release methods enforce
    /// the owner thread. Its canonical variant and any immutable UTF16 span
    /// have the same contract as `resident`; every callback retains the whole
    /// actual data source until RETURN. A raw Rc is never a resident carrier.
    /// Both owner and binding References have the count-only retain contract
    /// of `resident`; cloning the carrier never calls borrow or root.
    pub unsafe fn local(
        owner: &'a LocalFieldValue,
        span: *const u16,
        length: usize,
        variant: u32,
    ) -> Self {
        Self {
            resident: std::ptr::null(),
            local: owner,
            inline: Inline {
                span: Span { data: span, length },
            },
            variant,
            array_map: false,
            _loan: PhantomData,
            _thread: PhantomData,
        }
    }

    /// Copies a real native i32/i64 value without an object or allocation.
    /// An i32 is sign extended before this call and narrowed only by the same
    /// declared i32 contract on readback. Zero is a present scalar value.
    pub fn scalar64(value: i64, variant: u32) -> Self {
        Self {
            resident: std::ptr::null(),
            local: std::ptr::null(),
            inline: Inline { scalar: value },
            variant,
            array_map: false,
            _loan: PhantomData,
            _thread: PhantomData,
        }
    }

    /// Declares the actual ArrayMap owning handle for its direct-self storage rule.
    ///
    /// # Safety
    /// Owner was issued by the original Native ArrayMap owner and points to
    /// that actual physical Map, with its original strong retain/release. This
    /// cannot describe a foreign Map implementation, facade, descriptor or
    /// other Native type. The rule only weakens its own current array field;
    /// it is not generic Class/Map membership or support for arbitrary cycles.
    pub unsafe fn array_map(owner: &'a Reference, variant: u32) -> Self {
        let mut input = Self::resident(owner, std::ptr::null(), 0, variant);
        input.array_map = true;
        input
    }

    /// Borrows the resident carrier without interpreting its payload layout.
    ///
    /// # Safety
    /// This is the original live, producer-issued input of the same ABI image.
    pub unsafe fn resident_owner(&self) -> Option<&'a Reference> {
        self.resident.as_ref()
    }

    /// Borrows the MAIN owning capability without exposing a raw Rc.
    ///
    /// # Safety
    /// This is the original live, producer-issued input of the same ABI image.
    pub unsafe fn local_owner(&self) -> Option<&'a LocalFieldValue> {
        self.local.as_ref()
    }

    /// The original closed Native enum discriminator, if that type has one.
    pub fn variant(&self) -> u32 {
        self.variant
    }

    /// Reads a copied native i32/i64 value, not an ownership/identity token.
    ///
    /// # Safety
    /// The same canonical K/V contract selected the scalar field at issuance.
    /// The caller must not interpret a span/entity's inactive union field.
    pub unsafe fn scalar(&self) -> i64 {
        self.inline.scalar
    }

    /// The declaring type's original UTF16 span, without copying its data.
    ///
    /// # Safety
    /// The actual typed binding proves this input is a UTF16-bearing variant.
    /// The same owning carrier must survive the complete returned borrow.
    pub unsafe fn utf16(&self) -> &[u16] {
        let span = self.inline.span;
        if span.length == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(span.data, span.length)
        }
    }
}

/// A resolved synchronous value view after any MAIN admission has completed.
///
/// Scalars are copied directly. This owns no object or second String type.
/// The producer retains its actual owner, member and MAIN/root loan through callback RETURN.
/// A borrowed Reference is intentionally available only through unsafe access:
/// cloning a MAIN Reference and sending it would defeat its thread contract.
#[repr(C)]
pub struct Borrowed<'a> {
    owner: *const Reference,
    local: *const LocalFieldValue,
    inline: Inline,
    variant: u32,
    _loan: PhantomData<&'a Reference>,
    _thread: PhantomData<Rc<()>>,
}

impl<'a> Borrowed<'a> {
    /// Reads only this positively issued PluginListener key's original table.
    /// It dispatches existing key operations; its address is not a class token.
    /// # Safety
    /// This exact canonical domain selected `interface_keys` at issuance.
    /// The table is static, correctly paired with this variant/actual receiver,
    /// and callback use stays within the full original data/MAIN loan.
    pub unsafe fn interface_key_ops(&self) -> &'static KeyOps {
        &*self.inline.interface_keys
    }
    /// Resolves the same original value within an admitted complete data loan.
    ///
    /// # Safety
    /// Owner, span and discriminator are one canonical Native K or V binding.
    /// A nonempty span is aligned and readable for its length, with byte length
    /// at most isize::MAX, and stable while the same original owner is retained.
    /// The original operation/field capability holds every required member and
    /// any MAIN admission to RETURN. A receiver must not escape, re-label the
    /// value, move it to another thread or release the borrowed owner.
    pub unsafe fn from_owner(
        owner: &'a Reference,
        span: *const u16,
        length: usize,
        variant: u32,
    ) -> Self {
        Self {
            owner,
            local: std::ptr::null(),
            inline: Inline {
                span: Span { data: span, length },
            },
            variant,
            _loan: PhantomData,
            _thread: PhantomData,
        }
    }

    /// Resolves a MAIN loan while retaining its original owning capability.
    ///
    /// # Safety
    /// The admitted Reference and `local` name the same actual K/V. The
    /// original field/root loan remains held through RETURN. The capability
    /// independently owns the value: a weak/member-only edge is insufficient.
    /// Span and variant have the same contract as `from_owner`. An escaping
    /// typed MAIN result may retain this capability, never just its raw Rc.
    pub unsafe fn from_local(
        owner: &'a Reference,
        local: &'a LocalFieldValue,
        span: *const u16,
        length: usize,
        variant: u32,
    ) -> Self {
        Self {
            owner,
            local,
            inline: Inline {
                span: Span { data: span, length },
            },
            variant,
            _loan: PhantomData,
            _thread: PhantomData,
        }
    }

    /// Borrows the copied value of a native i32/i64 result.
    /// No owning carrier is needed and zero remains a nonnull result loan.
    pub fn scalar64(value: i64, variant: u32) -> Self {
        Self {
            owner: std::ptr::null(),
            local: std::ptr::null(),
            inline: Inline { scalar: value },
            variant,
            _loan: PhantomData,
            _thread: PhantomData,
        }
    }

    /// Borrows this same live canonical payload carrier.
    ///
    /// # Safety
    /// The caller proves its actual K/V representation and original thread.
    /// No raw Reference clone may outlive the admitted loan or cross MAIN.
    /// A scalar has no owning Reference; that is independent of nullable value.
    pub unsafe fn reference(&self) -> Option<&'a Reference> {
        self.owner.as_ref()
    }

    /// Borrows the same MAIN owning capability for a typed result conversion.
    ///
    /// # Safety
    /// The complete admitted source stays held. A retained result keeps its
    /// declaring MAIN type's thread restrictions and original owning carrier;
    /// this is not permission to turn the borrowed Reference into a Send value.
    pub unsafe fn local_owner(&self) -> Option<&'a LocalFieldValue> {
        self.local.as_ref()
    }

    /// The actual declaring Native enum discriminator; never a Class identity.
    pub fn variant(&self) -> u32 {
        self.variant
    }

    /// Reads the actual copied scalar according to the same Native K/V.
    ///
    /// # Safety
    /// The canonical K/V binding selected the scalar field at issuance. The
    /// caller must not read an inactive union field or confuse zero with null.
    pub unsafe fn scalar(&self) -> i64 {
        self.inline.scalar
    }

    /// Borrows the exact original immutable UTF16 backing while it is retained.
    ///
    /// # Safety
    /// The caller's actual K/V contract proves a UTF16-bearing variant. Its
    /// whole owner and admission stay retained for this entire borrow.
    pub unsafe fn utf16(&self) -> &[u16] {
        let span = self.inline.span;
        if span.length == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(span.data, span.length)
        }
    }
}

/// A key hash at the original control point; output is written only on success.
pub type KeyHash = unsafe extern "C" fn(*const Borrowed<'_>, *mut i32) -> *mut c_void;
/// Receiver-directed equality of canonical inputs of the same Native K.
/// A null foreign input represents a null key. Failure transfers the original
/// owned error, with no catch, text reconstruction or false substitution.
pub type KeyEquals =
    unsafe extern "C" fn(*const Borrowed<'_>, *const Borrowed<'_>, bool, *mut bool) -> *mut c_void;

/// Key operations selected by the actual typed Map issuer.
/// UTF16 hashing stays in the shared Frame/Core owner rather than copying its
/// algorithm into APPs. Other callbacks are only the declaring type's thin
/// transport/actual hash and equality calls; no table algorithm crosses here.
#[repr(C)]
#[derive(Clone, Copy)]
pub enum KeyPlan {
    /// Canonical Utf16String owner and original immutable span.
    Utf16,
    /// A declared same-Native-K callback pair.
    Native(&'static KeyOps),
}

/// Same-V hash requested by an actual hashCode call, not by construction.
pub type ValueHash = unsafe extern "C" fn(*const Borrowed<'_>, *mut i32) -> *mut c_void;
/// Same-V receiver-directed equality requested by an actual comparison call.
pub type ValueEquals =
    unsafe extern "C" fn(*const Borrowed<'_>, *const Borrowed<'_>, bool, *mut bool) -> *mut c_void;
/// Receives the actual nullable UTF16 result after the original formatter ends.
pub type TextReceive = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void;
/// A same-K/V formatter requested by an actual text operation. It retains its
/// actual result/source to receive RETURN and forwards the receiver's failure.
pub type ValueText =
    unsafe extern "C" fn(*const Borrowed<'_>, *mut c_void, TextReceive) -> *mut c_void;

/// Value hash implementation required only by the corresponding Map method.
#[repr(C)]
#[derive(Clone, Copy)]
pub enum HashPlan {
    /// Original UTF16 value hash, provided by the same shared Core owner.
    Utf16,
    /// The actual declared Native V hash.
    Native(ValueHash),
}

/// Value comparison implementation required only by the corresponding method.
#[repr(C)]
#[derive(Clone, Copy)]
pub enum EqualsPlan {
    /// Same immutable UTF16 value comparison across Native adapters.
    Utf16,
    /// The actual same-V receiver-directed comparison.
    Native(ValueEquals),
}

/// Text implementation required only by the actual formatting method.
#[repr(C)]
#[derive(Clone, Copy)]
pub enum TextPlan {
    /// Original immutable UTF16 value loan; no String object is reconstructed.
    Utf16,
    /// The actual Native formatter, including a declaring owner's deep array visitor.
    Native(ValueText),
    /// Actual fixed Object[]; the shared Core deep renderer visits its live slots.
    ObjectArray(&'static ObjectArrayText),
}

/// One actual array slot's nullable input and its formatter, paired by the
/// declaring array owner. The receiver may retain the original owning input;
/// no borrowed MAIN Reference or field guard escapes this callback.
pub type ArrayTextReceive =
    unsafe extern "C" fn(*mut c_void, *const Input<'_>, *const TextPlan) -> *mut c_void;
/// Only the actual fixed-array operations used by Arrays.deepToString.
/// This is not a class/element registry or another array backing store.
#[repr(C)]
pub struct ObjectArrayText {
    length: unsafe extern "C" fn(*const Borrowed<'_>) -> usize,
    identity: unsafe extern "C" fn(*const Borrowed<'_>) -> usize,
    read: unsafe extern "C" fn(
        *const Borrowed<'_>,
        usize,
        *mut c_void,
        ArrayTextReceive,
    ) -> *mut c_void,
}
impl ObjectArrayText {
    /// Binds one real array owner, fixed length, live slots and actual identity.
    /// # Safety
    /// Callbacks accept that exact canonical array data. Identity is the same
    /// live array allocation, not a hash/table/transport header. `read` completes
    /// its original slot read and releases guards before exactly one nullable
    /// receive. Each nonnull input owns its real member independently (including
    /// MAIN source/root), and is paired with that member's original formatter.
    /// All source/member/result loans survive RETURN; errors pass unchanged.
    pub const unsafe fn new(
        length: unsafe extern "C" fn(*const Borrowed<'_>) -> usize,
        identity: unsafe extern "C" fn(*const Borrowed<'_>) -> usize,
        read: unsafe extern "C" fn(
            *const Borrowed<'_>,
            usize,
            *mut c_void,
            ArrayTextReceive,
        ) -> *mut c_void,
    ) -> Self {
        Self {
            length,
            identity,
            read,
        }
    }
    /// Reads this same declared array's fixed length.
    /// # Safety
    /// The complete actual array loan is admitted through RETURN.
    pub unsafe fn length(&self, array: &Borrowed<'_>) -> usize {
        (self.length)(array)
    }
    /// Reads the same retained actual array allocation identity.
    /// # Safety
    /// This is this table's positively declared array, held through comparison.
    pub unsafe fn identity(&self, array: &Borrowed<'_>) -> usize {
        (self.identity)(array)
    }
    /// Visits one current slot, preserving method/guard exit before receive.
    /// # Safety
    /// Array, original source and receiver stay live; no borrowed descriptor
    /// escapes. Any retained member keeps its actual original owning carrier.
    pub unsafe fn read(
        &self,
        array: &Borrowed<'_>,
        index: usize,
        context: *mut c_void,
        receive: ArrayTextReceive,
    ) -> *mut c_void {
        (self.read)(array, index, context, receive)
    }
}

/// Only the two operations required by key lookup in this container.
///
/// A table/function address is not a type discriminator. The typed issuer
/// proves both arguments follow the same Native K representation, including
/// when different APP/DSO adapters supply different instances of this table.
/// A real heterogeneous Native owner provides its exact enum/query bridge.
#[repr(C)]
pub struct KeyOps {
    hash: KeyHash,
    equals: KeyEquals,
}

impl KeyOps {
    /// Declares the original Native key operations, without registering a type.
    ///
    /// # Safety
    /// Both callbacks interpret exactly the same canonical K binding, preserve
    /// nullable equality, and return the original owned failure. They never
    /// unwind across C. Data guards end before callbacks and retirement.
    pub const unsafe fn new(hash: KeyHash, equals: KeyEquals) -> Self {
        Self { hash, equals }
    }

    /// Dispatches the original key hash on the admitted Native K loan.
    ///
    /// # Safety
    /// Key has this issuer's canonical K representation through RETURN and
    /// output is writable. No state/data guard spans this callback.
    pub unsafe fn hash(&self, key: &Borrowed<'_>, output: *mut i32) -> *mut c_void {
        (self.hash)(key, output)
    }

    /// Dispatches original receiver-directed equals with the same Native K.
    ///
    /// # Safety
    /// Both nonnull inputs have the issuer's canonical K representation and
    /// whole source/MAIN admission through RETURN; output is writable. No
    /// profile/function-address test may replace real value comparison.
    pub unsafe fn equals(
        &self,
        key: &Borrowed<'_>,
        foreign: Option<&Borrowed<'_>>,
        instance_shortcut: bool,
        output: *mut bool,
    ) -> *mut c_void {
        (self.equals)(
            key,
            foreign.map_or(std::ptr::null(), |value| value),
            instance_shortcut,
            output,
        )
    }
}

/// Receives one nullable same-V live result after the original get completes.
/// Original method/finally/monitor exit precedes this callback. The producer
/// keeps the actual result/member and full data loan until RETURN; the receiver
/// does not escape the view. Its owned failure is returned unchanged.
pub type Receive = unsafe extern "C" fn(*mut c_void, *const Borrowed<'_>) -> *mut c_void;
/// Original BiConsumer.accept with two nullable actual K/V result loans.
pub type Action =
    unsafe extern "C" fn(*mut c_void, *const Borrowed<'_>, *const Borrowed<'_>) -> *mut c_void;

/// The three real operations of a borrowed Map view with the same Native K/V.
/// Algorithms and state remain at that Map's original owner. A view is not a
/// global Object interface query or a declaration that other values are non-Map.
#[repr(C)]
pub struct MapReadOps {
    /// Original live size; output is written only on success.
    pub size: unsafe extern "C" fn(*const Reference, *mut i32) -> *mut c_void,
    /// Original containsKey for a canonical nullable same-K input.
    pub contains_key:
        unsafe extern "C" fn(*const Reference, *const Input<'_>, *mut bool) -> *mut c_void,
    /// Original get followed by exactly one complete nullable same-V loan.
    /// A failed get does not call receive; the receiver's error is not wrapped.
    pub get: unsafe extern "C" fn(
        *const Reference,
        *const Input<'_>,
        *mut c_void,
        Receive,
    ) -> *mut c_void,
}
/// Finite original Map capability, paired with its same actual receiver.
/// It is not a general Object/interface query or a Native class declaration.
#[repr(C)]
pub struct MapRead<'a> {
    owner: &'a Reference,
    operations: &'static MapReadOps,
    array_map: bool,
    _thread: PhantomData<Rc<()>>,
}
impl<'a> MapRead<'a> {
    /// Binds a real foreign Native Map implementation and canonical K/V.
    /// # Safety
    /// Owner and all three operations refer to that actual Map, independently
    /// of profile/function addresses. Its full actual source/MAIN admission
    /// stays held. An original Frame ArrayMap uses `array_map` instead, to
    /// preserve its real same-instance short circuit before size/get.
    pub unsafe fn foreign(owner: &'a Reference, operations: &'static MapReadOps) -> Self {
        Self {
            owner,
            operations,
            array_map: false,
            _thread: PhantomData,
        }
    }
    /// Binds the actual original Frame ArrayMap, not another Map/facade.
    /// # Safety
    /// The private typed ArrayMap constructor issued this same RawMap owner;
    /// operations accept its exact canonical K/V and obey the get loan rules.
    pub unsafe fn array_map(owner: &'a Reference, operations: &'static MapReadOps) -> Self {
        Self {
            owner,
            operations,
            array_map: true,
            _thread: PhantomData,
        }
    }
    /// Original same-live-allocation fact, only for a positively issued ArrayMap.
    /// # Safety
    /// Keep both Maps/source alive; this is not a type test or persistent ID.
    pub unsafe fn array_map_owner(&self) -> Option<&Reference> {
        self.array_map.then_some(self.owner)
    }
    /// Original live size.
    /// # Safety
    /// Owner/source stay held; output is writable only on success.
    pub unsafe fn size(&self, output: *mut i32) -> *mut c_void {
        (self.operations.size)(self.owner, output)
    }
    /// Original nullable containsKey of the same canonical K.
    /// # Safety
    /// Key and receiver/source remain live for this synchronous call.
    pub unsafe fn contains(&self, key: *const Input<'_>, output: *mut bool) -> *mut c_void {
        (self.operations.contains_key)(self.owner, key, output)
    }
    /// Original get fully completes, then receives its actual nullable V loan.
    /// # Safety
    /// Same canonical K/V, whole source and receiver lifetime; no view escapes.
    pub unsafe fn get(
        &self,
        key: *const Input<'_>,
        context: *mut c_void,
        receive: Receive,
    ) -> *mut c_void {
        (self.operations.get)(self.owner, key, context, receive)
    }
}

/// Exact contracts of the existing public ArrayMap API transports. Owner and
/// pure SDK both bind their real functions to these types at compile time.
pub mod api {
    use super::*;
    /// Capacity constructor.
    pub type New = unsafe extern "C" fn(i32, KeyPlan, *mut Reference) -> *mut c_void;
    /// Scalar size.
    pub type Size = unsafe extern "C" fn(*const Reference, *mut i32) -> *mut c_void;
    /// State-only clear.
    pub type Clear = unsafe extern "C" fn(*const Reference) -> *mut c_void;
    /// Capacity reservation.
    pub type Ensure = unsafe extern "C" fn(*const Reference, i32) -> *mut c_void;
    /// Nullable key getter/removal.
    pub type Get = unsafe extern "C" fn(
        *const Reference,
        *const Input<'_>,
        *mut c_void,
        Receive,
    ) -> *mut c_void;
    /// Nullable key/value insertion.
    pub type Put = unsafe extern "C" fn(
        *const Reference,
        *const Input<'_>,
        *const Input<'_>,
        *mut c_void,
        Receive,
    ) -> *mut c_void;
    /// Nullable key membership.
    pub type Contains =
        unsafe extern "C" fn(*const Reference, *const Input<'_>, *mut bool) -> *mut c_void;
    /// Indexed key/value getter/removal.
    pub type At = unsafe extern "C" fn(*const Reference, i32, *mut c_void, Receive) -> *mut c_void;
    /// Indexed value replacement.
    pub type SetValue = unsafe extern "C" fn(
        *const Reference,
        i32,
        *const Input<'_>,
        *mut c_void,
        Receive,
    ) -> *mut c_void;
    /// Borrowed UTF16 query getter/removal.
    pub type StringGet = unsafe extern "C" fn(
        *const Reference,
        *const u16,
        usize,
        *mut c_void,
        Receive,
    ) -> *mut c_void;
    /// Real ArrayMap or Map-overload copy operation.
    pub type PutAll = unsafe extern "C" fn(*const Reference, *const Reference) -> *mut c_void;
    /// Actual same-domain Map comparison.
    pub type Equals = unsafe extern "C" fn(
        *const Reference,
        *const MapRead<'_>,
        EqualsPlan,
        *mut bool,
    ) -> *mut c_void;
    /// Cached key hashes plus actual value hashes.
    pub type Hash = unsafe extern "C" fn(*const Reference, HashPlan, *mut i32) -> *mut c_void;
    /// Original formatting operation.
    pub type Text = unsafe extern "C" fn(
        *const Reference,
        TextPlan,
        TextPlan,
        *mut c_void,
        TextReceive,
    ) -> *mut c_void;
    /// Original nullable action callback.
    pub type ForEach =
        unsafe extern "C" fn(*const Reference, *mut c_void, Option<Action>) -> *mut c_void;
    /// Existing keySet().toArray() transport.
    pub type ToArray = unsafe extern "C" fn(
        *const Reference,
        *mut c_void,
        unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void,
        Receive,
    ) -> *mut c_void;
}
