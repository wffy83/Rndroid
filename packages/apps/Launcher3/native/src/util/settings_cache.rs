// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SettingsCache's per-URI values and per-key strong COW arrays.
use super::listener_list::ListenerList;
use native_application_abi::SharedReference;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{ContentObserverChange,ContentResolver,ContentUri,Context,NativeContentObserverTransport};
use native_handler_runtime::{CallbackFailure,Handler};
use std::{collections::HashMap, sync::{Arc,Mutex,MutexGuard,Weak}};
pub trait OnChangeListener:Send+Sync{
    fn original_identity(&self)->Option<usize>{None}
    fn on_settings_changed(&self,value:bool)->Result<(),CallbackFailure>;
}
#[derive(Clone)]
struct Listener {
    identity: usize,
    callback: Arc<dyn OnChangeListener>,
}
impl Listener {
    fn new(callback: Arc<dyn OnChangeListener>) -> Self {
        Self { identity: identity(&callback), callback }
    }
}

fn identity(callback: &Arc<dyn OnChangeListener>) -> usize {
    callback.original_identity().unwrap_or_else(|| Arc::as_ptr(callback).cast::<()>() as usize)
}
pub(crate) struct SettingsCacheStatics{pub notification_badging:ContentUri,pub rotation_setting:ContentUri,system_prefix:String}
impl SettingsCacheStatics{
    pub fn new()->Result<Arc<Self>,CallbackFailure>{
        let notification_badging=ContentUri::from_uri(&native_settings_app_sdk::secure_uri_for("notification_badging"))
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let rotation_setting=ContentUri::from_uri(&native_settings_app_sdk::rotation_setting_uri())
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let system_prefix=String::from_utf16(&native_settings_app_sdk::system_content_uri().spelling()?).map_err(CallbackFailure::new)?;
        Ok(Arc::new(Self{notification_badging,rotation_setting,system_prefix}))
    }
}
pub struct SettingsCache{
    context: InwardApplicationContext,
    values: Mutex<HashMap<String, bool>>,
    listeners: Mutex<HashMap<String, Arc<ListenerList<Listener>>>>,
    observer: Arc<NativeContentObserverTransport>,
    resolver: ContentResolver,
}
struct Published{cache:Arc<SettingsCache>,_application:SharedReference}
impl SettingsCache{
    pub fn new(context:InwardApplicationContext)->Result<Arc<Self>,CallbackFailure>{
        // super(new Handler()) then the original two field initializers.
        let handler=Handler::new_current()?;
        let values=Mutex::new(HashMap::new());
        let listeners=Mutex::new(HashMap::new());
        let same=Arc::new(Mutex::new(Weak::<Self>::new()));let callback_owner=same.clone();
        let observer=NativeContentObserverTransport::new_fallible_handler_rooted(handler,Arc::new(move||{
            let cache=lock(&callback_owner).upgrade().expect("observer publisher owns cache");
            let application=cache.context.rooted()?.shared_application_reference();
            let published=Published{cache,_application:application};
            Ok(Arc::new(move|change:ContentObserverChange|{let published=&published;
                for uri in change.uris{published.cache.on_change(&uri)?;}Ok(())}))
        }),context.source_binding().reference()).map_err(native_context_sdk::Error::into_callback_failure)?;
        let application=context.rooted()?;
        let resolver=Context::from(&application).content_resolver().map_err(native_context_sdk::Error::into_callback_failure)?;
        let cache=Arc::new(Self{context,values,listeners,observer,resolver});*lock(&same)=Arc::downgrade(&cache);Ok(cache)
    }
    pub fn get(context:&InwardApplicationContext)->Result<Arc<Self>,CallbackFailure>{crate::image::class_fields()?.settings_cache(context)}
    pub fn notification_badging_uri()->Result<ContentUri,CallbackFailure>{Ok(crate::image::class_fields()?.settings_cache_statics()?.notification_badging.clone())}
    pub fn rotation_setting_uri()->Result<ContentUri,CallbackFailure>{Ok(crate::image::class_fields()?.settings_cache_statics()?.rotation_setting.clone())}
    pub fn close(&self)->Result<(),CallbackFailure>{self.resolver.unregister_content_observer(&self.observer).map_err(native_context_sdk::Error::into_callback_failure)}
    pub fn value(&self, uri: &ContentUri, default: i32) -> Result<bool, CallbackFailure> {
        // Uri equality uses the canonical encoded spelling. Keep the lock out of the resolver call.
        if lock(&self.values).contains_key(uri.encoded()) {
            lock(&self.values).get(uri.encoded()).copied().ok_or_else(native_throwable_sdk::null_pointer_failure)
        } else {
            self.update_value(uri, default)
        }
    }
    fn update_value(&self,uri:&ContentUri,default:i32)->Result<bool,CallbackFailure>{
        let key=uri.original_uri().last_path_segment()?.ok_or_else(||CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,"Unpaired: SettingsCache null Settings key")))?;
        let key=String::from_utf16(&key).map_err(CallbackFailure::new)?;
        let prefix=crate::image::class_fields()?.settings_cache_statics()?.system_prefix.clone();let resolver=self.resolver.resolver_client();
        let value=if uri.encoded().starts_with(&prefix){native_settings_app_sdk::system_int(&resolver,&key,default)?==1}
            else{native_settings_app_sdk::secure_int(&resolver,&key,default)?==1};
        let mut values = lock(&self.values);
        if let Some(existing) = values.get_mut(uri.encoded()) {
            *existing = value;
        } else {
            values.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            values.insert(uri.encoded().to_owned(), value);
        }
        Ok(value)
    }
    fn lookup(&self, uri: &ContentUri) -> Option<Arc<ListenerList<Listener>>> {
        lock(&self.listeners).get(uri.encoded()).cloned()
    }
    fn on_change(&self,uri:&ContentUri)->Result<(),CallbackFailure>{
        let value=self.update_value(uri,1)?;
        if !lock(&self.listeners).contains_key(uri.encoded()) { return Ok(()); }
        let list=self.lookup(uri).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let snapshot = list.snapshot();
        for listener in snapshot.iter() {
            listener.callback.on_settings_changed(value)?;
        }
        Ok(())
    }
    pub fn register(&self,uri:&ContentUri,listener:Arc<dyn OnChangeListener>)->Result<(),CallbackFailure>{
        if lock(&self.listeners).contains_key(uri.encoded()) {
            return self.lookup(uri).ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .add(Listener::new(listener));
        }
        let list = Arc::new(ListenerList::new());
        list.add(Listener::new(listener))?;
        let old = {
            let mut listeners = lock(&self.listeners);
            if !listeners.contains_key(uri.encoded()) {
                listeners.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            }
            listeners.insert(uri.encoded().to_owned(), list)
        };
        drop(old);
        self.resolver.register_content_observer(uri,false,self.observer.clone()).map_err(native_context_sdk::Error::into_callback_failure)
    }
    pub fn unregister(&self,uri:&ContentUri,listener:&Arc<dyn OnChangeListener>)->Result<(),CallbackFailure>{
        let list=self.lookup(uri).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let queried_identity = identity(listener);
        if !list.snapshot().iter().any(|entry| entry.identity == queried_identity) {
            return Ok(());
        }
        let removed_identity = identity(listener);
        list.remove_first(|entry| entry.identity == removed_identity)?;
        if list.snapshot().is_empty() {
            let old = lock(&self.listeners).remove(uri.encoded());
            drop(old);
        }
        // Last-list removal deliberately does NOT unregister the observer.
        Ok(())
    }
}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
