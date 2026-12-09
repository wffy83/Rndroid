// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Workspace's original screen order and its SAME inherited PagedView page
//! field. All UI insertion/removal and MODEL page projection share these fields.
use crate::{paged_view::pages::PageState,util::int_set::IntSet};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,Mutex};
pub const EXTRA_EMPTY_SCREEN_ID:i32=-201;
pub const EXTRA_EMPTY_SCREEN_SECOND_ID:i32=-200;
pub struct ScreenOrder{
    ids:Mutex<crate::util::int_array::IntArray>,
    paged:Arc<PageState>,
}
impl ScreenOrder{
    pub fn new(paged:Arc<PageState>)->Result<Self,CallbackFailure>{Ok(Self{ids:Mutex::new(crate::util::int_array::IntArray::new()?),paged})}
    pub fn size(&self)->i32{self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size()}
    pub fn get(&self,index:i32)->Result<i32,CallbackFailure>{self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index)}
    pub fn index_of(&self,id:i32)->Result<i32,CallbackFailure>{self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).index_of(id)}
    pub fn add(&self,index:i32,id:i32)->Result<(),CallbackFailure>{self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).add(index,id)}
    pub fn clear(&self){self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();}
    pub fn remove_index(&self,index:i32)->Result<(),CallbackFailure>{self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove_index(index)}
    pub fn remove_value(&self,id:i32)->Result<(),CallbackFailure>{
        let mut ids=self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let index=ids.index_of(id)?;if index>=0{ids.remove_index(index)?;}Ok(())
    }
    pub fn screen_id_for_page_index(&self,index:i32)->Result<i32,CallbackFailure>{
        let ids=self.ids.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if index>=0&&index<ids.size(){ids.get(index)}else{Ok(-1)}
    }
    pub fn current_page_screen_ids(&self)->Result<IntSet,CallbackFailure>{
        let mut set=IntSet::new();set.add(self.screen_id_for_page_index(self.paged.current_page())?);Ok(set)
    }
}
pub fn screen_pair(screen_id:i32)->i32{
    if screen_id==EXTRA_EMPTY_SCREEN_ID{EXTRA_EMPTY_SCREEN_SECOND_ID}
    else if screen_id==EXTRA_EMPTY_SCREEN_SECOND_ID{EXTRA_EMPTY_SCREEN_ID}
    else if screen_id%2==0{screen_id.wrapping_add(1)}else{screen_id.wrapping_sub(1)}
}
