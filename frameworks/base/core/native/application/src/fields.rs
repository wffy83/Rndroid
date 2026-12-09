// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow lifetime transport left after the View field engine was removed.
//! Objects own their data in Rust fields; these types only carry an explicit
//! hold (SourceLease) or a pure physical capture across a crate/ABI boundary.
use crate::{Reference, SharedReference};
pub use crate::SourceLease;
use std::ffi::c_void;

/// Original component kind that can issue an inward listener capture.
pub enum ComponentPayloadKind {
    /// Metadata issued by the original View allocation.
    View,
    /// Metadata issued by the original Activity constructor.
    Activity,
}

/// The original component's weak metadata for physical listener capture.
pub struct ComponentPayloadSource {
    kind: ComponentPayloadKind,
    object: SharedReference,
}

impl ComponentPayloadSource {
    /// Pairs the weak capture with its original Android owner.
    ///
    /// # Safety
    /// The referenced allocation must be the original View or Activity capture
    /// metadata, matching `kind`. It must be valid for a transport-thread capture.
    pub unsafe fn from_owner(kind: ComponentPayloadKind, object: SharedReference) -> Self {
        Self { kind, object }
    }

    /// Passes the certified kind and metadata together to an API adapter.
    pub fn into_parts(self) -> (ComponentPayloadKind, SharedReference) {
        (self.kind, self.object)
    }
}

/// Scalar result of a pure physical capture. It is NOT weak-key expiry: a
/// SharedPreferences key can be live while one required target fails capture.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PayloadCaptureStatus {
    /// SAME target and its required original component/code are captured.
    Captured = 0,
    /// The requested weak target itself has physically retired.
    TargetRetired = 1,
    /// Original constructor has not paired this physical Context facet.
    Unpaired = 2,
    /// A non-null required original target/Context/component capture was lost.
    RequiredContextRetired = 3,
    /// Physical output allocation failed before source completion.
    OutOfMemory = 4,
    /// The metadata was not issued by this same original Framework owner.
    InvalidIssuer = 5,
}
impl PayloadCaptureStatus {
    /// Decode only the explicit native capture status domain.
    pub fn from_raw(raw: u32) -> Self {
        match raw { 0 => Self::Captured, 1 => Self::TargetRetired, 2 => Self::Unpaired,
            3 => Self::RequiredContextRetired, 4 => Self::OutOfMemory, _ => Self::InvalidIssuer }
    }
}

/// Move-only same-target physical capture inside Framework Rust owners only.
/// APP registration declares constructor-issued weak metadata; this value NEVER
/// crosses an APP C ABI. Prefs engine stores it opaque, original owners decode it.
/// It is not a callable Android source until complete_source succeeds.
pub struct PhysicalPayloadPin {
    data: *mut c_void,
    complete_source: Option<unsafe fn(*mut c_void, *mut Reference) -> *mut c_void>,
    release: Option<unsafe fn(*mut c_void)>,
}
unsafe impl Send for PhysicalPayloadPin {}
unsafe impl Sync for PhysicalPayloadPin {}
impl PhysicalPayloadPin {
    /// Writable absent output before the original capture call.
    pub fn absent() -> Self { Self { data: std::ptr::null_mut(), complete_source: None, release: None } }
    /// # Safety
    /// SAME resident Frame allocating issuer. Its unique data pins actual
    /// target+original Actor/code without Fields or APP object borrowing.
    /// complete consumes data on success AND failure; release consumes it.
    pub unsafe fn from_raw(data: *mut c_void,
        complete_source: unsafe fn(*mut c_void, *mut Reference) -> *mut c_void,
        release: unsafe fn(*mut c_void)) -> Self {
        Self { data, complete_source: Some(complete_source), release: Some(release) }
    }
    /// # Safety
    /// SAME resident Frame issuer transfers an incomplete physical capture.
    /// The enclosing status MUST be non-Captured. It cannot be completed; its
    /// original allocation is released only after the original key lock ends.
    pub unsafe fn from_partial(data: *mut c_void, release: unsafe fn(*mut c_void)) -> Self {
        Self { data, complete_source: None, release: Some(release) }
    }
    /// Whether the owner transferred a physical/partial capture record.
    /// An error status may still own a partial record: move it outside locks.
    pub fn is_present(&self) -> bool { !self.data.is_null() }
    /// Complete the SAME capture outside original storage/key-snapshot locks.
    /// # Safety
    /// Capture status was Captured, output is writable/uninitialized, original
    /// caller/thread permissions hold. No Weak/current-target lookup is repeated.
    /// Nonnull transfers original CF; null initializes one complete source.
    pub unsafe fn complete_into(mut self, output: *mut Reference) -> *mut c_void {
        let complete = self.complete_source.take().expect("captured physical source has completion");
        let data = std::mem::replace(&mut self.data, std::ptr::null_mut());
        self.release = None;
        complete(data, output)
    }
}
impl Drop for PhysicalPayloadPin {
    fn drop(&mut self) {
        if !self.data.is_null() {
            if let Some(release) = self.release.take() { unsafe { release(self.data); } }
        }
    }
}
/// Result moved intact out of a physical capture point, including errors and
/// partial records. Dropping any record/last target is outside original locks.
pub struct PayloadCapture {
    /// Capture result, independent of actual weak-listener-key liveness.
    pub status: PayloadCaptureStatus,
    /// Unique opaque physical or partial pins, never a complete source.
    pub pin: PhysicalPayloadPin,
}

/// The Frame operation that wraps self-owned APP data in its MAIN carrier.
/// Issued once with the Application constructor; it holds no declaration.
pub type LocalValueIssue = unsafe extern "C" fn(*const Reference, *mut crate::LocalFieldValue) -> *mut c_void;

/// One explicitly captured receiver of a callback: the captured object is an
/// owner-certified lifetime reference. Object access stays on the original thread.
#[derive(Clone)]
pub struct ReceiverReceipt { receiver: usize, object: SharedReference }
impl ReceiverReceipt {
    /// Record the actual object captured by this callback.
    /// # Safety
    /// `object` owns the same allocation named by `receiver`.
    pub unsafe fn captured(receiver: usize, object: SharedReference) -> Self { Self { receiver, object } }
}
/// A callback's explicit hold plus the receivers it captured.
#[derive(Clone)]
pub struct CallbackSource { source: crate::SourceLease, receivers: Vec<ReceiverReceipt> }
impl CallbackSource {
    /// Retain a hold already taken at the callback's acceptance.
    /// # Safety
    /// The source owns the captured receiver/enclosing objects named by every receipt.
    pub unsafe fn new(source: crate::SourceLease, receivers: Vec<ReceiverReceipt>) -> Self {
        Self { source, receivers }
    }
    /// Split this hold and its capture associations.
    pub fn into_parts(self) -> (crate::SourceLease, Vec<ReceiverReceipt>) { (self.source, self.receivers) }
    /// Same hold, for an outward or failure guard.
    pub fn source(&self) -> &crate::SourceLease { &self.source }
}
/// Synchronous borrow of one callback entry and its captured receivers.
pub struct CallbackBorrow<'a> { target: usize, source: crate::SourceLease, receivers: &'a [ReceiverReceipt],
    _operation: std::marker::PhantomData<std::rc::Rc<()>> }
impl<'a> CallbackBorrow<'a> {
    /// Bind the chosen callback entry to receipts held by `guard`.
    /// # Safety
    /// `target` is that entry; `guard` owns it and these captures through RETURN.
    pub unsafe fn from_guard(target: usize, guard: &crate::SourceLease, receivers: &'a [ReceiverReceipt]) -> Self {
        Self { target, source: guard.clone(), receivers, _operation: std::marker::PhantomData }
    }
    /// Bind this callback to its already accepted hold.
    /// # Safety
    /// `target` and `source` are the same callback entry.
    pub unsafe fn from_source(target: usize, source: &'a CallbackSource) -> Self {
        Self { target, source: source.source.clone(), receivers: &source.receivers, _operation: std::marker::PhantomData }
    }
    /// Check the actual callback allocation before using any receiver receipt.
    pub fn matches(&self, target: usize) -> bool { self.target == target }
    /// Borrow one explicitly captured object for this same callback.
    /// # Safety
    /// Access remains on the original owner; no result becomes an independent SDK return.
    pub unsafe fn receiver(&self, target: usize, receiver: usize) -> Option<(Reference, SourceLease)> {
        if !self.matches(target) { return None; }
        self.receivers.iter().find(|receipt| receipt.receiver == receiver)
            .map(|receipt| (receipt.object.clone().into_reference(), self.source.clone()))
    }
    /// This callback's held guard, for a CF or outward acceptance.
    pub fn source(&self) -> crate::SourceLease { self.source.clone() }
}
