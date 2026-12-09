// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseIconCache state shared by this APP's IconCache. The Framework
//! retains the actual Handler, locale objects, PackageManager and SQLite owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{bitmap_info::BitmapInfo, icon_db::IconDb};
use crate::util::flag_op::FlagOp;
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, PackageManager};
use native_handler_runtime::{CallbackFailure, Handler, MessageQueue};
use native_locale_list_client::LocaleList;
use native_monitor_client::Monitor;
use std::{collections::{BTreeMap, HashMap}, sync::{Arc, Mutex, MutexGuard}};

/// The two original BaseIconCache abstract calls reached by its database-read
/// path. IconCache supplies these on the SAME subclass object; this is not a
/// second cache, service or dependency-ready interface.
pub trait BaseIconCacheCallbacks {
    fn serial_number_for_user(&self, user: i32) -> Result<i64, CallbackFailure>;
    fn icon_factory(&self) -> Result<super::launcher_icons::LauncherIcons, CallbackFailure>;
    fn icon_system_state_for_package(&self,package:&[u16])->Result<Vec<u16>,CallbackFailure>;
}

pub const EMPTY_CLASS_NAME: &str = ".";
#[derive(Clone, Eq, Hash, PartialEq)]
pub struct ComponentKey {
    pub package: Vec<u16>,
    pub class: Vec<u16>,
    pub user: i32,
}
pub struct CacheEntry {
    pub bitmap: Arc<BitmapInfo>,
    pub title: Option<Vec<u16>>,
    pub content_description: Option<Vec<u16>>,
}
impl CacheEntry {
    pub fn new() -> Result<Self, CallbackFailure> {
        Ok(Self { bitmap: BitmapInfo::low_res_info()?, title: Some(Vec::new()),
            content_description: Some(Vec::new()) })
    }
}
pub struct BaseIconCache {
    context: InwardApplicationContext,
    package_manager: Option<PackageManager>,
    worker_handler: Handler,
    bg_queue: MessageQueue,
    db_file_name: Option<Vec<u16>>,
    monitor: Monitor,
    state: Mutex<State>,
}
struct State {
    // None is the original no-memory dummy Map, not an empty replacement for
    // a real cache. Its put returns the supplied value and retains no entry.
    cache: Option<HashMap<ComponentKey, Arc<Mutex<CacheEntry>>>>,
    icon_dpi: i32,
    icon_db: Arc<IconDb>,
    locale_list: LocaleList,
    system_state: Vec<u16>,
    default_icon: Option<Arc<BitmapInfo>>,
    user_flag_operations: BTreeMap<i32, FlagOp>,
    user_format_strings: BTreeMap<i32, Option<Vec<u16>>>,
}
impl BaseIconCache {
    pub fn new(context: InwardApplicationContext, db_file_name: Option<Vec<u16>>,
        bg_queue: MessageQueue, icon_dpi: i32, icon_pixel_size: i32,
        in_memory_cache: bool) -> Result<Self, CallbackFailure> {
        // Original initialized field precedes the constructor's PM and Handler.
        let empty_locale_list = LocaleList::empty();
        let application = context.rooted()?;
        let sdk = Context::from(&application);
        let package_manager = sdk.package_manager()
            .map_err(|cause| cause.into_callback_failure())?;
        let worker_handler = Handler::new_on_queue(Some(&bg_queue))?;
        let cache = in_memory_cache.then(|| HashMap::with_capacity(50));
        let _ = empty_locale_list;
        let locale_list = sdk.context_resources()
            .map_err(|cause| cause.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .configuration()?.locales()?;
        let mut system_state = locale_list.to_language_tags()?;
        system_state.push(b',' as u16);
        system_state.extend(native_build_version::sdk_int()?
            .to_string().encode_utf16());
        // The helper is constructed here, but the original named cache DB is
        // still opened lazily by its first readable/writable call.
        let icon_db = Arc::new(IconDb::new(context.clone(), db_file_name.as_deref(), icon_pixel_size)?);
        Ok(Self { context, package_manager, worker_handler, bg_queue, db_file_name,
            monitor: Monitor::new(), state: Mutex::new(State { cache, icon_dpi, icon_db,
                locale_list, system_state, default_icon: None,
                user_flag_operations: BTreeMap::new(), user_format_strings: BTreeMap::new() }) })
    }
    pub fn application_context(&self) -> &InwardApplicationContext { &self.context }
    pub fn package_manager(&self) -> Option<&PackageManager> { self.package_manager.as_ref() }
    pub fn worker_handler(&self) -> &Handler { &self.worker_handler }
    pub fn bg_queue(&self) -> &MessageQueue { &self.bg_queue }
    /// Original private assertWorkerThread is NOT the studio-only Launcher
    /// Preconditions helper. It compares the real current Looper in release too.
    pub(crate) fn assert_worker_thread(&self) -> Result<(), CallbackFailure> {
        if native_handler_runtime::Looper::current_queue().as_ref()
            .map_or(false, |current| current.is_same_queue(&self.bg_queue)) { return Ok(()); }
        let mut message = "Cache accessed on wrong thread ".to_utf16_vec();
        // Original second myLooper call occurs only while building the error.
        match native_handler_runtime::Looper::current_queue() {
            None => message.extend("null".encode_utf16()),
            Some(current) => message.extend(current.looper_to_string()?),
        }
        Err(native_throwable_sdk::illegal_state_message(Some(&message)))
    }
    pub fn monitor(&self) -> &Monitor { &self.monitor }
    pub fn icon_dpi(&self) -> i32 { lock(&self.state).icon_dpi }
    pub fn icon_db(&self) -> Arc<IconDb> { lock(&self.state).icon_db.clone() }
    pub fn locale_list(&self) -> LocaleList { lock(&self.state).locale_list.clone() }
    pub fn icon_system_state(&self) -> Vec<u16> { lock(&self.state).system_state.clone() }
    pub fn update_system_state(&self) -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        let next_locales = Context::from(&application).context_resources()
            .map_err(|cause| cause.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .configuration()?.locales()?;
        // Java assigns mLocaleList BEFORE reading its cached representation or
        // Build.VERSION. A failure below retains this successfully set prefix.
        let retired = std::mem::replace(&mut lock(&self.state).locale_list, next_locales.clone());
        drop(retired);
        let mut next_state = next_locales.to_language_tags()?;
        next_state.push(b',' as u16);
        next_state.extend(native_build_version::sdk_int()?
            .to_string().encode_utf16());
        let (retired_state, retired_formats) = {
            let mut state = lock(&self.state);
            (std::mem::replace(&mut state.system_state, next_state),
                std::mem::take(&mut state.user_format_strings))
        };
        drop(retired_state);
        drop(retired_formats);
        Ok(())
    }
    pub fn update_icon_params_bg(&self, icon_dpi: i32, icon_pixel_size: i32)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let (default_icon, operations, old_db) = {
            let mut state = lock(&self.state);
            state.icon_dpi = icon_dpi;
            (state.default_icon.take(), std::mem::take(&mut state.user_flag_operations),
                state.icon_db.clone())
        };
        drop(default_icon);
        drop(operations);
        old_db.clear()?;
        old_db.close()?;
        let next_db = Arc::new(IconDb::new(self.context.clone(), self.db_file_name.as_deref(),
            icon_pixel_size)?);
        let (old_db, entries) = {
            let mut state = lock(&self.state);
            let old_db = std::mem::replace(&mut state.icon_db, next_db);
            let entries = state.cache.as_mut().map(std::mem::take);
            (old_db, entries)
        };
        drop(old_db);
        drop(entries);
        Ok(())
    }
    pub fn cached_entry(&self, key: &ComponentKey) -> Option<Arc<Mutex<CacheEntry>>> {
        lock(&self.state).cache.as_ref().and_then(|cache| cache.get(key).cloned())
    }
    pub fn put_entry(&self, key: ComponentKey, entry: Arc<Mutex<CacheEntry>>)
        -> Option<Arc<Mutex<CacheEntry>>> {
        let mut state = lock(&self.state);
        match state.cache.as_mut() {
            Some(cache) => cache.insert(key, entry),
            None => Some(entry),
        }
    }
    pub fn remove(&self, key: &ComponentKey) {
        let _monitor = self.monitor.enter();
        let retired = lock(&self.state).cache.as_mut().and_then(|cache| cache.remove(key));
        drop(retired);
    }
    pub fn remove_package_from_memory(&self, package: &[u16], user: i32) {
        let retired = {
            let mut state = lock(&self.state);
            state.cache.as_mut().map(|cache| {
                let keys = cache.keys().filter(|key| key.package == package && key.user == user)
                    .cloned().collect::<Vec<_>>();
                keys.iter().filter_map(|key| cache.remove(key)).collect::<Vec<_>>()
            })
        };
        drop(retired);
    }
    /// Original synchronized addIconToDBAndMemCache, retaining the same entry
    /// on a high-resolution hit and publishing the original prefix before IO.
    pub fn add_icon_to_db_and_mem_cache<T>(&self,owner:&impl BaseIconCacheCallbacks,
        object:&T,logic:&dyn super::caching_logic::CachingLogic<T>,package:&native_context_sdk::PackageInfoObject,
        serial:i64,replace_existing:bool)->Result<(),CallbackFailure>{
        let _monitor=self.monitor.enter();
        let user=logic.user(object)?;let component=logic.component(object)?;
        let key=ComponentKey{package:component.package_name()?,class:component.class_name()?,user};
        let entry=if !replace_existing{
            let entry=self.cached_entry(&key);
            match entry{
                Some(entry)=>{let bitmap=lock(&entry).bitmap.clone();
                    if bitmap.is_null_or_low_res()?{None}else{Some(entry)}},None=>None,
            }
        }else{None};
        let entry=match entry{
            Some(entry)=>entry,
            None=>{let entry=Arc::new(Mutex::new(CacheEntry::new()?));
                let bitmap=logic.load_icon(&self.context,object)?;
                let retired=std::mem::replace(&mut lock(&entry).bitmap,bitmap);drop(retired);entry},
        };
        let bitmap=lock(&entry).bitmap.clone();if bitmap.is_null_or_low_res()?{return Ok(());}
        let title=match logic.label(object)?{
            Some(title)=>title,
            None=>{native_log_wtf::wtf_message(native_log_wtf::MAIN,"BaseIconCache",
                &format!("No label returned from caching logic instance: {}",logic.diagnostic_text()?))
                .map_err(native_log_wtf::LogPrintFailure::into_callback_failure)?;Vec::new()},
        };
        let retired=std::mem::replace(&mut lock(&entry).title,Some(title));drop(retired);
        let title=lock(&entry).title.clone();
        let description=self.get_user_badged_label(title.as_deref(),user)?;
        let retired=std::mem::replace(&mut lock(&entry).content_description,description);drop(retired);
        if logic.add_to_memory_cache(){let retired=self.put_entry(key,entry.clone());drop(retired);}
        let bitmap=lock(&entry).bitmap.clone();let title=lock(&entry).title.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package_name=component.package_name()?;
        let keywords=logic.keywords(object,&self.locale_list())?;
        let values=self.new_content_values(owner,&bitmap,&title,&package_name,keywords.as_deref())?;
        self.add_icon_to_db(&values,&component,package,serial,logic.last_updated(Some(object),package))
    }
    pub fn add_icon_to_db(&self,values:&native_content_values_client::ContentValues,
        component:&native_component_name_sdk::ComponentName,package:&native_context_sdk::PackageInfoObject,
        serial:i64,last_updated:i64)->Result<(),CallbackFailure>{
        values.put_string(Some(&units("componentName")),Some(&component.flatten_to_string()?))?;
        values.put_long(Some(&units("profileId")),Some(serial))?;
        values.put_long(Some(&units("lastUpdated")),Some(last_updated))?;
        values.put_integer(Some(&units("version")),Some(package.version_code()))?;
        self.icon_db().insert_or_replace(values)
    }
    pub fn new_content_values(&self,owner:&impl BaseIconCacheCallbacks,bitmap:&BitmapInfo,
        label:&[u16],package:&[u16],keywords:Option<&[u16]>)
        ->Result<native_content_values_client::ContentValues,CallbackFailure>{
        let values=native_content_values_client::ContentValues::new()?;
        if bitmap.can_persist()?{
            let icon=bitmap.icon.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let bytes=crate::graphics::graphics_utils::flatten_bitmap(icon)?;
            values.put_byte_array(Some(&units("icon")),bytes.as_deref())?;
            let mono=bitmap.mono();
            if let Some(mono)=mono{
                if mono.height()?==icon.height()?&&mono.width()?==icon.width()?
                    &&mono.config()?==Some(native_bitmap_client::Config::Alpha8){
                    let size=mono.width()?.wrapping_mul(mono.height()?);
                    if size<0{return Err(native_throwable_sdk::negative_array_size_message(Some(
                        &size.to_string().to_utf16_vec())));}
                    let mut pixels=Vec::new();pixels.try_reserve_exact(size as usize)
                        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;pixels.resize(size as usize,0);
                    let mut buffer=native_byte_buffer_sdk::WritableByteBuffer::wrap(Some(&mut pixels))?;
                    mono.copy_pixels_to_buffer(Some(&mut buffer))?;drop(buffer);
                    values.put_byte_array(Some(&units("mono_icon")),Some(&pixels))?;
                }else{values.put_byte_array(Some(&units("mono_icon")),None)?;}
            }else{values.put_byte_array(Some(&units("mono_icon")),None)?;}
        }else{
            values.put_byte_array(Some(&units("icon")),None)?;
            values.put_byte_array(Some(&units("mono_icon")),None)?;
        }
        values.put_integer(Some(&units("icon_color")),Some(bitmap.color))?;
        values.put_integer(Some(&units("flags")),Some(bitmap.flags()))?;
        values.put_string(Some(&units("label")),Some(label))?;
        values.put_string(Some(&units("system_state")),Some(&owner.icon_system_state_for_package(package)?))?;
        values.put_string(Some(&units("keywords")),keywords)?;
        Ok(values)
    }
    pub fn get_user_badged_label(&self, label: Option<&[u16]>, user: i32)
        -> Result<Option<Vec<u16>>, CallbackFailure> {
        let cached = lock(&self.state).user_format_strings.get(&user).cloned();
        let format = match cached {
            Some(format) => format,
            None => {
                let identity = "%1$s".to_utf16_vec();
                let format = self.package_manager.as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .user_badged_label(Some(&identity), Some(user))?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let format = if format == identity { None } else { Some(format) };
                let retired = lock(&self.state).user_format_strings.insert(user, format.clone());
                drop(retired);
                format
            },
        };
        match format {
            None => Ok(label.map(<[u16]>::to_vec)),
            Some(format) => native_string_format_client::format(&format,
                &[native_string_format_client::Argument::String(label)]).map(Some),
        }
    }
    pub fn get_user_flag_op_locked(&self, owner: &impl BaseIconCacheCallbacks, user: i32)
        -> Result<FlagOp, CallbackFailure> {
        if let Some(operation) = lock(&self.state).user_flag_operations.get(&user).cloned() {
            return Ok(operation);
        }
        let factory = owner.icon_factory()?;
        let result = factory.bitmap_flag_op(Some(&super::base_icon_factory::IconOptions::default()
            .with_user(Some(user))));
        if let Ok(operation) = &result {
            let retired = lock(&self.state).user_flag_operations.insert(user, operation.clone());
            drop(retired);
        }
        // Original try-with-resources closes even when the virtual factory call
        // fails; BaseIconFactory.close has no checked/foreign cleanup callback.
        factory.close();
        let operation = result?;
        Ok(operation)
    }
    pub fn get_default_icon(&self, owner: &impl BaseIconCacheCallbacks, user: i32)
        -> Result<Arc<BitmapInfo>, CallbackFailure> {
        let _monitor = self.monitor.enter();
        if lock(&self.state).default_icon.is_none() {
            let factory = owner.icon_factory()?;
            let result = factory.make_default_icon();
            if let Ok(bitmap) = &result {
                let retired = lock(&self.state).default_icon.replace(bitmap.clone());
                drop(retired);
            }
            factory.close();
            result?;
        }
        // Java evaluates the receiver before invoking getUserFlagOpLocked.
        let bitmap = lock(&self.state).default_icon.as_ref().expect("original assigned default icon").clone();
        let operation = self.get_user_flag_op_locked(owner, user)?;
        Ok(bitmap.with_flags(&operation))
    }
    pub fn is_default_icon(&self, owner: &impl BaseIconCacheCallbacks,
        icon: &BitmapInfo, user: i32) -> Result<bool, CallbackFailure> {
        let default = self.get_default_icon(owner, user)?;
        Ok(match (&default.icon, &icon.icon) {
            (Some(default), Some(icon)) => default.as_reference().as_ptr() == icon.as_reference().as_ptr(),
            (None, None) => true, _ => false,
        })
    }
    /// Same original individually queried cursor. Only SQLiteException is
    /// caught, then the original single close precedes Trace.endSection. A
    /// close failure overrides the body and prevents the later trace call.
    pub fn get_entry_from_db_locked(&self, owner: &impl BaseIconCacheCallbacks,
        key: &ComponentKey, entry: &Arc<Mutex<CacheEntry>>, low_res: bool)
        -> Result<bool, CallbackFailure> {
        use crate::util::sqlite_cache_helper::CacheQueryFailure;
        native_trace_client::trace_begin(1 << 12, Some("loadIconIndividually"));
        let mut cursor = None;
        let body = (|| {
            // Original mIconDb receiver is read BEFORE evaluating the query's
            // serial-number argument, which can synchronously enter another owner.
            let database = self.icon_db();
            let names: &[&str] = if low_res { &super::icon_db::COLUMNS_LOW_RES }
                else { &super::icon_db::COLUMNS_HIGH_RES };
            let names = names.iter().map(|name| name.to_utf16_vec()).collect::<Vec<_>>();
            let columns = names.iter().map(|name| Some(name.as_slice())).collect::<Vec<_>>();
            let mut component = key.package.clone();
            component.push(b'/' as u16);
            component.extend_from_slice(&key.class);
            let serial = owner.serial_number_for_user(key.user)
                .map_err(CacheQueryFailure::from_original)?.to_string().to_utf16_vec();
            let selection = "componentName = ? AND profileId = ?".to_utf16_vec();
            cursor = Some(database.query(&columns, Some(&selection),
                &[Some(&component), Some(&serial)])?);
            let cursor = cursor.as_ref().expect("same original query result");
            if cursor.move_to_next().map_err(CacheQueryFailure::from_cursor)? {
                self.update_title_and_icon_locked(owner, key, entry, cursor, low_res)
            } else { Ok(false) }
        })();
        let body = match body {
            Err(cause) if cause.is_sqlite() => {
                let cause = cause.into_callback_failure();
                match native_throwable_sdk::failure_throwable(&cause) {
                    Some(readout) => native_log_output::write_failure_throwable(native_log_output::MAIN, 3, &"BaseIconCache".to_utf16_vec(),
                        &"Error reading icon cache".to_utf16_vec(), &readout)
                        .map(|_| false),
                    None => Err(cause),
                }
            },
            Err(cause) => Err(cause.into_callback_failure()),
            Ok(found) => Ok(found),
        };
        if let Some(cursor) = cursor {
            cursor.close().map_err(native_database_cursor_client::CursorError::into_callback_failure)?;
        }
        native_trace_client::trace_end(1 << 12);
        body
    }
    pub fn update_title_and_icon_locked(&self, owner: &impl BaseIconCacheCallbacks,
        key: &ComponentKey, entry: &Arc<Mutex<CacheEntry>>, cursor: &native_database_cursor_client::Cursor,
        low_res: bool) -> Result<bool, crate::util::sqlite_cache_helper::CacheQueryFailure> {
        use crate::util::sqlite_cache_helper::CacheQueryFailure;
        use native_bitmap_client::{Bitmap, BitmapFactoryOptions, Config};
        (|| {
            let low = BitmapInfo::low_res_info().map_err(CacheQueryFailure::from_original)?;
            let color = cursor.int(super::icon_db::INDEX_COLOR).map_err(CacheQueryFailure::from_cursor)?;
            let bitmap = Arc::new(BitmapInfo::new(low.icon.clone(), color | 0xff00_0000u32 as i32)
                .map_err(CacheQueryFailure::from_original)?);
            let retired = std::mem::replace(&mut lock(entry).bitmap, bitmap);
            drop(retired);
            let title = cursor.string(super::icon_db::INDEX_TITLE).map_err(CacheQueryFailure::from_cursor)?;
            let missing = title.is_none();
            let retired = std::mem::replace(&mut lock(entry).title, title);
            drop(retired);
            if missing {
                let (title, description) = {
                    let mut entry = lock(entry);
                    (entry.title.replace(Vec::new()), entry.content_description.replace(Vec::new()))
                };
                drop(title); drop(description);
            } else {
                let title = lock(entry).title.clone();
                let description = self.get_user_badged_label(title.as_deref(), key.user)
                    .map_err(CacheQueryFailure::from_original)?;
                let retired = std::mem::replace(&mut lock(entry).content_description, description);
                drop(retired);
            }
            if !low_res {
                let data = cursor.blob(super::icon_db::INDEX_ICON).map_err(CacheQueryFailure::from_cursor)?;
                let Some(data) = data else { return Ok(false); };
                let decoded = (|| {
                    let options = BitmapFactoryOptions::new();
                    options.set_preferred_config(Some(Config::Hardware))?;
                    let bitmap = Bitmap::decode_byte_array_with_options(Some(&data), 0,
                        data.len() as i32, Some(&options))?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let color = lock(entry).bitmap.color;
                    let bitmap = Arc::new(BitmapInfo::new(Some(bitmap), color)?);
                    let retired = std::mem::replace(&mut lock(entry).bitmap, bitmap);
                    drop(retired);
                    Ok::<_, CallbackFailure>(())
                })();
                match decoded {
                    Err(cause) if native_throwable_sdk::is_exception(&cause) => return Ok(false),
                    Err(cause) => return Err(CacheQueryFailure::from_original(cause)),
                    Ok(()) => {},
                }
                let data = cursor.blob(super::icon_db::INDEX_MONO_ICON).map_err(CacheQueryFailure::from_cursor)?;
                let bitmap = lock(entry).bitmap.clone();
                let icon = bitmap.icon.as_ref().expect("BitmapInfo.of retained nonnull decode result");
                if let Some(data) = data {
                    let height = icon.height().map_err(CacheQueryFailure::from_original)?;
                    let width = icon.width().map_err(CacheQueryFailure::from_original)?;
                    if data.len() as i32 == height.wrapping_mul(width) {
                        let mut mono = Bitmap::create(icon.width().map_err(CacheQueryFailure::from_original)?,
                            icon.height().map_err(CacheQueryFailure::from_original)?, Some(Config::Alpha8))
                            .map_err(CacheQueryFailure::from_original)?;
                        let buffer = native_byte_buffer_sdk::ByteBuffer::wrap(Some(&data))
                            .map_err(CacheQueryFailure::from_original)?;
                        mono.copy_pixels_from_buffer(Some(&buffer)).map_err(CacheQueryFailure::from_original)?;
                        if let Some(hardware) = mono.copy(Some(Config::Hardware), false)
                            .map_err(CacheQueryFailure::from_original)? {
                            mono.recycle().map_err(CacheQueryFailure::from_original)?;
                            mono = hardware;
                        }
                        let factory = owner.icon_factory().map_err(CacheQueryFailure::from_original)?;
                        // Re-read the actual entry after factory construction, as
                        // Java evaluates entry.bitmap.setMonoIcon at this point.
                        let bitmap = lock(entry).bitmap.clone();
                        let result = bitmap.set_mono_icon(mono, &factory);
                        factory.close();
                        result.map_err(CacheQueryFailure::from_original)?;
                    }
                }
            }
            let bitmap = lock(entry).bitmap.clone();
            let flags = cursor.int(super::icon_db::INDEX_FLAGS).map_err(CacheQueryFailure::from_cursor)?;
            bitmap.set_flags(flags);
            let bitmap = lock(entry).bitmap.clone();
            let operation = self.get_user_flag_op_locked(owner, key.user)
                .map_err(CacheQueryFailure::from_original)?;
            let retired = std::mem::replace(&mut lock(entry).bitmap, bitmap.with_flags(&operation));
            drop(retired);
            Ok(true)
        })()
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn units(value:&str)->Vec<u16>{value.to_utf16_vec()}
