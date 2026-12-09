// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ItemInstallQueue startup/read/flags/flush. Both class lookup and
//! queued flush retain their original Application; no Launcher/Main Rc crosses
//! MODEL and no active-queue input is replaced by an empty list.
use crate::{model::data::item_info::ItemInfo,shortcuts::shortcut_key::ShortcutKey,
    util::{persisted_item_array::PersistedItemArray,looper_executor::Runnable}};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,Mutex,MutexGuard,atomic::{AtomicI32,Ordering}};

struct PendingInstallShortcutInfo{info:ItemInfo,intent:native_intent_sdk::Intent}
pub struct ItemInstallQueue{
    storage:PersistedItemArray<Arc<PendingInstallShortcutInfo>>,
    context:InwardApplicationContext,
    disabled:AtomicI32,
    items:Mutex<Option<Vec<Arc<PendingInstallShortcutInfo>>>>,
}
impl ItemInstallQueue{
    pub fn new(context:InwardApplicationContext)->Result<Arc<Self>,CallbackFailure>{
        // Original field initialization occurs before mContext assignment;
        // no file read, PackageManager or Launcher getter belongs here.
        let storage=PersistedItemArray::new("apps_to_install");
        Ok(Arc::new(Self{storage,context,disabled:AtomicI32::new(0),items:Mutex::new(None)}))
    }
    pub fn get(context:&InwardApplicationContext)->Result<Arc<Self>,CallbackFailure>{
        crate::image::class_fields()?.item_install_queue(context)
    }
    pub fn pause_model_push(&self,flag:i32){self.disabled.fetch_or(flag,Ordering::Relaxed);}
    pub fn resume_model_push(self:&Arc<Self>,flag:i32)->Result<(),CallbackFailure>{
        self.disabled.fetch_and(!flag,Ordering::Relaxed);self.flush_install_queue()
    }
    fn flush_install_queue(self:&Arc<Self>)->Result<(),CallbackFailure>{
        if self.disabled.load(Ordering::Relaxed)!=0{return Ok(());}
        let application=self.context.rooted()?;let source=application.shared_application_reference();
        let queue=self.clone();
        crate::image::class_fields()?.executors(&self.context)?.model.post(
            Runnable::new(move||queue.flush_queue_in_background()),&source)
    }
    fn ensure_loaded(&self)->Result<(),CallbackFailure>{
        if lock(&self.items).is_none(){
            // UserCache.INSTANCE's method reference is evaluated by this
            // actual overload before openRead, including real FNF reads.
            let items=self.storage.read_default_user(&self.context,&mut |_kind,_user,_intent|
                Err(unpaired("Unpaired: positive pending-install decode")))?;
            let retired=lock(&self.items).replace(items);drop(retired);
        }Ok(())
    }
    pub fn get_pending_shortcuts(self:&Arc<Self>,user:i32)->Result<PendingShortcuts,CallbackFailure>{
        self.ensure_loaded()?;Ok(PendingShortcuts{queue:self.clone(),user,index:0})
    }
    fn flush_queue_in_background(&self)->Result<(),CallbackFailure>{
        // Exact original first operation. CreatedLauncher is the SAME weak
        // tracked Launcher promoted with its independent full Activity root;
        // it is not AppState and does not touch a MAIN Rc on this thread.
        let Some(_launcher)=crate::launcher::Launcher::created_activity()?else{return Ok(());};
        self.ensure_loaded()?;
        if lock(&self.items).as_ref().expect("loaded queue").is_empty(){return Ok(());}
        // Only actual positive persisted items can select getItemInfo→add/bind
        // and later clear/delete; none of those mutations is fabricated here.
        Err(unpaired("Unpaired: nonempty ItemInstallQueue item conversion/add-and-bind"))
    }
}
/// Original lazy stream projection: pending ShortcutKey getters are evaluated
/// by the terminal collector after its model-item prefix, not eagerly while
/// creating the pending stream (which would change error/side-effect order).
pub struct PendingShortcuts{queue:Arc<ItemInstallQueue>,user:i32,index:usize}
impl PendingShortcuts{
    pub fn next(&mut self)->Result<Option<ShortcutKey>,CallbackFailure>{
        loop{
            let next=lock(&self.queue.items).as_ref().expect("loaded queue").get(self.index).cloned();
            let Some(next)=next else{return Ok(None);};self.index+=1;
            if next.info.item_type==crate::launcher_settings::ITEM_TYPE_DEEP_SHORTCUT&&next.info.user==self.user{
                return ShortcutKey::from_intent(Some(&next.intent),self.user).map(Some);
            }
        }
    }
}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
fn unpaired(text:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,text))}
