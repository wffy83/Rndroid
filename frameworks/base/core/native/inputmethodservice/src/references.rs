// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! References to the original non-static inner IME objects. A resident field
//! keeps its one inner allocation but not a permanent strong outer cycle. An
//! escaping/active reference and a successful WeakReference.get keep BOTH the
//! same inner allocation and its complete allocating Service/image.
use crate::native_abstract_input_method_service::input_method::InputMethod;
use crate::native_abstract_input_method_service::internal::{InputMethodServiceInternal, ServiceContext};
use std::ops::Deref;
use std::sync::{Arc, Weak};
use native_handler_runtime::CallbackFailure;

fn released_service() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
        "resident InputMethod inner object lost its original whole Service source"))
}

/// Escaping reference to the actual original InputMethod inner object.
#[derive(Clone)]
pub struct InputMethodReference {
    original: Arc<dyn InputMethod>,
    service: Arc<dyn ServiceContext>,
}
impl InputMethodReference {
    /// Pairs the constructor's one inner object with its real enclosing Service.
    /// # Safety
    /// `original` is this `service` allocation's actual inner InputMethod, and
    /// service retains its complete APP component, host Context and supplying
    /// code until their final operations return. Neither is a base/Application
    /// replacement or a newly allocated interface facade.
    /// The resident inner implementation/destructor belongs to this Framework
    /// owner; APP virtual calls use the service's actual image capability, not
    /// an APP Rust trait/vtable retained without its supplying code.
    pub unsafe fn new(original: Arc<dyn InputMethod>, service: Arc<dyn ServiceContext>) -> Self {
        Self { original, service }
    }
    pub(crate) fn into_resident(self) -> ResidentInputMethod {
        ResidentInputMethod { service: Arc::downgrade(&self.service), original: self.original }
    }
    pub(crate) fn inward_binding(&self) -> WeakInputMethodReference {
        WeakInputMethodReference { service: Arc::downgrade(&self.service),
            original: Arc::downgrade(&self.original) }
    }
}
impl Deref for InputMethodReference {
    type Target = dyn InputMethod;
    fn deref(&self) -> &Self::Target { self.original.as_ref() }
}

pub(crate) struct ResidentInputMethod {
    original: Arc<dyn InputMethod>,
    service: Weak<dyn ServiceContext>,
}
impl ResidentInputMethod {
    pub(crate) fn retain(&self) -> Result<InputMethodReference, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(released_service)?;
        Ok(InputMethodReference { original: self.original.clone(), service })
    }
}

#[derive(Clone)]
pub(crate) struct WeakInputMethodReference {
    original: Weak<dyn InputMethod>,
    service: Weak<dyn ServiceContext>,
}
impl WeakInputMethodReference {
    pub(crate) fn upgrade(&self) -> Option<InputMethodReference> {
        // The Java inner referent strongly contains its outer. Promote that
        // root before accessing the inner; root loss means the original weak
        // referent is gone, not a live object with a destroyed outer behind it.
        let service = self.service.upgrade()?;
        let original = self.original.upgrade()?;
        Some(InputMethodReference { original, service })
    }
}

/// Escaping reference to the same createInputMethodServiceInternal result.
#[derive(Clone)]
pub struct InputMethodServiceInternalReference {
    original: Arc<dyn InputMethodServiceInternal>,
    service: Arc<dyn ServiceContext>,
}
impl InputMethodServiceInternalReference {
    /// # Safety
    /// Both arguments are constructor-issued facets of one actual Service;
    /// service has the same complete component/Context/code lifetime contract
    /// as InputMethodReference::new. Its resident original must use an inward
    /// binding, not a strong edge back to the outer allocation.
    /// Its implementation/destructor is resident Framework code, never an APP
    /// Rust vtable with an independently unloadable image.
    pub unsafe fn new(original: Arc<dyn InputMethodServiceInternal>,
        service: Arc<dyn ServiceContext>) -> Self { Self { original, service } }
    pub(crate) fn into_resident(self) -> ResidentInternal {
        ResidentInternal { service: Arc::downgrade(&self.service), original: self.original }
    }
    pub(crate) fn inward_binding(&self) -> WeakInternalReference {
        WeakInternalReference { service: Arc::downgrade(&self.service),
            original: Arc::downgrade(&self.original) }
    }
}
impl Deref for InputMethodServiceInternalReference {
    type Target = dyn InputMethodServiceInternal;
    fn deref(&self) -> &Self::Target { self.original.as_ref() }
}

pub(crate) struct ResidentInternal {
    original: Arc<dyn InputMethodServiceInternal>,
    service: Weak<dyn ServiceContext>,
}
impl ResidentInternal {
    pub(crate) fn retain(&self) -> Result<InputMethodServiceInternalReference, CallbackFailure> {
        let service = self.service.upgrade().ok_or_else(released_service)?;
        Ok(InputMethodServiceInternalReference { original: self.original.clone(), service })
    }
}

#[derive(Clone)]
pub(crate) struct WeakInternalReference {
    original: Weak<dyn InputMethodServiceInternal>,
    service: Weak<dyn ServiceContext>,
}
impl WeakInternalReference {
    pub(crate) fn upgrade(&self) -> Option<InputMethodServiceInternalReference> {
        let service = self.service.upgrade()?;
        let original = self.original.upgrade()?;
        Some(InputMethodServiceInternalReference { original, service })
    }
}
