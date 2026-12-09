// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NotificationKeyData's selected immutable key fields and mutable count.
//! StatusBarNotification extraction remains on its unselected service consumer.
use std::sync::atomic::{AtomicI32,Ordering};
pub struct NotificationKeyData{
    pub notification_key:Vec<u16>,
    pub shortcut_id:Option<Vec<u16>>,
    pub person_keys_from_notification:Vec<Vec<u16>>,
    count:AtomicI32,
}
impl NotificationKeyData{
    pub(crate) fn new(key:Vec<u16>,shortcut:Option<Vec<u16>>,count:i32,people:Vec<Vec<u16>>)->Self{
        Self{notification_key:key,shortcut_id:shortcut,person_keys_from_notification:people,
            count:AtomicI32::new(count.max(1))}
    }
    pub fn count(&self)->i32{self.count.load(Ordering::Relaxed)}
    pub fn set_count(&self,value:i32){self.count.store(value,Ordering::Relaxed);}
}
