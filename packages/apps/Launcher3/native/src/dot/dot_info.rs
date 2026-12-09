// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DotInfo. Same NotificationKeyData allocations survive update/removal.
use crate::notification::notification_key_data::NotificationKeyData;
use std::sync::{Arc,Mutex};
struct Fields{keys:Vec<Arc<NotificationKeyData>>,total_count:i32}
pub struct DotInfo{fields:Mutex<Fields>}
impl DotInfo{
    pub fn new()->Self{Self{fields:Mutex::new(Fields{keys:Vec::new(),total_count:0})}}
    pub fn add_or_update_notification_key(&self,key:Arc<NotificationKeyData>)->bool{
        let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(previous)=fields.keys.iter().find(|value|value.notification_key==key.notification_key).cloned(){
            if previous.count()==key.count(){return false;}
            fields.total_count=fields.total_count.wrapping_sub(previous.count());
            fields.total_count=fields.total_count.wrapping_add(key.count());
            previous.set_count(key.count());true
        }else{
            fields.keys.push(key.clone());fields.total_count=fields.total_count.wrapping_add(key.count());true
        }
    }
    pub fn remove_notification_key(&self,key:&NotificationKeyData)->bool{
        let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(index)=fields.keys.iter().position(|value|value.notification_key==key.notification_key)else{return false;};
        let retired=fields.keys.remove(index);
        // Original subtracts the argument count, not the removed object's count.
        fields.total_count=fields.total_count.wrapping_sub(key.count());drop(fields);drop(retired);true
    }
    pub fn notification_keys(&self)->Vec<Arc<NotificationKeyData>>{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keys.clone()
    }
    pub fn notification_count(&self)->i32{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).total_count.min(999)
    }
}
