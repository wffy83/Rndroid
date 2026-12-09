// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Display.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless C references to Display objects and their original Resources parent.
use std::ffi::{c_char, c_void, CStr};
use native_context_abi::StatusRef;

/// Original getDisplayInfo exception boundary, preserving the underlying status/cause.
/// Full Framework Throwable construction and stack materialization remain separate.
#[derive(Debug)]
pub enum QueryError {
    /// Unchecked exception from the Framework/service, not a denied or missing display.
    Framework(binder::Status),
    /// RemoteException.rethrowFromSystemServer's DeadSystemRuntimeException branch.
    DeadSystem(binder::Status),
    /// Other RemoteException wrapped by rethrowFromSystemServer.
    RemoteFromSystemServer(binder::Status),
}
impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Framework(cause) => write!(f, "{cause}"),
            Self::DeadSystem(cause) => write!(f, "DeadSystemRuntimeException: {cause}"),
            Self::RemoteFromSystemServer(cause) => write!(f, "RuntimeException: {cause}"),
        }
    }
}
impl std::error::Error for QueryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(match self { Self::Framework(cause) | Self::DeadSystem(cause)
            | Self::RemoteFromSystemServer(cause) => cause })
    }
}

/// Original Display.hasAccess may initialize Global, whose ColorSpace construction can fail
/// independently of a remote query. Keep that error distinct across the shared-owner boundary.
#[derive(Debug)]
pub enum AccessError {
    /// Framework or rethrowFromSystemServer exception, retaining its Binder cause.
    Query(QueryError),
    /// Original Global ColorSpace lookup/allocation Throwable reference.
    ColorSpace(native_color_space_client::Error),
}
impl std::fmt::Display for AccessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Query(error) => write!(f, "{error}"),
            Self::ColorSpace(error) => std::fmt::Display::fmt(error, f) }
    }
}
impl std::error::Error for AccessError {}
extern "C" {
    fn native_display_manager_global_is_uid_present(uid: i32, display_id: i32,
        complete: unsafe extern "C" fn(*mut c_void, bool, i32, StatusRef,
            *const native_color_space_client::ErrorWire), context: *mut c_void);
}
/// Original Display.hasAccess short-circuit order. Only the final private-display branch
/// reaches the process-shared Global; do not replace it with a DMS-local membership check.
pub fn has_access(uid: i32, flags: i32, owner_uid: i32, display_id: i32) -> Result<bool, AccessError> {
    if flags & (1 << 2) == 0 || uid == owner_uid || uid == 1000 || uid == 0 { return Ok(true); }
    unsafe extern "C" fn complete(context: *mut c_void, present: bool, kind: i32, status: StatusRef,
        color_error: *const native_color_space_client::ErrorWire) {
        let result = if kind == 3 { Err(AccessError::ColorSpace((*color_error).copy_error())) } else {
            status.copy_result().map(|()| present).map_err(|cause| AccessError::Query(match kind {
                1 => QueryError::DeadSystem(cause), 2 => QueryError::RemoteFromSystemServer(cause),
                _ => QueryError::Framework(cause),
            }))
        };
        *context.cast::<Option<Result<bool, AccessError>>>() = Some(result);
    }
    let mut result = None;
    unsafe { native_display_manager_global_is_uid_present(uid, display_id, complete,
        (&mut result as *mut Option<Result<bool, AccessError>>).cast()); }
    result.expect("paired Global access callback")
}

/// Display.stateToString; unrecognized integer states are not coerced to UNKNOWN.
pub fn state_to_string(state: i32) -> String {
    match state { 0 => "UNKNOWN", 1 => "OFF", 2 => "ON", 3 => "DOZE",
        4 => "DOZE_SUSPEND", 5 => "VR", 6 => "ON_SUSPEND", _ => return state.to_string() }.to_owned()
}
/// Original Display.isSuspendedState.
pub fn is_suspended_state(state: i32) -> bool { matches!(state, 1 | 4 | 6) }
/// Original Display.isActiveState; DOZE and ON_SUSPEND are not active states.
pub fn is_active_state(state: i32) -> bool { matches!(state, 2 | 5) }
/// Display.typeToString.
pub fn type_to_string(kind: i32) -> String {
    match kind { 0 => "UNKNOWN", 1 => "INTERNAL", 2 => "EXTERNAL", 3 => "WIFI",
        4 => "OVERLAY", 5 => "VIRTUAL", _ => return kind.to_string() }.to_owned()
}
/// DisplayAddress.Physical formatting for the original complete encoded ID.
pub fn physical_address_to_string(id: i64) -> String {
    let model = (id as u64) >> 8;
    if model == 0 { format!("{{port={}}}", id & 0xff) }
    else { format!("{{port={}, model=0x{model:x}}}", id & 0xff) }
}

/// One transferred Resources reference; callbacks remain in the original shared Resources image.
#[repr(C)]
pub struct ResourceReference {
    /// Owned original Resources parent reference, not a ResourcesImpl snapshot.
    /// Its same-platform typed getter remains in the shared DisplayAdjustments owner.
    pub object: *const c_void,
    /// Releases exactly this reference.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Reads the current implementation's configuration without retaining a borrowed wire.
    pub configuration: unsafe extern "C" fn(*const c_void,
        unsafe extern "C" fn(*mut c_void, *const c_void), *mut c_void,
        *mut c_char, usize) -> bool,
    /// True only for the retained System Resources parent with DEFAULT_COMPATIBILITY_INFO.
    pub is_system: bool,
}

/// Resources retention transferred into Display. No resource cache or configuration owner here.
pub struct Resources(ResourceReference);
// All mutable resource state and synchronization stay behind the original owner's callbacks.
unsafe impl Send for Resources {}
unsafe impl Sync for Resources {}
impl Resources {
    /// Borrows the same original parent for an internal Framework typed reader.
    /// This pointer cannot outlive the retained reference or transfer ownership.
    pub fn borrowed_parent_handle(&self) -> *const c_void { self.0.object }
    /// Exact retained Resources parent category; package adjustments are not inferred.
    pub fn is_system(&self) -> bool { self.0.is_system }
    /// # Safety
    /// The reference must own one live boxed ResourcesParent reference from the
    /// original same-platform producer and synchronous, thread-safe callbacks.
    pub unsafe fn from_raw(value: ResourceReference) -> Self { Self(value) }
    /// Synchronously borrows the original owner's configuration wire for a Framework reader.
    /// The reader must not retain that pointer. No Configuration state or decoding lives here.
    pub fn with_configuration<R>(&self, read: impl FnOnce(*const c_void) -> R) -> Result<R, String> {
        struct Receiver<F, R> { read: Option<F>, result: Option<R> }
        unsafe extern "C" fn receive<F: FnOnce(*const c_void) -> R, R>(
            context: *mut c_void, wire: *const c_void,
        ) {
            let receiver = &mut *context.cast::<Receiver<F, R>>();
            receiver.result = Some(receiver.read.take().expect("one Resources configuration")(wire));
        }
        let mut receiver = Receiver { read: Some(read), result: None };
        // Keep the closure's concrete type without exporting a private Configuration layout.
        unsafe fn invoke<F: FnOnce(*const c_void) -> R, R>(
            reference: &ResourceReference, receiver: &mut Receiver<F, R>,
            error: &mut [c_char],
        ) -> bool {
            (reference.configuration)(reference.object, receive::<F, R>,
                (receiver as *mut Receiver<F, R>).cast(), error.as_mut_ptr(), error.len())
        }
        let mut error = [0 as c_char; 512];
        if unsafe { invoke(&self.0, &mut receiver, &mut error) } {
            receiver.result.ok_or_else(|| "Resources omitted configuration".to_owned())
        } else { Err(unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy().into_owned()) }
    }
}
impl Drop for Resources {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.object) } }
}

extern "C" {
    fn native_display_sdk_get_display_info(display: &Display,
        out_info: *const native_application_abi::Reference, valid: *mut bool) -> *mut c_void;
    fn native_display_get_id(display: &Display) -> i32;
    fn native_display_get_type(display: &Display) -> i32;
    fn native_display_get_flags(display: &Display) -> i32;
    fn native_display_get_unique_id(display: &Display, context: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_display_get_supported_wide_color_gamut(display: &Display, context: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, *const *const c_void, usize, StatusRef,
            u8, *const native_color_space_client::ErrorWire));
    fn native_display_get_state(display: &Display, context: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, i32, StatusRef, u8));
    fn native_display_is_valid(display: &Display, context: *mut c_void,
        complete: unsafe extern "C" fn(*mut c_void, i32, StatusRef, u8));
}
/// An original Display retained directly by its Framework owner.
#[repr(transparent)]
#[derive(Clone)]
pub struct Display(native_application_abi::SharedReference);

impl std::fmt::Debug for Display {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_tuple("Display").field(&self.0.as_ptr()).finish()
    }
}

/// Original Consumer<Display> used by Display's HDR/SDR listener wrapper.
/// This leaf carries no listener list, executor or display state.
pub trait HdrSdrRatioListener: Send + Sync + 'static {
    /// Invoked with the very Display on which this listener was registered.
    /// # Safety
    /// Executes through the originally supplied Executor; a main-local consumer
    /// and its component/image must remain rooted through callback completion.
    unsafe fn on_hdr_sdr_ratio_changed(&self, display: &Display)
        -> Result<(), native_handler_runtime::CallbackFailure>;
}

impl Display {
    /// Original getRefreshRate queries this SAME Display's retained Global/info.
    pub fn refresh_rate(&self)->Result<f32,native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_display_sdk_refresh_rate(display: &Display,output:*mut f32)->*mut c_void;}
        let mut output=0.;let error=unsafe{native_display_sdk_refresh_rate(self,&mut output)};
        if error.is_null(){Ok(output)}else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(error)})}
    }
    /// Original getRotation/getLocalRotation on this same retained Display.
    pub fn rotation(&self)->Result<i32,native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_display_sdk_rotation(display: &Display,output:*mut i32)->*mut c_void;}
        let mut output=0;let error=unsafe{native_display_sdk_rotation(self,&mut output)};
        if error.is_null(){Ok(output)}else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(error)})}
    }
    /// Original getRealSize writes the same Point fields, including the prefix on failure.
    pub fn real_size(&self, output: &mut [i32; 2]) -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" {
            fn native_display_sdk_get_real_size(display: &Display, point: *mut [i32; 2]) -> *mut c_void;
        }
        let failure = unsafe { native_display_sdk_get_real_size(self, output) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original nullable cutout read after this same Display's Global refresh.
    pub fn cutout(&self)->Result<Option<native_display_info_sdk::CutoutReference>,native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_display_sdk_cutout(display: &Display,present:*mut bool,
            output:*mut native_display_info_sdk::CutoutReference)->*mut c_void;}
        let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
        let error=unsafe{native_display_sdk_cutout(self,&mut present,output.as_mut_ptr())};
        if error.is_null(){Ok(present.then(||unsafe{output.assume_init()}))}
        else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(error)})}
    }
    /// Original getRoundedCorner(position) followed by its copied getRadius, nullable preserved.
    pub fn rounded_corner_radius(&self, position: i32)
        -> Result<Option<i32>, native_handler_runtime::CallbackFailure> {
        let mut present = false;
        let mut radius = 0;
        let error = unsafe { native_display_sdk_rounded_corner_radius(
            self, position, &mut present, &mut radius) };
        if error.is_null() { Ok(if present { Some(radius) } else { None }) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) }) }
    }
    /// Adopts a shared lease issued by the original Framework Display owner.
    pub fn from_owner(reference: native_application_abi::SharedReference) -> Option<Self> {
        if reference.as_reference().has_class(native_application_abi::ReferenceClass::DISPLAY) {
            Some(Self(reference))
        } else {
            None
        }
    }

    /// Lends the original owner descriptor for synchronous platform operations.
    pub fn as_reference(&self) -> &native_application_abi::Reference {
        self.0.as_reference()
    }

    /// Display.getDisplayId reads the immutable logical id, without a service query.
    pub fn id(&self) -> i32 { unsafe { native_display_get_id(self) } }

    /// Original hidden overload writes the same caller-allocated DisplayInfo.
    /// False still copies retained info; an original query error leaves it untouched.
    pub fn get_display_info(&self, out_info: Option<&native_display_info_sdk::DisplayInfo>)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut valid = false;
        let failure = unsafe { native_display_sdk_get_display_info(self,
            out_info.map_or(std::ptr::null(), |info| info.as_reference() as *const native_application_abi::Reference),
            &mut valid) };
        if failure.is_null() { Ok(valid) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original getType returns the constructor-captured mType without a Global query.
    pub fn kind(&self) -> i32 { unsafe { native_display_get_type(self) } }

    /// Original getFlags returns mFlags captured when this Display was constructed.
    pub fn flags(&self) -> i32 { unsafe { native_display_get_flags(self) } }

    /// Original retained mDisplayInfo.uniqueId; no query or synthesized display address.
    pub fn unique_id(&self) -> Option<String> {
        unsafe extern "C" fn complete(context: *mut c_void, text: *const u8, len: usize) {
            *context.cast::<Option<Option<String>>>() = Some(if text.is_null() { None } else {
                Some(String::from_utf8(std::slice::from_raw_parts(text, len).to_vec())
                    .expect("DisplayInfo uniqueId is a Rust string"))
            });
        }
        let mut result = None;
        unsafe { native_display_get_unique_id(self,
            (&mut result as *mut Option<Option<String>>).cast(), complete); }
        result.expect("synchronous Display.getUniqueId")
    }
    /// Original supported wide-gamut array, retaining shared named ColorSpace identities.
    pub fn supported_wide_color_gamut(&self)
        -> Result<Vec<native_color_space_client::NamedColorSpace>, AccessError> {
        unsafe extern "C" fn complete(context: *mut c_void, values: *const *const c_void,
            len: usize, status: StatusRef, kind: u8,
            color_error: *const native_color_space_client::ErrorWire) {
            let result = if kind == 3 {
                Err(AccessError::ColorSpace((*color_error).copy_error()))
            } else {
                status.copy_result().map_err(|cause|
                    AccessError::Query(query_error_from_status(cause, kind))).map(|()| {
                    let values = if len == 0 { &[] } else {
                        std::slice::from_raw_parts(values, len)
                    };
                    values.iter().map(|value|
                        native_color_space_client::NamedColorSpace::from_raw(*value)).collect()
                })
            };
            *context.cast::<Option<Result<Vec<native_color_space_client::NamedColorSpace>,
                AccessError>>>() = Some(result);
        }
        let mut result = None;
        unsafe { native_display_get_supported_wide_color_gamut(self,
            (&mut result as *mut Option<Result<Vec<native_color_space_client::NamedColorSpace>,
                AccessError>>).cast(), complete); }
        result.expect("synchronous Display.getSupportedWideColorGamut")
    }

    /// Queries the retained shared Display/Global, refreshing validity as in Display.getState.
    /// A missing display returns STATE_UNKNOWN; a query failure remains an error, never OFF/ON.
    pub fn state(&self) -> Result<i32, QueryError> {
        self.query(native_display_get_state)
    }
    /// Display.isValid refreshes info; it does not infer validity from the state value.
    pub fn is_valid(&self) -> Result<bool, QueryError> {
        self.query(native_display_is_valid).map(|valid| valid != 0)
    }
    fn query(&self, call: unsafe extern "C" fn(&Self, *mut c_void,
        unsafe extern "C" fn(*mut c_void, i32, StatusRef, u8))) -> Result<i32, QueryError> {
        unsafe extern "C" fn complete(context: *mut c_void, state: i32, status: StatusRef, kind: u8) {
            *context.cast::<Option<Result<i32, QueryError>>>() = Some(status.copy_result()
                .map(|()| state).map_err(|cause| query_error_from_status(cause, kind)));
        }
        let mut result: Option<Result<i32, QueryError>> = None;
        unsafe { call(self,
            (&mut result as *mut Option<Result<i32, QueryError>>).cast(), complete); }
        result.expect("synchronous Display query result")
    }
}

extern "C" { fn native_display_sdk_rounded_corner_radius(display: &Display,
    position: i32, present: *mut bool, output: *mut i32) -> *mut c_void; }
fn query_error_from_status(cause: binder::Status, kind: u8) -> QueryError {
    match kind { 1 => QueryError::DeadSystem(cause), 2 => QueryError::RemoteFromSystemServer(cause),
        _ => QueryError::Framework(cause) }
}
