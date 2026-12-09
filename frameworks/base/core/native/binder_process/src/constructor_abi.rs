// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless C representation of Binder construction, attachInterface metadata and onTransact.
use std::{ffi::c_void, sync::atomic::AtomicU8};

/// Provenance of a Reference's data layout. Built-in values are shared across SDK images.
/// An APP declaration uses the identity of its own static class data.
#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ReferenceClass(usize);

impl ReferenceClass {
    const OPAQUE: Self = Self(0);
    /// Issued for the key event representation.
    pub const KEY_EVENT: Self = Self(1);
    /// Issued for the recent task info representation.
    pub const RECENT_TASK_INFO: Self = Self(3);
    /// Issued for the bundle representation.
    pub const BUNDLE: Self = Self(5);
    /// Issued for the window manager service representation.
    pub const WINDOW_MANAGER_SERVICE: Self = Self(7);
    /// Issued for the metrics logger representation.
    pub const METRICS_LOGGER: Self = Self(9);
    /// Issued for the activity base representation.
    pub const ACTIVITY_BASE: Self = Self(11);
    /// Issued for the activity source representation.
    pub const ACTIVITY_SOURCE: Self = Self(13);
    /// Issued for the activity object representation.
    pub const ACTIVITY_OBJECT: Self = Self(15);
    /// Issued for the on back dispatcher representation.
    pub const ON_BACK_DISPATCHER: Self = Self(17);
    /// Issued for the logical binder representation.
    pub const LOGICAL_BINDER: Self = Self(19);
    /// Issued for the intent representation.
    pub const INTENT: Self = Self(21);
    /// Issued for the accessibility delegate representation.
    pub const ACCESSIBILITY_DELEGATE: Self = Self(23);
    /// Issued for the view drawable state representation.
    pub const VIEW_DRAWABLE_STATE: Self = Self(25);
    /// Issued for the layout params representation.
    pub const LAYOUT_PARAMS: Self = Self(27);
    /// Issued for the view representation.
    pub const VIEW: Self = Self(29);
    /// Issued for the local field value representation.
    pub const LOCAL_FIELD_VALUE: Self = Self(31);
    /// Issued for the view parent representation.
    pub const VIEW_PARENT: Self = Self(33);
    /// Issued for the view tree observer representation.
    pub const VIEW_TREE_OBSERVER: Self = Self(35);
    /// Issued for the constructor context representation.
    pub const CONSTRUCTOR_CONTEXT: Self = Self(37);
    /// Issued for the view property animator representation.
    pub const VIEW_PROPERTY_ANIMATOR: Self = Self(39);
    /// Issued for the view weak representation.
    pub const VIEW_WEAK: Self = Self(41);
    /// Issued for the view member representation.
    pub const VIEW_MEMBER: Self = Self(43);
    /// Issued for the view component source representation.
    pub const VIEW_COMPONENT_SOURCE: Self = Self(45);
    /// Issued for the view api borrow representation.
    pub const VIEW_API_BORROW: Self = Self(47);
    /// Issued for the loaded animation representation.
    pub const LOADED_ANIMATION: Self = Self(49);
    /// Issued for the animation transformation representation.
    pub const ANIMATION_TRANSFORMATION: Self = Self(51);
    /// Issued for the transition animation representation.
    pub const TRANSITION_ANIMATION: Self = Self(53);
    /// Issued for the task stack listener representation.
    pub const TASK_STACK_LISTENER: Self = Self(55);
    /// Issued for the task stack service representation.
    pub const TASK_STACK_SERVICE: Self = Self(57);
    /// Issued for the task organizer representation.
    pub const TASK_ORGANIZER: Self = Self(59);
    /// Issued for the task info representation.
    pub const TASK_INFO: Self = Self(61);
    /// Issued for the task cookie representation.
    pub const TASK_COOKIE: Self = Self(63);
    /// Issued for the surface transaction representation.
    pub const SURFACE_TRANSACTION: Self = Self(65);
    /// Issued for the surface control representation.
    pub const SURFACE_CONTROL: Self = Self(67);
    /// Issued for the insets state representation.
    pub const INSETS_STATE: Self = Self(69);
    /// Issued for the resident layout inflater representation.
    pub const RESIDENT_LAYOUT_INFLATER: Self = Self(71);
    /// Issued for the layout inflater representation.
    pub const LAYOUT_INFLATER: Self = Self(73);
    /// Issued for the display cutout representation.
    pub const DISPLAY_CUTOUT: Self = Self(75);
    /// Issued for the insets source representation.
    pub const INSETS_SOURCE: Self = Self(77);
    /// Issued for the persistable bundle representation.
    pub const PERSISTABLE_BUNDLE: Self = Self(79);
    /// Issued for the launcher non config representation.
    pub const LAUNCHER_NON_CONFIG: Self = Self(81);
    /// Issued for the insets frame provider representation.
    pub const INSETS_FRAME_PROVIDER: Self = Self(83);
    /// Issued for the insets size override representation.
    pub const INSETS_SIZE_OVERRIDE: Self = Self(85);
    /// Issued for the insets frame provider array representation.
    pub const INSETS_FRAME_PROVIDER_ARRAY: Self = Self(87);
    /// Issued for the insets size override array representation.
    pub const INSETS_SIZE_OVERRIDE_ARRAY: Self = Self(89);
    /// Issued for the appearance region representation.
    pub const APPEARANCE_REGION: Self = Self(91);
    /// Issued for the letterbox details element representation.
    pub const LETTERBOX_DETAILS_ELEMENT: Self = Self(93);
    /// Issued for the appearance region array representation.
    pub const APPEARANCE_REGION_ARRAY: Self = Self(95);
    /// Issued for the letterbox details array representation.
    pub const LETTERBOX_DETAILS_ARRAY: Self = Self(97);
    /// Issued for the connectivity link properties representation.
    pub const CONNECTIVITY_LINK_PROPERTIES: Self = Self(99);
    /// Issued for the connectivity network callback representation.
    pub const CONNECTIVITY_NETWORK_CALLBACK: Self = Self(101);
    /// Issued for the connectivity network request representation.
    pub const CONNECTIVITY_NETWORK_REQUEST: Self = Self(103);
    /// Issued for the connectivity ip prefix representation.
    pub const CONNECTIVITY_IP_PREFIX: Self = Self(105);
    /// Issued for the connectivity link address representation.
    pub const CONNECTIVITY_LINK_ADDRESS: Self = Self(107);
    /// Issued for the connectivity route info representation.
    pub const CONNECTIVITY_ROUTE_INFO: Self = Self(109);
    /// Issued for the uri representation.
    pub const URI: Self = Self(111);
    /// Issued for ComponentName fields stored as Rust strings.
    pub const COMPONENT_NAME_UTF8: Self = Self(113);
    /// Issued for ComponentName fields stored as lossless UTF-16.
    pub const COMPONENT_NAME_UTF16: Self = Self(115);
    /// Issued by the original Resources.mSystem owner.
    pub const SYSTEM_RESOURCES: Self = Self(117);
    /// Issued by the original Resources.Theme owner.
    pub const RESOURCES_THEME: Self = Self(119);
    /// Issued for the Context-selected ApplicationPackageManager lease.
    pub const CONTEXT_PACKAGE_MANAGER: Self = Self(121);
    /// Issued for the Context-selected PowerManager lease.
    pub const CONTEXT_POWER_MANAGER: Self = Self(123);
    /// Issued for the Context-selected UserManager lease.
    pub const CONTEXT_USER_MANAGER: Self = Self(125);
    /// Issued for the Context-selected LauncherApps lease.
    pub const CONTEXT_LAUNCHER_APPS: Self = Self(127);
    /// Issued for the Context-selected AppWidgetManager lease.
    pub const CONTEXT_APP_WIDGET_MANAGER: Self = Self(129);
    /// Issued for the Context-selected SearchManager lease.
    pub const CONTEXT_SEARCH_MANAGER: Self = Self(131);
    /// Issued for the inherited Framework Application allocation.
    pub const APPLICATION_BASE: Self = Self(133);
    /// Issued by DisplayManagerGlobal for its retained Display allocation.
    pub const DISPLAY: Self = Self(135);
    /// Issued for the original mutable DisplayMetrics allocation.
    pub const DISPLAY_METRICS: Self = Self(137);
    /// Issued by Framework for the original package Resources object.
    pub const PACKAGE_RESOURCES: Self = Self(139);
    /// Issued by Framework for the original synchronized Configuration object.
    pub const CONFIGURATION: Self = Self(141);
}

/// One addressable, unmergeable static class identity. Its alignment makes declaration
/// identities disjoint from the odd built-in tags even across image boundaries.
#[repr(align(2))]
#[derive(Default)]
pub struct DeclaredReferenceClass {
    _identity: AtomicU8,
}

impl DeclaredReferenceClass {
    /// Creates storage for a declaration to place in a static.
    pub const fn new() -> Self {
        Self { _identity: AtomicU8::new(0) }
    }

    /// Returns the identity of this one static declaration.
    pub fn identity(&'static self) -> ReferenceClass {
        ReferenceClass(std::ptr::from_ref(self).addr())
    }
}

/// Canonical stateless lifetime representation, reexported by Application ABI.
/// No Context, Binder or Provider authority/state belongs to this leaf.
/// The raw lease remains on its owning thread. A cross-thread holder must
/// preserve the owner contract through a shared lease or an owner release queue.
#[repr(C)]
pub struct Reference {
    /// Original owner's opaque object, interpreted only by its paired lifetime operations.
    data: *const c_void,
    /// Acquires one reference to that same owner allocation.
    retain: unsafe extern "C" fn(*const c_void),
    /// Consumes one owned reference; independent code/source covers its entire return.
    release: unsafe extern "C" fn(*const c_void),
    /// Compared as metadata before interpreting data. Zero marks a lifetime-only reference.
    class: ReferenceClass,
}
impl Reference {
    /// Adopts one owned reference from its original allocation and callback issuer.
    ///
    /// # Safety
    /// `data` is paired with these operations and owns one release. The issuing
    /// code and original source stay loaded until the last release returns.
    /// The issuer must enforce the same thread contract for each operation.
    #[inline]
    pub const unsafe fn from_raw_parts(
        data: *const c_void,
        retain: unsafe extern "C" fn(*const c_void),
        release: unsafe extern "C" fn(*const c_void),
    ) -> Self {
        Self { data, retain, release, class: ReferenceClass::OPAQUE }
    }

    /// Issues the same owned lease with its concrete owner layout identity.
    ///
    /// # Safety
    /// All the requirements of from_raw_parts apply. The data and operations must
    /// be issued by the owner that defines this class, with its exact allocation layout.
    #[inline]
    pub const unsafe fn from_class_parts(
        data: *const c_void,
        retain: unsafe extern "C" fn(*const c_void),
        release: unsafe extern "C" fn(*const c_void),
        class: ReferenceClass,
    ) -> Self {
        Self { data, retain, release, class }
    }

    /// Checks the issuer's class metadata without reading the erased allocation.
    #[inline]
    pub fn has_class(&self, class: ReferenceClass) -> bool {
        !self.data.is_null() && self.class != ReferenceClass::OPAQUE && self.class == class
    }

    /// Compares two live references issued for stable erased allocations.
    /// For opaque references the caller must already know that both issuers
    /// use the data address as the unique identity of the retained object.
    #[inline]
    pub fn same_allocation(&self, other: &Self) -> bool {
        !self.data.is_null() && self.data == other.data && self.class == other.class
    }

    /// Borrows the opaque data while this reference stays alive.
    #[inline]
    pub const fn as_ptr(&self) -> *const c_void { self.data }

    /// The issuing retain operation, used only to acquire ownership or forward an ABI lease.
    #[inline]
    pub const fn retain_operation(&self) -> unsafe extern "C" fn(*const c_void) { self.retain }

    /// The issuing release operation, used only to release ownership or forward an ABI lease.
    #[inline]
    pub const fn release_operation(&self) -> unsafe extern "C" fn(*const c_void) { self.release }
}
impl Clone for Reference {
    fn clone(&self) -> Self {
        unsafe { (self.retain)(self.data); }
        Self { data: self.data, retain: self.retain, release: self.release, class: self.class }
    }
}
impl Drop for Reference {
    fn drop(&mut self) { unsafe { (self.release)(self.data); } }
}

/// An image callback's nullable output slot. The callbacks may be absent in unfilled
/// or partially filled results, including when the callback returns an error.
#[repr(C)]
pub struct ReferenceTransfer {
    data: *const c_void,
    retain: Option<unsafe extern "C" fn(*const c_void)>,
    release: Option<unsafe extern "C" fn(*const c_void)>,
    class: ReferenceClass,
}

impl ReferenceTransfer {
    /// Initializes a result slot before calling an image callback.
    pub const fn empty() -> Self {
        Self { data: std::ptr::null(), retain: None, release: None, class: ReferenceClass::OPAQUE }
    }

    /// Transfers the lease and its type metadata into the result slot.
    pub fn from_reference(reference: Reference) -> Self {
        let reference = std::mem::ManuallyDrop::new(reference);
        Self { data: reference.data, retain: Some(reference.retain),
            release: Some(reference.release), class: reference.class }
    }

    /// Checks whether a result claiming to be absent left the complete slot empty.
    pub fn is_empty(&self) -> bool {
        self.data.is_null() && self.retain.is_none() && self.release.is_none()
            && self.class == ReferenceClass::OPAQUE
    }

    /// Adopts an issued lease, releasing a partial output with only a valid release callback.
    ///
    /// # Safety
    /// Output comes from the original provider, which remains alive while operations can
    /// run. The data and any supplied release callback together own one release.
    pub unsafe fn take(self) -> Option<Reference> {
        if self.data.is_null() {
            return None;
        }
        match (self.retain, self.release) {
            (Some(retain), Some(release)) => Some(Reference {
                data: self.data, retain, release, class: self.class,
            }),
            (None, Some(release)) => {
                unsafe { release(self.data) };
                None
            }
            _ => None,
        }
    }
}

/// A lease whose owner permits concurrent retain and release on any thread.
/// Individual object operations still follow the original Android owner contract.
#[repr(transparent)]
#[derive(Clone)]
pub struct SharedReference(Reference);

// The issuer certifies the only operations the shared lease performs.
unsafe impl Send for SharedReference {}
unsafe impl Sync for SharedReference {}

impl SharedReference {
    /// Takes the existing lease without calling retain or changing its owner.
    ///
    /// # Safety
    /// The owner must allow this reference's retain and release to be called
    /// concurrently on any thread. In particular the last release must be
    /// valid on the consuming thread.
    pub unsafe fn from_owned(reference: Reference) -> Self {
        Self(reference)
    }

    /// Borrows the original ABI descriptor for a synchronous owner call.
    pub fn as_reference(&self) -> &Reference {
        &self.0
    }

    /// Borrows the opaque owner data while this lease stays alive.
    pub fn as_ptr(&self) -> *const c_void {
        self.0.as_ptr()
    }

    /// Transfers the same owned lease to this thread's local use.
    pub fn into_reference(self) -> Reference {
        self.0
    }
}

/// Original BinderInternal.BinderProxyLimitListener and its synchronous callback.
#[repr(C)]
pub struct ProxyLimitListener {
    /// Original listener object. The caller lends this handle during registration.
    pub object: SharedReference,
    /// The original onLimitReached body, returning one owned failure or null.
    pub on_limit_reached: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
}

/// Constructor-issued local Binder subclass object, not an attached IInterface.
/// The object is the original resident allocation; its independent supplying
/// code retires only after that object's foreign release has returned.
#[repr(C)]
#[derive(Clone)]
pub struct Declaration {
    /// Original subclass reference, never an API lease or another wrapper.
    pub object: Reference,
    /// Acquires the original enclosing object's complete outward source. The
    /// declaration itself contains only an inward/weak enclosing edge. The
    /// output is initialized only on success; the failure is independently owned.
    // API: C:android.os.Binder#<init>()
    pub source_root: Option<unsafe extern "C" fn(*const c_void,
        *mut Reference) -> *mut c_void>,
}
/// Synchronously borrowed immutable generated UTF-8 metadata, without a trailing NUL.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    /// Readable bytes during the constructor call; null is valid only for length zero.
    pub data: *const u8,
    /// Exact byte count.
    pub length: usize,
}
/// A generated AIDL transaction's immutable original names.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Method {
    /// Original transaction number.
    pub code: u32,
    /// Original generated getTransactionName result.
    pub name: Bytes,
    /// Original AIDL trace label.
    pub trace: Bytes,
}
/// The attached IInterface's supplying object and public Binder override callbacks.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Implementation {
    /// Owned thread-safe object, consumed by Framework on every construction path.
    pub context: *mut c_void,
    /// Final object release; the Framework source lease encloses its whole return.
    // API: C:android.os.Binder#<init>()
    pub release: unsafe extern "C" fn(*mut c_void),
    /// Original protected onTransact body, synchronously borrowing both Parcels.
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    pub on_transact: unsafe extern "C" fn(*mut c_void, u32, *const c_void, *mut c_void,
        *mut i32) -> *mut c_void,
}
/// One owned native Binder on success or one owned original failure on rejection.
#[repr(C)]
pub struct Result {
    /// Nullable owned AIBinder reference, adopted once by the SDK.
    pub binder: *mut c_void,
    /// Nullable owned CallbackFailure, adopted once by the SDK.
    pub failure: *mut c_void,
}

#[cfg(test)]
mod tests {
    use super::*;

    static FIRST: DeclaredReferenceClass = DeclaredReferenceClass::new();
    static SECOND: DeclaredReferenceClass = DeclaredReferenceClass::new();
    static DATA: u8 = 0;

    unsafe extern "C" fn lifetime_operation(_: *const c_void) {}
    unsafe extern "C" fn another_lifetime_operation(_: *const c_void) {}

    #[test]
    fn erased_reference_checks_the_class_before_interpreting_the_data() {
        let data = std::ptr::from_ref(&DATA).cast();
        let first = unsafe {
            Reference::from_class_parts(data, lifetime_operation, lifetime_operation, FIRST.identity())
        };
        let same_class = unsafe {
            Reference::from_class_parts(data, another_lifetime_operation, another_lifetime_operation,
                FIRST.identity())
        };
        let other_class = unsafe {
            Reference::from_class_parts(data, lifetime_operation, lifetime_operation, SECOND.identity())
        };
        let opaque = unsafe { Reference::from_raw_parts(data, lifetime_operation, lifetime_operation) };

        let transfer = ReferenceTransfer::from_reference(first.clone());
        assert!(unsafe { transfer.take() }.unwrap().has_class(FIRST.identity()));
        assert!(same_class.has_class(FIRST.identity()));
        assert!(!other_class.has_class(FIRST.identity()));
        assert!(!opaque.has_class(FIRST.identity()));
        assert!(!first.has_class(ReferenceClass::KEY_EVENT));
        assert!(first.same_allocation(&same_class));
        assert!(!first.same_allocation(&other_class));
        assert!(!first.same_allocation(&opaque));
    }
}
