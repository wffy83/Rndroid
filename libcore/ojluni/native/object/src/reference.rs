// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor-issued original Object capabilities. This module is pure SDK
//! data and synchronous dispatch: no object allocation, registry or class engine.
//! Only the real producer binds its same Reference to its resident static class
//! operations. The declaration is transported intact through every alias.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, marker::PhantomData};

/// Receives the original nullable UTF-16 toString result synchronously.
pub type TextReceive = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void;
/// Original receiver-directed hashCode or System.identityHashCode.
pub type ObjectHash = unsafe extern "C" fn(*const BorrowedObject<'_>, *mut i32) -> *mut c_void;
/// Same live original allocation fact; never a value hash or metadata address.
pub type ObjectIdentity = unsafe extern "C" fn(*const BorrowedObject<'_>) -> usize;
/// Original equals; null/foreign input retains its positive class declaration.
pub type ObjectEquals = unsafe extern "C" fn(*const BorrowedObject<'_>, *const BorrowedObject<'_>, *mut bool) -> *mut c_void;
/// The original nullable operand of Comparable.compareTo. Text retains its
/// own CharSequence issuer and is borrowed for the synchronous call.
#[repr(C)]
pub enum ComparableOperand<'a> {
    /// The original null argument.
    Null,
    /// The original object's class declaration and receiver.
    Object(&'a BorrowedObject<'a>),
    /// A CharSequence reference from the text SDK.
    Text(&'a Reference),
}

impl<'a> ComparableOperand<'a> {
    /// Admits a nullable operand of the given final class before its owner reads it.
    pub fn nullable_class(&self, class: &'static ObjectMethods)
        -> Result<Option<&'a BorrowedObject<'a>>, CallbackFailure> {
        match *self {
            Self::Null => Ok(None),
            Self::Object(object) if object.is_class(class) => Ok(Some(object)),
            Self::Object(object) => Err(object.class_cast_failure(class.class_name.name())),
            Self::Text(_) => Err(native_throwable_sdk::class_cast_message(None)),
        }
    }
}

/// The declaring class's virtual Comparable.compareTo call and original failure.
pub type ObjectCompare = unsafe extern "C" fn(*const BorrowedObject<'_>, &ComparableOperand<'_>, *mut i32) -> *mut c_void;
/// Actual virtual toString, including null and the original throw completion.
/// Complete the original method/finally/monitor exit before receive; retain its
/// actual result and whole source through receive RETURN. Receiver failure is
/// unchanged. Do not defer original method business until after the receiver.
pub type ObjectText = unsafe extern "C" fn(*const BorrowedObject<'_>, *mut c_void, TextReceive) -> *mut c_void;
/// Current whole-image ABI for Integer.valueOf(int) and UserHandle.of(int).
/// Both constructor/SDK sides bind this same type; old Reference-only outputs
/// are unsupported and must never be loaded with a new provider (or vice versa).
pub type IntObjectConstructor = unsafe extern "C" fn(i32, *mut Object) -> *mut c_void;
/// Current whole-image ABI for Long.valueOf(long), with the SAME owned output.
pub type LongObjectConstructor = unsafe extern "C" fn(i64, *mut Object) -> *mut c_void;

/// One synchronous nullable Map.get result. The actual value/member/source and
/// original thread admission cover this callback's entire RETURN. The view
/// cannot escape; failure transfers one unchanged original owned CF.
pub type MapReceive = unsafe extern "C" fn(*mut c_void, *const BorrowedObject<'_>) -> *mut c_void;
/// Only the java.util.Map operations required by the actual Map.equals caller.
/// State, monitor, algorithm and overrides stay in the declaring Map owner.
#[repr(C)]
pub struct MapMethods {
    /// Original size, after completing its normal finally/monitor boundary.
    pub size: unsafe extern "C" fn(*const BorrowedObject<'_>, *mut i32) -> *mut c_void,
    /// Original containsKey, including a null key and original failure.
    pub contains_key: unsafe extern "C" fn(*const BorrowedObject<'_>, *const BorrowedObject<'_>, *mut bool) -> *mut c_void,
    /// Complete original get FIRST (including finally/monitor exit), then call
    /// receive exactly once with its nullable result. No field data loan spans
    /// receive; the complete result/source stays held to receive RETURN. MAIN
    /// stays a synchronous same-thread borrow, never a resident Send object.
    /// A get failure invokes no receiver; receiver failure is passed unchanged.
    pub get: unsafe extern "C" fn(*const BorrowedObject<'_>, *const BorrowedObject<'_>, *mut c_void, MapReceive) -> *mut c_void,
}
/// Positive original class facts; there is no unknown/default-false branch.
#[repr(C)]
#[derive(Clone,Copy)]
pub enum MapMembership {
    /// Its actual original class is known not to implement java.util.Map.
    NonMap,
    /// Its real Map owner supplies these original virtual operations.
    Map(&'static MapMethods),
}

/// Actual immutable ART PrettyDescriptor text supplied by that original owner,
/// solely for cast messages, never a class-admission test. Ordinary class names
/// match their binary names; arrays use e.g. int[] or java.lang.String[].
/// Default Object.toString still takes the actual binary name from its owner
/// through default_to_string; this cast display must not replace that name.
#[repr(C)]
pub struct ClassName { data: *const u8, length: usize }
// The only safe constructor captures immutable process-resident UTF-8 literals.
unsafe impl Send for ClassName {}
unsafe impl Sync for ClassName {}
impl ClassName {
    /// Captures the original class's static cast display without copying it.
    pub const fn new(name: &'static str) -> Self { Self { data: name.as_ptr(), length: name.len() } }
    /// Same resident declaration's valid UTF-8, for text only.
    pub fn name(&self) -> &'static str {
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.data, self.length)) }
    }
}

/// One immutable, nonzero static row in the real class owner. Its distinct
/// static allocation is that owner's positive class witness, not an inferred
/// function/vtable address. Final classes admit this exact row before typed
/// access; a real subclass owner must explicitly supply any inherited facts.
#[repr(C)]
pub struct ObjectMethods {
    /// Original ART cast display only; not the binary name for default toString
    /// and never a substitute for positive row admission.
    pub class_name: ClassName,
    /// Actual Map/NonMap fact from this class's real declaration.
    pub map: MapMembership,
    /// Original virtual hashCode.
    pub hash_code: ObjectHash,
    /// Original System.identityHashCode using the same object's persistent slot.
    pub identity_hash_code: ObjectHash,
    /// Read-only same-live-allocation identity.
    pub identity: ObjectIdentity,
    /// Actual virtual equals, with positively declared nullable foreign receiver.
    pub equals: ObjectEquals,
    /// Actual virtual nullable toString.
    pub to_string: ObjectText,
    /// The actual class's Comparable override, when the class implements Comparable.
    pub compare_to: Option<ObjectCompare>,
}

/// reference / member / same actual original allocation / final Object release;
/// methods / resident immutable declaration / that class's original operations /
/// covers every operation and final Reference release. There is no extra heap
/// envelope, instance state or identity allocation in this SDK carrier.
#[repr(C)]
#[derive(Clone)]
pub struct Object {
    reference: SharedReference,
    methods: &'static ObjectMethods,
}
impl Object {
    /// Transfers the original producer's existing reference and class facts.
    /// # Safety
    /// Reference owns the SAME object interpreted by methods. The distinct
    /// static row and code are resident through every alias and release return;
    /// The reference supports off-thread retain and release, and methods must
    /// admit their own original thread contract before accessing the payload.
    /// Methods neither unwind nor retain a synchronous borrowed view.
    pub unsafe fn from_owner(reference: Reference, methods: &'static ObjectMethods) -> Self {
        Self { reference: unsafe { SharedReference::from_owned(reference) }, methods }
    }
    /// Borrows this same original object without cloning a field or allocating.
    pub fn borrow(&self) -> BorrowedObject<'_> {
        BorrowedObject { reference: self.reference.as_reference(), methods: self.methods, _loan: PhantomData }
    }
    /// Same reference for existing APIs that require only original lifetime.
    pub fn reference(&self) -> &Reference { self.reference.as_reference() }
    /// Consumes only this metadata carrier, preserving the original reference.
    pub fn into_reference(self) -> Reference { self.reference.into_reference() }
    /// Original virtual hashCode at this call's control point.
    pub fn hash_code(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        complete(unsafe { (self.methods.hash_code)(&self.borrow(), &mut output) })?;
        Ok(output)
    }
    /// Shared issuer on the actual object's one persistent identity-hash slot.
    pub fn identity_hash_code(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        complete(unsafe { (self.methods.identity_hash_code)(&self.borrow(), &mut output) })?;
        Ok(output)
    }
    /// Same live allocation identity without mutation, allocation or virtual code.
    pub fn identity(&self) -> usize { unsafe { (self.methods.identity)(&self.borrow()) } }
    /// Actual equals receives the other object's preserved immutable class fact.
    pub fn equals(&self, other: Option<&Object>) -> Result<bool, CallbackFailure> {
        let other = other.map(Object::borrow);
        let mut output = false;
        complete(unsafe { (self.methods.equals)(&self.borrow(),
            other.as_ref().map_or(std::ptr::null(), |other| other), &mut output) })?;
        Ok(output)
    }
}

/// Synchronous original receiver + positive class declaration. Safe code can
/// obtain this only from an existing Object; it cannot detach/rebind the pair.
#[repr(C)]
pub struct BorrowedObject<'a> {
    reference: *const Reference,
    methods: *const ObjectMethods,
    _loan: PhantomData<&'a Object>,
}
impl<'a> BorrowedObject<'a> {
    /// Binds a synchronous original owner-validated resident or MAIN loan.
    /// # Safety
    /// The actual object and resident methods belong to this same class. MAIN
    /// callers first validate the original thread through their real member
    /// capability and retain that complete loan through operation RETURN.
    /// No field data borrow may span the virtual call; the view cannot escape.
    pub unsafe fn from_owner(reference: &'a Reference, methods: &'static ObjectMethods) -> Self {
        Self { reference, methods, _loan: PhantomData }
    }
    /// Read the same original receiver within its validated whole-source loan.
    /// # Safety
    /// The original thread/ownership admission still holds. In particular MAIN
    /// references cannot be cloned into a resident/Send Object or retained past
    /// the member loan. Only the matching class may read its concrete payload.
    pub unsafe fn reference(&self) -> &Reference { &*self.reference }
    /// Its real class's resident operations, without a dispatch/type registry.
    pub fn methods(&self) -> &'static ObjectMethods { unsafe { &*self.methods } }
    /// Positive final-class admission BEFORE any concrete payload access.
    /// Compare the distinct original static declaration, never function pointers
    /// or Reference.data contents from an unknown class.
    pub fn is_class(&self, original: &'static ObjectMethods) -> bool {
        std::ptr::eq(self.methods, original)
    }
    /// Only an explicitly declared actual Map acquires the finite Map view.
    /// Known NonMap returns none; no class-name/interface lookup occurs.
    pub fn as_map(&self)->Option<BorrowedMap<'_>>{
        match self.methods().map{
            MapMembership::NonMap=>None,
            MapMembership::Map(methods)=>Some(BorrowedMap{object:self,methods}),
        }
    }
    /// Dispatches to the original Comparable implementation on this receiver.
    pub fn compare_to(&self, other: &ComparableOperand<'_>) -> Result<i32, CallbackFailure> {
        let compare = self.methods().compare_to
            .ok_or_else(|| self.class_cast_failure("java.lang.Comparable"))?;
        let mut output = 0;
        complete(unsafe { compare(self, other, &mut output) })?;
        Ok(output)
    }
    /// Original explicit-cast failure after positive admission of a different
    /// actual class. ART common_throws.cc uses these two PrettyDescriptor texts;
    /// target is the destination owner's actual cast display, not a descriptor.
    /// The names are never consulted to choose a class or catch category.
    pub fn class_cast_failure(&self, target: &'static str) -> CallbackFailure {
        let actual = self.methods().class_name.name();
        let mut message = Vec::new();
        let separator = " cannot be cast to ";
        let length = actual.encode_utf16().count().saturating_add(separator.len())
            .saturating_add(target.encode_utf16().count());
        if message.try_reserve_exact(length).is_err() {
            return native_throwable_sdk::out_of_memory_failure();
        }
        message.extend(actual.encode_utf16());
        message.extend(separator.encode_utf16());
        message.extend(target.encode_utf16());
        native_throwable_sdk::class_cast_message(Some(&message))
    }
}
/// Synchronous view of the SAME original Map. It retains no receiver and cannot
/// outlive the underlying complete Object/member/thread loan.
pub struct BorrowedMap<'a>{object:&'a BorrowedObject<'a>,methods:&'static MapMethods}
impl BorrowedMap<'_>{
    /// The same source object, never a new wrapper allocation or class identity.
    pub fn object(&self)->&BorrowedObject<'_>{self.object}
    /// Original Map.size virtual.
    pub fn size(&self)->Result<i32,CallbackFailure>{
        let mut output=0;complete(unsafe{(self.methods.size)(self.object,&mut output)})?;Ok(output)
    }
    /// Original Map.containsKey, after all prior caller operations have returned.
    pub fn contains_key(&self,key:Option<&BorrowedObject<'_>>)->Result<bool,CallbackFailure>{
        let mut output=false;complete(unsafe{(self.methods.contains_key)(self.object,
            key.map_or(std::ptr::null(),|key|key),&mut output)})?;Ok(output)
    }
    /// Original get with a scoped nullable result; never forces MAIN to Send.
    /// # Safety
    /// Context/receiver remain valid through RETURN, never unwind or let the
    /// synchronous value view escape. Original MAIN thread/member admission and
    /// supplying code cover all nested virtual calls and retirement.
    pub unsafe fn get(&self,key:Option<&BorrowedObject<'_>>,context:*mut c_void,
        receive:MapReceive)->Result<(),CallbackFailure>{
        complete((self.methods.get)(self.object,key.map_or(std::ptr::null(),|key|key),context,receive))
    }
}
fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
