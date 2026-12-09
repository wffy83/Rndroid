// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same existing Root Arc / Weak binding. No Root lookup, table or copied state.
use crate::native_view_root_impl::{ViewRootReference,ViewRootBinding,root_abi};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::Arc};
struct RootApi { root: ViewRootReference }
impl ViewRootReference{
    /// Identity of this actual Root allocation, independent of its API wrappers.
    pub fn allocation_identity(&self)->usize{Arc::as_ptr(&self.0).cast::<()>()as usize}
    /// Issues an independent strong lease of this same Root through its resident
    /// retain/release pair. UI operations still belong to the original Looper;
    /// this wrapper neither copies Root state nor schedules a thread handoff.
    pub fn as_api_reference(&self)->Reference{
        unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(RootApi { root: self.clone() })).cast(),retain_root,release_root, ROOT_REFERENCE_CLASS.identity()) }
    }
    /// # Safety
    /// Borrowed live API result from this exact resident issuer.
    pub unsafe fn from_api_reference(reference:&Reference)->Result<Self,CallbackFailure>{
        if !reference.has_class(ROOT_REFERENCE_CLASS.identity()){return Err(invalid());}
        Ok((*reference.as_ptr().cast::<RootApi>()).root.clone())
    }
    /// Pairs the outward API lease with inward metadata for that same allocation.
    pub fn api_object(&self)->root_abi::Object{
        root_abi::Object{member:self.inward_binding().api_member(),object:self.as_api_reference()}
    }
}
impl ViewRootBinding{
    /// Same Root allocation identity from the weak binding, without promotion or
    /// dereferencing a retired Root. It is only an ancestry/equality identity.
    pub fn allocation_identity(&self)->usize{self.0.as_ptr().cast::<()>()as usize}
    /// Retains only this inward weak-binding metadata through its resident issuer;
    /// the returned field reference does not itself keep the Root alive.
    pub fn field_reference(&self)->Reference{
        unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(self.clone())).cast(),retain_member,release_member, MEMBER_REFERENCE_CLASS.identity()) }
    }
    /// Publishes this same inward binding, allocation identity and fallible
    /// promotion callback. The callback borrows metadata through RETURN and
    /// transfers either an outward Root lease or an owned failure.
    pub fn api_member(&self)->root_abi::Member{
        // The resident field holds an Arc of a Weak<dyn ConfigurationRoot>.
        // Its retain and release can run on any thread; the outward Root is separate.
        let object = unsafe { SharedReference::from_owned(self.field_reference()) };
        root_abi::Member{object,identity:self.allocation_identity(),root:root_member}
    }
    /// # Safety
    /// Actual resident Root metadata, borrowed until this validation returns.
    pub unsafe fn from_field_reference(reference:&Reference)->Result<Self,CallbackFailure>{
        if !reference.has_class(MEMBER_REFERENCE_CLASS.identity()){return Err(invalid());}
        Ok((*reference.as_ptr().cast::<ViewRootBinding>()).clone())
    }
}
// API: M:android.view.View#getViewRootImpl()
unsafe extern "C" fn retain_root(data:*const c_void){Arc::increment_strong_count(data.cast::<RootApi>());}
// API: M:android.view.View#getViewRootImpl()
unsafe extern "C" fn release_root(data:*const c_void){drop(Arc::from_raw(data.cast::<RootApi>()));}
// API: M:android.view.View#getViewRootImpl()
unsafe extern "C" fn retain_member(data:*const c_void){Arc::increment_strong_count(data.cast::<ViewRootBinding>());}
// API: M:android.view.View#getViewRootImpl()
unsafe extern "C" fn release_member(data:*const c_void){drop(Arc::from_raw(data.cast::<ViewRootBinding>()));}
// API: M:android.view.View#getViewRootImpl()
unsafe extern "C" fn root_member(data:*const c_void,output:*mut Reference)->*mut c_void{
    let result=(||{
        let root=(*data.cast::<ViewRootBinding>()).rooted().ok_or_else(invalid)?;
        output.write(root.into_owned()?.as_api_reference());Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
fn invalid()->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
    "original non-null ViewRootImpl binding retired or has another issuer"))}

static MEMBER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static ROOT_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
