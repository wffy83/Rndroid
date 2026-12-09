// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ViewInfoStore's real original library maps. AllApps removes the default
//! animator before layout, so pre/post animation records have no selected
//! writer; reads still query these actual maps, never a constant cache miss.
use crate::view_holder::ViewHolder;
use native_androidx_collection::{Key, LongSparseArray, SimpleArrayMap};
use native_androidx_core::pools::SimplePool;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::{cell::RefCell, rc::Rc, sync::{Arc,Mutex}};
struct HolderKey(Rc<ViewHolder>);
impl PartialEq for HolderKey{fn eq(&self,other:&Self)->bool{Rc::ptr_eq(&self.0,&other.0)}}
impl Eq for HolderKey{}
impl Key for HolderKey{fn hash_code(&self)->i32{Rc::as_ptr(&self.0) as usize as i32}}
struct InfoFields{flags:i32,pre_info:Option<[i32;4]>,post_info:Option<[i32;4]>}
struct InfoRecord{fields:Mutex<InfoFields>}
static INFO_POOL:OnceCell<Mutex<SimplePool<Arc<InfoRecord>>>>=OnceCell::new();
pub struct ViewInfoStore{
    layout_holders:RefCell<SimpleArrayMap<HolderKey,Arc<InfoRecord>>>,
    old_changed_holders:RefCell<LongSparseArray<Rc<ViewHolder>>>,
}
impl ViewInfoStore{
    pub fn new()->Result<Self,CallbackFailure>{
        let layout_holders=SimpleArrayMap::new();let old_changed_holders=LongSparseArray::new()?;
        Ok(Self{layout_holders:RefCell::new(layout_holders),old_changed_holders:RefCell::new(old_changed_holders)})
    }
    pub fn clear(&self){
        let old=self.layout_holders.borrow_mut().clear();drop(old);
        let old=self.old_changed_holders.borrow_mut().clear();drop(old);
    }
    pub fn remove_from_disappeared(&self,holder:&Rc<ViewHolder>){
        let record=self.layout_holders.borrow().get(&HolderKey(holder.clone())).cloned();
        if let Some(record)=record{record.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags&=!1;}
    }
    pub fn remove_view_holder(&self,holder:&Rc<ViewHolder>)->Result<(),CallbackFailure>{
        let mut index=self.old_changed_holders.borrow_mut().size() as i32-1;
        while index>=0{
            let same=self.old_changed_holders.borrow_mut().value_at(index)?.map_or(false,|value|Rc::ptr_eq(value,holder));
            if same{let old=self.old_changed_holders.borrow_mut().remove_at(index)?;drop(old);break;}index-=1;
        }
        if self.layout_holders.borrow().index_of_key(&HolderKey(holder.clone())).is_some(){
            return Err(boundary("positive ViewInfoStore animation-record removal is not paired"));
        }
        Ok(())
    }
    pub fn process(&self)->Result<(),CallbackFailure>{
        if self.layout_holders.borrow().size()!=0{return Err(boundary("positive ViewInfoStore animator processing is not paired"));}Ok(())
    }
    pub fn on_detach(&self)->Result<(),CallbackFailure>{
        let pool=INFO_POOL.get_or_try_init(||SimplePool::new(20).map(Mutex::new))?;
        // Original InfoRecord.drainCache; pooled records contain only cleared
        // scalar ItemHolderInfo, never a Holder/View/callback under this guard.
        while let Some(value)=pool.lock().unwrap_or_else(std::sync::PoisonError::into_inner).acquire(){drop(value);}
        Ok(())
    }
}
fn boundary(message:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,message))}
