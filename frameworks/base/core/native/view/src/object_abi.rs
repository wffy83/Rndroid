// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Ownership facets of an original View API result, not another View object.
//! The resident owner issues these only with its constructor/findViewById return.
use native_application_abi::{Reference, SharedReference};
use std::{ffi::c_void, marker::PhantomData, rc::Rc};

/// A View SDK capability on its hierarchy thread. An operation-table argument
/// borrows the original receiver and cannot outlive that callback's scope.
#[repr(transparent)]
#[derive(Clone)]
pub struct View<'source>(pub(crate) Reference, PhantomData<(&'source (), Rc<()>)>);

impl<'source> View<'source> {
    pub(crate) fn issue<T: ?Sized>(reference: Reference, _scope: &'source T) -> Self {
        Self(reference, PhantomData)
    }

    /// Borrows this same owner-issued View for an existing SDK operation.
    pub fn as_reference(&self) -> &Reference { &self.0 }
}
/// Synchronous borrowed declaration facts of the original Context. Independent
/// retained source outputs are taken only by the actual paired SDK collector.
pub type ContextClassReceive=unsafe extern "C" fn(*mut c_void,*const u16,usize,bool,
    *const Reference,Option<unsafe extern "C" fn(*const c_void,bool,*mut bool,*mut Reference)->*mut c_void>,
    *const Reference,usize)->*mut c_void;
/// Language metadata on this constructor argument, not a new Android getter.
pub type ContextClassProject=unsafe extern "C" fn(*const ConstructorContext,*mut c_void,ContextClassReceive)->*mut c_void;

/// Same Context argument with the declaring owner's constructor facet. This
/// projection is pure language metadata, not a second Context or class loader.
/// Retire projection metadata before the original argument's object retention.
#[repr(C)]
#[derive(Clone)]
pub struct ConstructorContext {
    /// Resident projection of the same Activity/themed/ContextImpl object.
    pub(crate) projection: SharedReference,
    /// The actual original Context argument, never a copied constructor default.
    pub(crate) object: SharedReference,
    /// Owner-issued finite actual class/ancestry and inward component metadata.
    pub(crate) class_metadata:ContextClassProject,
    _constructor_thread: PhantomData<Rc<()>>,
}

impl ConstructorContext {
    /// Adopts the original constructor's paired receiver and class projection.
    ///
    /// # Safety
    /// Both leases and the callback must be from the same Framework issuer for
    /// this constructor Context. The issuing image stays live through release.
    pub unsafe fn from_owner_parts(
        projection: SharedReference,
        object: SharedReference,
        class_metadata: ContextClassProject,
    ) -> Self {
        Self { projection, object, class_metadata, _constructor_thread: PhantomData }
    }

    /// Transfers an original constructor result to its paired SDK receiver.
    ///
    pub fn into_owner_parts(self) -> (SharedReference, SharedReference, ContextClassProject) {
        (self.projection, self.object, self.class_metadata)
    }
}

/// Owned immutable WindowInsets issued by the original Framework allocation.
#[repr(transparent)]
#[derive(Clone)]
pub struct WindowInsetsValue(Reference);

impl WindowInsetsValue {
    /// Transfers the actual producer's WindowInsets object.
    ///
    /// # Safety
    /// Only the original WindowInsets issuer or an SDK retaining that exact
    /// object can create this value.
    pub unsafe fn from_owner(reference: Reference) -> Self { Self(reference) }

    /// The same owner-issued lease for a synchronous operation.
    pub fn as_reference(&self) -> &Reference { &self.0 }

    /// Transfers the same owner-issued lease.
    pub fn into_reference(self) -> Reference { self.0 }
}

/// Retains the original LayoutParams on its hierarchy thread.
#[repr(transparent)]
#[derive(Clone)]
pub struct LayoutParams(pub(super) Reference);

impl LayoutParams {
    /// Borrows the same retained object for an SDK operation.
    pub fn as_reference(&self) -> &Reference { &self.0 }
}

/// Same actual View retained by an inward field in its original enclosing graph.
/// A caller cannot manufacture this from a raw APP object or a naked pointer.
#[repr(C)]
#[derive(Clone)]
pub struct Member {
    /// One resident original ViewBinding retention, without an outward self-context ring.
    pub(crate) object: native_application_abi::SharedReference,
    /// Allocation identity for same-object metadata, never a Java identityHashCode.
    pub(crate) identity: usize,
    /// Root the original object on its current UI owner.
    pub(crate) root: unsafe extern "C" fn(*const c_void, *mut Object) -> *mut c_void,
    /// Validate the original attached or detached UI owner without rooting the View.
    pub(crate) check_owner: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    /// Complete or abandon the pending detached tree.
    pub(crate) finish_handoff: unsafe extern "C" fn(*const c_void, bool) -> *mut c_void,
    /// Original weak self/back-reference to this SAME allocation, not a weak public root.
    pub(crate) weaken: unsafe extern "C" fn(*const c_void, *mut Weak) -> *mut c_void,
    /// Resident constructor-issued instanceof ViewGroup fact of this SAME
    /// complete allocation, not a requested XML/class name or child-count probe.
    pub(crate) is_view_group:bool,
    /// Same complete allocation's actual TextView superclass, not an XML name.
    pub(crate) is_text_view:bool,
    /// Constructor-issued Button ancestry of this same complete allocation.
    pub(crate) is_button:bool,
    /// SDK-only proof that the paired wrapper has a declaring Rust type.
    pub(crate) typed: bool,
    /// Address of this SAME member's immutable runtime UTF-16 name. Its retained
    /// ViewBinding owns those bytes through object release. This resident fact
    /// transports no APP payload or UI permission, like allocation identity.
    pub(crate) class_name_address: usize,
    /// UTF-16 units at class_name_address, with no terminator.
    pub(crate) class_name_length: usize,
}

/// Native metadata for an original inward self/back-edge. It owns no View or APP.
#[repr(C)]
#[derive(Clone)]
pub struct Weak {
    /// Resident Weak<View> allocation; all APP code remains opaque to this metadata.
    pub(crate) object: native_application_abi::SharedReference,
    /// Same constructor/find-result allocation identity as Member.identity.
    pub(crate) identity: usize,
    /// Root the original object or report a retired or wrong-thread receiver.
    pub(crate) root: unsafe extern "C" fn(*const c_void, *mut Object) -> *mut c_void,
    /// Immutable same-allocation base fact copied by its original weak projection.
    pub(crate) is_view_group:bool,
    /// Immutable same-allocation TextView ancestry from the constructor issuer.
    pub(crate) is_text_view:bool,
    /// Immutable same-allocation Button ancestry from that same issuer.
    pub(crate) is_button:bool,
    /// SDK-only proof that the paired wrapper has a declaring Rust type.
    pub(crate) typed: bool,
    /// Resident weak-allocation liveness only; never acquires View/APP sources
    /// or invokes a declaring payload. Original weak-key algorithms use this.
    pub(crate) is_alive:unsafe extern "C" fn(*const c_void)->bool,
    /// Project member metadata from this exact already accepted receiver.
    pub(crate) same_source: unsafe extern "C" fn(*const c_void, *const Reference, *mut Object) -> *mut c_void,
}

/// Original outward API result plus the same object's inward member projection.
/// Drop the member metadata BEFORE the outward object/context/code lease.
#[repr(C)]
pub struct Object {
    /// Same complete allocation, not a second superclass or a copied field graph.
    pub(crate) member: Member,
    /// Optional declaring APP class facet. Its opaque lease is RESIDENT Frame;
    /// it never directly transports/clones/drops a foreign main-local Rc.
    pub(crate) declaring_class: ClassFacet,
    /// One ordinary original outward View API reference.
    pub(crate) object: Reference,
}

/// A freshly inflated View tree awaiting its one owner-thread handoff.
#[repr(C)]
pub struct TransferredView {
    pub(super) member: Member,
    pub(super) declaring_class: ClassFacet,
    pub(super) object: SharedReference,
    // Keep the original XML parent alive through receipt or abandonment.
    pub(super) _inflater_parent: TransferParent,
    pub(super) received: bool,
}

#[repr(C)]
#[allow(dead_code)] // Constructed by Framework and received by the SDK over FFI.
pub(super) enum TransferParent {
    Absent,
    Present(SharedReference),
}

impl Drop for TransferredView {
    fn drop(&mut self) {
        if !self.received {
            // Abandonment retires the pending fields without entering the destination Looper.
            unsafe { (self.member.finish_handoff)(self.member.object.as_ptr(), false) };
        }
    }
}


/// Same View allocation's declaring-class metadata, not a second Android object.
#[repr(C)]
pub(crate) struct ClassFacet {
    /// Null has no declaring APP class and all three operations are absent.
    pub(crate) data: *const c_void,
    /// Resident Arc operation only; no APP retain executes during transport.
    pub(crate) retain: Option<unsafe extern "C" fn(*const c_void)>,
    /// Resident Arc retirement; main-local APP release returns before image retirement.
    pub(crate) release: Option<unsafe extern "C" fn(*const c_void)>,
    /// Actual same-class APP facet for a synchronous owner-only cast/use.
    pub(crate) project: Option<unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void>,
    /// Opaque declaration identity copied without touching the local payload.
    pub(crate) sdk_class_identity: usize,
    /// Optional APP interface table, opaque to Framework.
    pub(super) interfaces: InterfaceFacet,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct InterfaceFacet {
    pub(super) identity: usize,
    pub(super) table: *const c_void,
}

impl InterfaceFacet {
    pub(super) const EMPTY: Self = Self { identity: 0, table: std::ptr::null() };
}

// The table is immutable and stays in the declaring image. Transport copies
// its address. Only a matching SDK interface may borrow it through a View.
unsafe impl Send for InterfaceFacet {}
unsafe impl Sync for InterfaceFacet {}
unsafe impl Send for ClassFacet {}
unsafe impl Sync for ClassFacet {}
impl Clone for ClassFacet {
    fn clone(&self)->Self {
        if let Some(retain)=self.retain {unsafe{retain(self.data);}}
        Self{data:self.data,retain:self.retain,release:self.release,project:self.project,
            sdk_class_identity:self.sdk_class_identity,interfaces:self.interfaces}
    }
}
impl Drop for ClassFacet {
    fn drop(&mut self) {
        if let Some(release) = self.release { unsafe { release(self.data); } }
    }
}
