// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AccessibilityDelegateCompat/AccessibilityDelegateAdapter objects.
//! These are APP-library classes, not substitutes for Frame's delegate owner.
//! The finite first-layout path constructs, unwraps and assigns the bridge;
//! accessibility event/NodeInfo callback bodies remain separately unpaired.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_view_client::{AccessibilityDelegate, AccessibilityDelegateClass, AccessibilityDelegateMember, View, ViewWeak};
use once_cell::sync::OnceCell;
use std::{cell::RefCell,ffi::c_void,rc::{Rc,Weak},sync::Arc};
pub const BRIDGE_NAME:&str="androidx.core.view.AccessibilityDelegateCompat$AccessibilityDelegateAdapter";
static BRIDGE: AccessibilityDelegateClass<Bridge> = AccessibilityDelegateClass::new(BRIDGE_NAME);

/// One actual class-static DEFAULT_DELEGATE per APP, supplied by its existing
/// class-static image fields, not another platform singleton or per-RV copy.
#[derive(Clone)]
pub struct CompatClassFields(Arc<Statics>);
struct Statics{default:OnceCell<AccessibilityDelegateMember>}
impl CompatClassFields{
    pub fn new()->Self{Self(Arc::new(Statics{default:OnceCell::new()}))}
    fn default(&self)->Result<AccessibilityDelegateMember,CallbackFailure>{
        self.0.default.get_or_try_init(||Ok(AccessibilityDelegate::new()?.into_member())).cloned()
    }
}
pub struct Compat{
    _original:AccessibilityDelegateMember,
    /// The selected Recycler subclass owns its ItemDelegate after its super
    /// constructor. ItemDelegate's inward parent edge is kept by the SAME RV
    /// constructor's View source during actual invocation.
    item:RefCell<Option<CompatReference>>,
    recycler_delegate:RefCell<Option<Weak<Compat>>>,
}
/// Same original Compat identity plus its strong mBridge reference. A Frame
/// bridge holds Compat's data; data does not hold its own Frame bridge Arc.
/// Every real Compat alias holds this field carrier, and a bridge getter loan
/// reissues it from the SAME allocating Frame Member. No strong Rc cycle.
#[derive(Clone)]
pub struct CompatReference{value:Rc<Compat>,bridge:AccessibilityDelegateMember}
struct Bridge{compat:Rc<Compat>}
impl CompatReference{
    pub fn new(statics:&CompatClassFields,enclosing:Option<&ViewWeak>)->Result<Self,CallbackFailure>{
        let original=statics.default()?;Self::from_original(original,enclosing)
    }
    fn from_original(original:AccessibilityDelegateMember,enclosing:Option<&ViewWeak>)->Result<Self,CallbackFailure>{
        let value=Rc::new(Compat{_original:original,item:RefCell::new(None),recycler_delegate:RefCell::new(None)});
        let bridge = BRIDGE.for_view(Bridge { compat: value.clone() }, enclosing)?.into_member();
        // Bridge owns the actual Compat data; Compat owns its original/item.
        // No graph publication is needed for a later item replacement.
        Ok(Self{value,bridge})
    }
    pub fn same_instance(&self,other:&Self)->bool{Rc::ptr_eq(&self.value,&other.value)}
    pub fn bridge(&self)->Result<AccessibilityDelegate,CallbackFailure>{self.bridge.rooted()}
    pub fn set_item(&self,item:CompatReference)->Result<(),CallbackFailure>{
        let old=self.value.item.replace(Some(item));
        drop(old);
        Ok(())
    }
    pub fn item(&self)->Option<Self>{self.value.item.borrow().clone()}
    /// Original ItemDelegate.mRecyclerViewDelegate assignment, after its map
    /// initializer. Its one enclosing RV owns both delegates; every bridge
    /// accepts that RV at actual API escape. Passive Compat data aliases do
    /// not implicitly retain the UI graph.
    pub fn set_recycler_delegate(&self,parent:&Self){let old=self.value.recycler_delegate.replace(Some(Rc::downgrade(&parent.value)));drop(old);}
    /// Original ViewCompat.getAccessibilityDelegate: unwrap its own adapter,
    /// otherwise construct a fresh Compat wrapper around the same old delegate.
    pub fn get(view:&View)->Result<Option<Self>,CallbackFailure>{
        let Some(delegate)=view.get_accessibility_delegate()?else{return Ok(None);};
        let recovered = BRIDGE.with(&delegate, |fields| {
            Ok(fields.map(|fields| fields.compat.clone()))
        })?;
        let member=delegate.into_member();
        match recovered{Some(value)=>Ok(Some(Self{value,bridge:member})),None=>Ok(Some(Self::from_original(member,None)?))}
    }
    /// Original ViewCompat null setter preserves a pre-existing Compat bridge
    /// by allocating the original fresh default wrapper, not setting null.
    pub fn set(view:&View,value:Option<&Self>,statics:&CompatClassFields)->Result<(),CallbackFailure>{
        let mut replacement=None;
        if value.is_none(){if let Some(previous)=view.get_accessibility_delegate()?{
            if BRIDGE.has_declaration(&previous)? {
                replacement=Some(Self::new(statics,None)?);
            }
        }}
        let bridge=value.or(replacement.as_ref()).map(|value|value.bridge()).transpose()?;
        view.set_accessibility_delegate(bridge.as_ref())
    }
    /// Same owned Compat data for the Core Map value. Actual outward bridge
    /// use accepts the original enclosing owner at that boundary.
    pub fn reference(&self)->Reference{unsafe { Reference::from_class_parts(Rc::into_raw(Rc::new(self.clone())).cast(), retain_compat, release_compat, REFERENCE_CLASS.identity()) }}
    pub unsafe fn acquire(value:&Reference)->Result<Self,CallbackFailure>{
        if !value.has_class(REFERENCE_CLASS.identity()){return Err(invalid());}
        Ok((*value.as_ptr().cast::<Self>()).clone())
    }
}
// API: M:java.util.AbstractMap#put(K,V)
unsafe extern "C" fn retain_compat(data:*const c_void){Rc::increment_strong_count(data.cast::<CompatReference>());}
// API: M:java.util.AbstractMap#put(K,V)
unsafe extern "C" fn release_compat(data:*const c_void){drop(Rc::from_raw(data.cast::<CompatReference>()));}
fn invalid()->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,"same original AccessibilityDelegateCompat bridge/identity required"))}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
