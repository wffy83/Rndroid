// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original `android.window.IWindowContainerToken` Binder identity and its lazy
//! `WindowContainerToken` value. The token never owns its WindowContainer.

#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_window_container_token_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode};
use binder::{declare_binder_interface, BinderFeatures, Interface, SpIBinder, StatusCode, Strong};
use std::any::Any;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::AtomicI32;

/// The stable WindowContainer object to which a local RemoteToken refers weakly.
pub trait WindowContainerIdentity: Send + Sync + 'static {
    /// Original virtual toString reached by this same RemoteToken's weak target.
    /// Unpaired concrete classes are not rendered as a fabricated container.
    fn object_to_string_for_remote_token(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "WindowContainer virtual toString is not paired for this concrete owner")))
    }
}

/// AIDL's methodless `android.window.IWindowContainerToken` interface.
pub trait IWindowContainerToken: Interface {
    /// Pure Rust local RemoteToken cast only; no AIDL transaction or attached payload table.
    /// The private original member's type distinguishes this owner from other local Stubs.
    fn original_remote_token_member(&self) -> Option<&dyn Any> { None }
}

declare_binder_interface! {
    IWindowContainerToken["android.window.IWindowContainerToken"] {
        native: BnWindowContainerToken(on_transact),
        proxy: BpWindowContainerToken,
    }
}
impl IWindowContainerToken for Binder<BnWindowContainerToken> {}
impl IWindowContainerToken for BpWindowContainerToken {}

fn on_transact(
    _: &dyn IWindowContainerToken,
    _: TransactionCode,
    _: &BorrowedParcel<'_>,
    _: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    Err(StatusCode::UNKNOWN_TRANSACTION)
}

trait ContainerWeak: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn upgrade_identity(&self) -> Option<Arc<dyn WindowContainerIdentity>>;
}
impl<T: WindowContainerIdentity> ContainerWeak for Weak<T> {
    fn as_any(&self) -> &dyn Any { self }
    fn upgrade_identity(&self) -> Option<Arc<dyn WindowContainerIdentity>> {
        self.upgrade().map(|container| container as Arc<dyn WindowContainerIdentity>)
    }
}

struct TokenFields {
    // One original Weak<T>, erased only within this RemoteToken owner. Neither another
    // weak adapter allocation nor a strong WindowContainer root is created.
    container: Box<dyn ContainerWeak>,
}
struct TokenBinder {
    _fields: Arc<TokenFields>,
}
impl Interface for TokenBinder {}
impl IWindowContainerToken for TokenBinder {
    fn original_remote_token_member(&self) -> Option<&dyn Any> { Some(&*self._fields) }
}

/// Original local RemoteToken cast and subsequent concrete WindowContainer cast failures.
/// A valid RemoteToken whose original Weak expired is not either of these failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowContainerTokenWrongClass {
    /// The original Binder is not this local RemoteToken owner.
    RemoteToken,
    /// Its live original WindowContainer has a different concrete type.
    Container,
}

/// WMS `WindowContainer.RemoteToken`: one Binder object, with Java's weak
/// `mWeakRef` relationship to the original WindowContainer allocation.
pub struct RemoteToken {
    binder: Strong<dyn IWindowContainerToken>,
    fields: Arc<TokenFields>,
    parcelable: Mutex<Option<Arc<WindowContainerToken>>>,
}

impl RemoteToken {
    /// Constructs the descriptor-only Binder without registering a service or
    /// retaining the WindowContainer. Binder references may outlive it.
    pub fn new<T: WindowContainerIdentity>(container: &Arc<T>) -> Self {
        let fields = Arc::new(TokenFields {
            container: Box::new(Arc::downgrade(container)),
        });
        let binder = BnWindowContainerToken::new_binder(
            TokenBinder {
                _fields: fields.clone(),
            },
            BinderFeatures::default(),
        );
        Self {
            binder,
            fields,
            parcelable: Mutex::new(None),
        }
    }

    /// The same Binder identity held by this RemoteToken since construction.
    pub fn as_binder(&self) -> SpIBinder {
        self.binder.as_binder()
    }

    /// Resolves the original weak container reference, or null after release.
    pub fn get_container(&self) -> Option<Arc<dyn WindowContainerIdentity>> {
        self.fields.container.upgrade_identity()
    }

    /// WindowContainer.fromBinder: cast the same local RemoteToken, then upgrade its sole
    /// original Weak. The caller's concrete T cast is distinct from a dead valid Weak.
    /// No Task-tree lookup, queryLocalInterface, registry or strong container root is used.
    pub fn from_binder<T: WindowContainerIdentity>(binder: &SpIBinder)
        -> Result<Option<Arc<T>>, WindowContainerTokenWrongClass> {
        let native = Binder::<BnWindowContainerToken>::try_from(binder.clone())
            .map_err(|_| WindowContainerTokenWrongClass::RemoteToken)?;
        let fields = native.0.original_remote_token_member()
            .and_then(|member| member.downcast_ref::<TokenFields>())
            .ok_or(WindowContainerTokenWrongClass::RemoteToken)?;
        if let Some(weak) = fields.container.as_any().downcast_ref::<Weak<T>>() {
            return Ok(weak.upgrade());
        }
        // Java upgrades before the caller's concrete cast: even another valid container
        // type's expired Weak yields null, whereas a live wrong type is ClassCastException.
        if fields.container.upgrade_identity().is_none() { Ok(None) }
        else { Err(WindowContainerTokenWrongClass::Container) }
    }

    /// Creates the wrapper only on its first real call and retains that wrapper.
    pub fn to_window_container_token(&self) -> Arc<WindowContainerToken> {
        let mut wrapper = self
            .parcelable
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        wrapper
            .get_or_insert_with(|| {
                Arc::new(WindowContainerToken {
                    binder: Some(self.as_binder()),
                                        interface_hash: AtomicI32::new(0),
                })
            })
            .clone()
    }
}

/// `android.window.WindowContainerToken`'s original wrapper allocation.
///
/// Holding table: binder / member / original mRealToken's Binder / final wrapper release.
/// The wrapper's Object identity and its virtual Binder-based hash/equals are distinct.
/// interface_hash belongs to the current inline generated Proxy field-view, created fresh by
/// each nonlocal from_binder/asInterface producer; no caller supplies a shared IInterface here.
pub struct WindowContainerToken {
    binder: Option<SpIBinder>,
    interface_hash: AtomicI32,
}
impl WindowContainerToken {
    /// Original WindowContainerToken.hashCode, including the nullable interface dereference.
    pub fn hash_code_original(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        Ok(native_binder_death::object_identity_hash_code(&self.as_binder_original()?))
    }
    /// Same original TaskInfo.token field object, retained at this actual read.
    pub fn as_reference(self: &Arc<Self>) -> native_application_abi::Reference {
        unsafe { native_application_abi::Reference::from_class_parts( Arc::into_raw(self.clone()).cast(),
            retain_wrapper, release_wrapper, WRAPPER_REFERENCE_CLASS.identity()) }
    }
    /// Allocating-owner retain of the same constructor/getter-issued wrapper.
    /// # Safety
    /// The supplied reference must remain live through this synchronous issuer check.
    pub unsafe fn from_borrowed_reference(value: &native_application_abi::Reference)
        -> Result<Arc<Self>, native_handler_runtime::CallbackFailure> {
        if !value.has_class(WRAPPER_REFERENCE_CLASS.identity()) {
            return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "WindowContainerToken has another actual issuer")));
        }
        retain_wrapper(value.as_ptr());
        Ok(Arc::from_raw(value.as_ptr().cast()))
    }
    /// Original WCT.toString and same local RemoteToken's weak-target diagnostic.
    pub fn object_to_string(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        let mut text = "WCT{".to_utf16_vec();
        if let Some(binder) = &self.binder {
            if let Ok(local) = Binder::<BnWindowContainerToken>::try_from(binder.clone()) {
                let fields = local.0.original_remote_token_member()
                    .and_then(|member| member.downcast_ref::<TokenFields>())
                    .ok_or_else(|| native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported, "Foreign IWindowContainerToken local virtual toString is not paired")))?;
                text.extend(format!("RemoteToken{{{:x} ",
                    native_binder_death::object_identity_hash_code(binder) as u32).encode_utf16());
                match fields.container.upgrade_identity() {
                    Some(container) => text.extend(container.object_to_string_for_remote_token()?),
                    None => text.extend("null".encode_utf16()),
                }
                text.push('}' as u16);
            } else {
                // The original generated methodless interface Proxy is a field-view
                // of this wrapper. Its own lifetime/identity is distinct from BinderProxy.
                let hash = native_core_oj::native_java_lang_object::identity_hash_code(&self.interface_hash);
                text.extend(native_core_oj::native_java_lang_object::default_to_string(
                    "android.window.IWindowContainerToken$Stub$Proxy", hash)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?);
            }
        } else { text.extend("null".encode_utf16()); }
        text.push('}' as u16); Ok(text)
    }
    /// Returns the same IWindowContainerToken Binder, not a newly allocated token.
    pub fn as_binder(&self) -> SpIBinder {
        self.binder.clone().expect("original non-null RemoteToken producer")
    }

    /// Original nullable private interface field at the public/Parcel constructor.
    /// A null Binder does not throw until asBinder/writeToParcel dereferences it.
    pub fn from_binder(binder: Option<SpIBinder>) -> Arc<Self> {
        Arc::new(Self { binder, interface_hash: AtomicI32::new(0) })
    }

    /// Checked Android dereference for the admitted Parcelable call sites.
    pub fn as_binder_original(&self)
        -> Result<SpIBinder, native_handler_runtime::CallbackFailure> {
        self.binder.clone().ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to invoke interface method 'android.os.IBinder android.window.IWindowContainerToken.asBinder()' on a null object reference".to_utf16_vec())))
    }

    /// Original direct non-typed Parcelable body; no typed-object presence int.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Arc<Self> {
        Self::from_binder(native_binder_death::proxy::read_strong_binder(parcel))
    }

    /// Original dereference before Parcel.writeStrongBinder.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let binder = self.as_binder_original()?;
        native_binder_failure_sdk::write_strong_binder(parcel, Some(&binder))
    }
}
impl PartialEq for WindowContainerToken {
    fn eq(&self, other: &Self) -> bool {
        self.binder == other.binder
    }
}
impl Eq for WindowContainerToken {}
/// Original raw RemoteToken/BinderProxy virtual toString used by WCT's map/ops,
/// distinct from the WindowContainerToken wrapper's WCT{...} representation.
pub fn binder_object_to_string(binder: Option<&SpIBinder>)
    -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
    let Some(binder) = binder else { return Ok("null".to_utf16_vec()); };
    if let Ok(local) = Binder::<BnWindowContainerToken>::try_from(binder.clone()) {
        let fields = local.0.original_remote_token_member()
            .and_then(|member| member.downcast_ref::<TokenFields>())
            .ok_or_else(|| native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "Foreign RemoteToken virtual string is not paired")))?;
        let mut text: Vec<u16> = format!("RemoteToken{{{:x} ",
            native_binder_death::object_identity_hash_code(binder) as u32).to_utf16_vec();
        match fields.container.upgrade_identity() {
            Some(container) => text.extend(container.object_to_string_for_remote_token()?),
            None => text.extend("null".encode_utf16()),
        }
        text.push('}' as u16);
        return Ok(text);
    }
    native_binder_death::binder_proxy_object_to_string_utf16(binder).ok_or_else(||
        native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "Foreign local Binder virtual string is not paired")))
}
// API: F:android.app.TaskInfo#token
unsafe extern "C" fn retain_wrapper(data: *const std::ffi::c_void) {
    Arc::increment_strong_count(data.cast::<WindowContainerToken>());
}
// API: F:android.app.TaskInfo#token
unsafe extern "C" fn release_wrapper(data: *const std::ffi::c_void) {
    drop(Arc::from_raw(data.cast::<WindowContainerToken>()));
}

/// Actual WCT equality on same Native type; a null foreign returns false before
/// either original mRealToken.asBinder() invocation.
/// # Safety
/// Arguments are same-version typed WCT owner references; output is writable.
// API: M:android.window.WindowContainerToken#equals(java.lang.Object)
#[no_mangle]
pub unsafe extern "C" fn native_window_container_token_sdk_equals(
    left: *const native_application_abi::Reference,
    right: *const native_application_abi::Reference,
    out: *mut bool,
) -> *mut std::ffi::c_void {
    let result = (|| {
        let left = left
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(right)=right.as_ref()else{out.write(false);return Ok(());};
        let left = WindowContainerToken::from_borrowed_reference(left)?;
        let right = WindowContainerToken::from_borrowed_reference(right)?;
        let left = left.as_binder_original()?;
        let right = right.as_binder_original()?;
        out.write(left == right);
        Ok::<_, native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(
        std::ptr::null_mut(),
        native_handler_runtime::CallbackFailure::into_owned_handle,
    )
}
/// Same allocating wrapper's original formatter and nullable text fields.
/// # Safety
/// Actual same-version WCT owner and synchronous receiver/context are live.
// API: M:android.window.WindowContainerToken#toString()
#[no_mangle]
pub unsafe extern "C" fn native_window_container_token_sdk_to_string(
    value: *const native_application_abi::Reference,
    context: *mut std::ffi::c_void,
    receive: unsafe extern "C" fn(
        *mut std::ffi::c_void,
        *const u16,
        usize,
    ) -> *mut std::ffi::c_void,
) -> *mut std::ffi::c_void {
    let result = (|| {
        let value = value
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = WindowContainerToken::from_borrowed_reference(value)?;
        let text = value.object_to_string()?;
        let failure = receive(context, text.as_ptr(), text.len());
        if failure.is_null() {
            Ok(())
        } else {
            Err(native_handler_runtime::CallbackFailure::from_owned_handle(
                failure,
            ))
        }
    })();
    result.err().map_or(
        std::ptr::null_mut(),
        native_handler_runtime::CallbackFailure::into_owned_handle,
    )
}

static WRAPPER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
