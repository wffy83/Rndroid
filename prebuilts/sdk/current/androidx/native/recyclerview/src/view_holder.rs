// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecyclerView.ViewHolder identity and initial bind state. itemView
//! uses a weak LP backedge. Actual Recycler lists and outward holders own the
//! same itemView explicitly; no field publisher follows the mutable holder.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::adapter::Adapter;
use native_application_abi::Reference;
use native_array_list_client::ArrayList;
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewResult, ViewWeak};
use std::{cell::{Cell, RefCell}, ffi::c_void, rc::{Rc,Weak}};
pub const FLAG_BOUND: i32 = 1;
pub const FLAG_UPDATE: i32 = 2;
pub const FLAG_INVALID: i32 = 4;
pub const FLAG_REMOVED: i32 = 8;
pub const FLAG_NOT_RECYCLABLE: i32 = 16;
pub const FLAG_RETURNED_FROM_SCRAP: i32 = 32;
pub const FLAG_IGNORE: i32 = 128;
pub const FLAG_TMP_DETACHED: i32 = 256;
pub const FLAG_ADAPTER_POSITION_UNKNOWN: i32 = 512;
pub const FLAG_ADAPTER_FULLUPDATE: i32 = 1024;

pub struct ViewHolder {
    item_view: ViewWeak,
    pub position: Cell<i32>, pub old_position: Cell<i32>, pub item_id: Cell<i64>,
    pub item_view_type: Cell<i32>, pub pre_layout_position: Cell<i32>, pub flags: Cell<i32>,
    pub recyclable_count: Cell<i32>, pub in_change_scrap: Cell<bool>,
    pub was_important_for_accessibility: Cell<i32>, pub pending_accessibility_state: Cell<i32>,
    owner: RefCell<Option<ViewWeak>>, pub(crate) binding_adapter: RefCell<Option<Rc<dyn Adapter>>>,
    pub nested_recycler_view: RefCell<Option<ViewWeak>>,
    payloads: RefCell<Option<ArrayList>>,
    scrap_container: RefCell<Option<Weak<crate::recycler::Recycler>>>,
}
/// One actual outward Holder reference, retaining its complete original
/// itemView. Native internal data never stores this outer root into its own LP.
pub struct RootedHolder {
    pub(crate) holder: Rc<ViewHolder>,
    pub(crate) item_view: ViewResult,
}

impl RootedHolder {
    pub fn item_view(&self) -> &ViewResult {
        &self.item_view
    }

    pub fn item_view_type(&self) -> i32 {
        self.holder.item_view_type.get()
    }
}

impl ViewHolder {
    pub fn new(value: Option<ViewResult>) -> Result<RootedHolder, CallbackFailure> {
        let value = value.ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"itemView may not be null".to_utf16_vec())))?;
        let item_view = value.weak_binding()?;
        let holder = Rc::new(Self { item_view, position: Cell::new(-1),
            old_position: Cell::new(-1), item_id: Cell::new(-1), item_view_type: Cell::new(-1),
            pre_layout_position: Cell::new(-1), flags: Cell::new(0), recyclable_count: Cell::new(0),
            in_change_scrap: Cell::new(false), was_important_for_accessibility: Cell::new(0),
            pending_accessibility_state: Cell::new(-1), owner: RefCell::new(None),
            binding_adapter: RefCell::new(None), nested_recycler_view: RefCell::new(None), payloads: RefCell::new(None),
            scrap_container:RefCell::new(None) });
        Ok(RootedHolder { holder, item_view: value })
    }
    pub fn original_view_field(&self) -> &ViewWeak { &self.item_view }
    pub fn is_scrap(&self)->bool{self.scrap_container.borrow().is_some()}
    pub fn set_scrap_container(&self,value:Option<Weak<crate::recycler::Recycler>>,changed:bool){
        let old=self.scrap_container.replace(value);drop(old);self.in_change_scrap.set(changed);
    }
    pub unsafe fn set_is_recyclable(&self,value:bool)->Result<(),CallbackFailure>{
        self.recyclable_count.set(if value{self.recyclable_count.get().wrapping_sub(1)}else{self.recyclable_count.get().wrapping_add(1)});
        if self.recyclable_count.get()<0{self.recyclable_count.set(0);
            let message=format!("isRecyclable decremented below 0: unmatched pair of setIsRecyable() calls for {}",self.original_text()?);
            native_log_output::println(6,Some(&"View".to_utf16_vec()),Some(&message.to_utf16_vec()))?;
        }else if !value&&self.recyclable_count.get()==1{self.add_flags(FLAG_NOT_RECYCLABLE);}
        else if value&&self.recyclable_count.get()==0{self.set_flags(0,FLAG_NOT_RECYCLABLE);}Ok(())
    }
    /// Original selected BaseAllAppsAdapter.ViewHolder has simple name
    /// ViewHolder and inherits Object.hashCode; no requested XML/class name
    /// or temporary lease pointer participates in this diagnostic identity.
    pub fn original_text(&self)->Result<String,CallbackFailure>{
        let mut value=format!("ViewHolder{{{:x} position={} id={}, oldPos={}, pLpos:{}",
            self as *const Self as usize as u32,self.position.get(),self.item_id.get(),
            self.old_position.get(),self.pre_layout_position.get());
        if self.is_scrap(){value.push_str(if self.in_change_scrap.get(){" scrap [changeScrap]"}else{" scrap [attachedScrap]"});}
        if self.has_any_flags(FLAG_INVALID){value.push_str(" invalid");}
        if !self.has_any_flags(FLAG_BOUND){value.push_str(" unbound");}
        if self.has_any_flags(FLAG_UPDATE){value.push_str(" update");}
        if self.has_any_flags(FLAG_REMOVED){value.push_str(" removed");}
        if self.has_any_flags(FLAG_IGNORE){value.push_str(" ignored");}
        if self.has_any_flags(FLAG_TMP_DETACHED){value.push_str(" tmpDetached");}
        let view=self.item_view.rooted()?;
        if self.has_any_flags(FLAG_NOT_RECYCLABLE)||view.view().has_transient_state()?{
            value.push_str(&format!(" not recyclable({})",self.recyclable_count.get()));}
        if self.has_any_flags(FLAG_ADAPTER_POSITION_UNKNOWN|FLAG_INVALID){value.push_str(" undefined adapter position");}
        if view.view().parent()?.is_none(){value.push_str(" no parent");}
        value.push('}');Ok(value)
    }


    /// Retains the original item View after its owner admits this access.
    pub fn rooted(this: &Rc<Self>) -> Result<RootedHolder, CallbackFailure> {
        let item_view = this.item_view.rooted()?;
        Ok(RootedHolder { holder: this.clone(), item_view })
    }
    pub fn set_owner(&self, value: Option<&ViewWeak>) {
        let old=self.owner.replace(value.cloned());drop(old);
    }
    pub fn set_binding_adapter(&self, value: Option<&Rc<dyn Adapter>>) {
        let old = self.binding_adapter.replace(value.cloned());
        drop(old);
    }
    pub fn reference(this: &Rc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Rc::into_raw(this.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) }
    }
    /// # Safety
    /// Same original MAIN object loan and complete enclosing fields/source.
    pub unsafe fn acquire(reference: &Reference) -> Result<Rc<Self>, CallbackFailure> {
        if !reference.has_class(REFERENCE_CLASS.identity()) {
            return Err(native_throwable_sdk::class_cast_message(Some(
                &"Object cannot be cast to androidx.recyclerview.widget.RecyclerView$ViewHolder".to_utf16_vec())));
        }
        Rc::increment_strong_count(reference.as_ptr().cast::<Self>()); Ok(Rc::from_raw(reference.as_ptr().cast::<Self>()))
    }
    pub fn layout_position(&self) -> i32 {
        if self.pre_layout_position.get() == -1 { self.position.get() } else { self.pre_layout_position.get() }
    }
    pub fn has_any_flags(&self, flags: i32) -> bool { self.flags.get() & flags != 0 }
    pub fn add_flags(&self, flags: i32) { self.flags.set(self.flags.get() | flags); }
    pub fn set_flags(&self, flags: i32, mask: i32) { self.flags.set((self.flags.get() & !mask) | (flags & mask)); }
    pub fn clear_old_position(&self) { self.old_position.set(-1); self.pre_layout_position.set(-1); }
    pub fn save_old_position(&self) { if self.old_position.get() == -1 { self.old_position.set(self.position.get()); } }
    pub fn is_attached_to_transition_overlay(&self) -> Result<bool, CallbackFailure> {
        let view = self.item_view.rooted()?;
        if view.view().parent()?.is_none() { return Ok(false); }
        let parent = view.view().parent()?;
        let owner = self.owner.borrow().clone();
        Ok(match (parent, owner) { (None, None) => false,
            (Some(parent), Some(owner)) => !parent.is_same_view(&owner), _ => true })
    }
    pub fn reset_internal(&self) -> Result<(), CallbackFailure> {
        self.flags.set(0); self.position.set(-1); self.old_position.set(-1); self.item_id.set(-1);
        self.pre_layout_position.set(-1); self.recyclable_count.set(0);
        // Shadowed/shadowing holder fields have no selected writer while the
        // original AllApps item animator is null. They remain the original null.
        self.clear_payload()?;
        self.was_important_for_accessibility.set(0); self.pending_accessibility_state.set(-1);
        let nested = self.nested_recycler_view.borrow().clone();
        if nested.is_some() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "positive nested RecyclerView reset ancestry is not paired")));
        }
        Ok(())
    }
    pub fn clear_payload(&self) -> Result<(), CallbackFailure> {
        let payloads = self.payloads.borrow().clone();
        if let Some(payloads) = payloads { payloads.clear()?; }
        self.flags.set(self.flags.get() & !FLAG_ADAPTER_FULLUPDATE); Ok(())
    }
    pub fn add_full_update_payload(&self) { self.add_flags(FLAG_ADAPTER_FULLUPDATE); }
    pub fn validate_selected_payloads(&self) -> Result<(), CallbackFailure> {
        if self.has_any_flags(FLAG_ADAPTER_FULLUPDATE) { return Ok(()); }
        let payloads = self.payloads.borrow().clone();
        if payloads.map(|values| values.size()).transpose()?.unwrap_or(0) != 0 {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "positive non-null RecyclerView payload list is not paired")));
        }
        Ok(())
    }
    pub unsafe fn offset_position(&self, offset: i32, apply_to_pre_layout: bool) -> Result<(), CallbackFailure> {
        if self.old_position.get() == -1 { self.old_position.set(self.position.get()); }
        if self.pre_layout_position.get() == -1 { self.pre_layout_position.set(self.position.get()); }
        if apply_to_pre_layout { self.pre_layout_position.set(self.pre_layout_position.get().wrapping_add(offset)); }
        self.position.set(self.position.get().wrapping_add(offset));
        let view = self.item_view.rooted()?;
        if let Some(params) = view.view().layout_params()? {
            crate::layout_params::with_params(&params, |params| { params.insets_dirty.set(true); Ok(()) })?;
        }
        Ok(())
    }
    pub unsafe fn flag_removed_and_offset_position(&self,new_position:i32,offset:i32,apply_to_pre_layout:bool)->Result<(),CallbackFailure>{
        self.add_flags(FLAG_REMOVED);self.offset_position(offset,apply_to_pre_layout)?;
        self.position.set(new_position);Ok(())
    }
}
// API: M:java.util.Collection#add(E)
unsafe extern "C" fn retain(data: *const c_void) { Rc::increment_strong_count(data.cast::<ViewHolder>()); }
// API: M:java.util.Collection#add(E)
unsafe extern "C" fn release(data: *const c_void) { drop(Rc::from_raw(data.cast::<ViewHolder>())); }

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
