// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original synchronized IconCache bulk cursor/fallback transactions.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::model::data::icon_request_info::IconRequestInfo;
use crate::util::sqlite_cache_helper::CacheQueryFailure;
use native_component_name_sdk::ComponentName;
use native_database_cursor_client::Cursor;
use std::collections::HashMap;

type Component = (Vec<u16>, Vec<u16>);
type Requests = Vec<Arc<IconRequestInfo>>;
type Duplicates = HashMap<Component, (ComponentName, Requests)>;
fn component_key(component: &ComponentName) -> Result<Component, CallbackFailure> {
    Ok((component.package_name()?, component.class_name()?))
}
impl IconCache {
    pub fn titles_and_icons_in_bulk(&self, requests: &[Arc<IconRequestInfo>]) -> Result<(), CallbackFailure> {
        let _monitor = self.base.monitor().enter();
        let mut sections: HashMap<(i32, bool), Requests> = HashMap::new();
        for request in requests {
            if target_component(&request.item_info)?.is_none() {
                let mut message="Skipping Item info with null component name: ".to_utf16_vec();
                message.extend(request.item_info.diagnostic_text()?);
                native_log_output::info_nullable(native_log_output::MAIN,
                    Some(&"Launcher.IconCache".to_utf16_vec()),Some(&message))?;
                let icon=self.default_icon(request.item_info.read(|item|item.user))?;
                replace_item_bitmap(&request.item_info,icon)?;
                continue;
            }
            let user = request.item_info.read(|item| item.user);
            sections.entry((user, request.use_low_res_icon)).or_default().push(request.clone());
        }
        native_trace_client::trace_begin(1 << 12, Some("loadIconsInBulk"));
        for (section, filtered) in sections {
            let mut duplicates = Duplicates::new();
            for request in &filtered {
                if request.item_info.read(|item| item.item_type) == crate::launcher_settings::ITEM_TYPE_DEEP_SHORTCUT {
                    let mut message="Skipping Item info for deep shortcut: ".to_utf16_vec();
                    message.extend(request.item_info.diagnostic_text()?);
                    let original=native_throwable_sdk::illegal_state_message(None);
                    let readout=native_throwable_sdk::failure_throwable(&original).ok_or_else(||original.clone())?;
                    native_log_output::write_failure_throwable(native_log_output::MAIN,6,
                        &"Launcher.IconCache".to_utf16_vec(),&message, &readout)?;
                    continue;
                }
                let component = target_component(&request.item_info)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                duplicates.entry(component_key(&component)?).or_insert_with(|| (component, Vec::new()))
                    .1.push(request.clone());
            }
            native_trace_client::trace_begin(1 << 12, Some("loadIconSubsectionInBulk"));
            self.load_icon_subsection(section, &filtered, &duplicates)?;
            native_trace_client::trace_end(1 << 12);
        }
        native_trace_client::trace_end(1 << 12);
        Ok(())
    }
    fn bulk_query_cursor(&self, requests: &Requests, user: i32, low_res: bool)
        -> Result<Cursor, CacheQueryFailure> {
        let mut distinct = Vec::<Component>::new();
        let mut arguments = Vec::<Vec<u16>>::new();
        for request in requests {
            if let Some(component) = target_component(&request.item_info).map_err(CacheQueryFailure::from_original)? {
                let key = component_key(&component).map_err(CacheQueryFailure::from_original)?;
                if !distinct.contains(&key) {
                    distinct.push(key);
                    arguments.push(component.flatten_to_string().map_err(CacheQueryFailure::from_original)?);
                }
            }
        }
        arguments.push(self.serial_number_for_user(user).map_err(CacheQueryFailure::from_original)?
            .to_string().to_utf16_vec());
        let placeholders = vec!["?"; arguments.len() - 1].join(",");
        let selection = format!("componentName IN ( {placeholders} ) AND profileId = ?")
            .to_utf16_vec();
        let database = self.base.icon_db();
        let columns = if low_res { &super::super::icon_db::COLUMNS_LOW_RES[..] }
            else { &super::super::icon_db::COLUMNS_HIGH_RES[..] };
        let columns = columns.iter().map(|value| value.to_utf16_vec()).collect::<Vec<_>>();
        database.query(&columns.iter().map(|value| Some(value.as_slice())).collect::<Vec<_>>(),
            Some(&selection), &arguments.iter().map(|value| Some(value.as_slice())).collect::<Vec<_>>())
    }
    fn load_icon_subsection(&self, (user, low_res): (i32, bool), filtered: &Requests,
        duplicates: &Duplicates) -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(1 << 12, Some("loadIconSubsectionWithDatabase"));
        let database = (|| {
            let cursor = self.bulk_query_cursor(filtered, user, low_res)?;
            let body = (|| {
                let column = cursor.column_index_or_throw(&"componentName".to_utf16_vec())
                    .map_err(CacheQueryFailure::from_cursor)?;
                while cursor.move_to_next().map_err(CacheQueryFailure::from_cursor)? {
                    let text = cursor.string(column).map_err(CacheQueryFailure::from_cursor)?;
                    let component = ComponentName::unflatten(text.as_deref()).map_err(CacheQueryFailure::from_original)?;
                    if let Some(component) = component {
                        let key = component_key(&component).map_err(CacheQueryFailure::from_original)?;
                        let requests = duplicates.get(&key).map(|entry| &entry.1);
                        let cache_key = ComponentKey { package: key.0, class: key.1, user };
                        let entry = self.cache_locked(&cache_key, || {
                            let request = requests.and_then(|requests| requests.first())
                                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                            Ok(request.launcher_activity_info.clone())
                        }, Some(&cursor), false, low_res).map_err(CacheQueryFailure::from_original)?;
                        let requests = requests.ok_or_else(|| CacheQueryFailure::from_original(
                            native_throwable_sdk::null_pointer_failure()))?;
                        for request in requests {
                            self.apply_cache_entry(&entry, &request.item_info).map_err(CacheQueryFailure::from_original)?;
                        }
                    }
                }
                Ok(())
            })();
            close_cursor(body, cursor.close().map_err(CacheQueryFailure::from_cursor))
        })();
        let database = match database {
            Err(cause) if cause.is_sqlite() => {
                let cause = cause.into_callback_failure();
                match native_throwable_sdk::failure_throwable(&cause) {
                    Some(readout) => native_log_output::write_failure_throwable(native_log_output::MAIN, 3, &"Launcher.IconCache".to_utf16_vec(),
                        &"Error reading icon cache".to_utf16_vec(), &readout).map(|_| ()),
                    None => Err(cause),
                }
            },
            Err(cause) => Err(cause.into_callback_failure()),
            Ok(()) => Ok(()),
        };
        // Original finally runs even when body, close, or catch logging failed.
        native_trace_client::trace_end(1 << 12);
        database?;

        native_trace_client::trace_begin(1 << 12, Some("loadIconSubsectionWithFallback"));
        for (component, (named, requests)) in duplicates {
            let request = requests.first().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let item = &request.item_info;
            let icon = bitmap(item)?;
            let title_empty = item.read(|item| item.title.as_ref().map_or(true, Vec::is_empty));
            let icon_fallback = self.base.is_default_icon(self, &icon, item.read(|item| item.user))?
                || Arc::ptr_eq(&icon, &BitmapInfo::low_res_info()?);
            if title_empty || icon_fallback {
                let mut message = "Database bulk icon loading failed, using fallback bulk icon loading for: "
                    .to_utf16_vec();
                message.extend(named.diagnostic_text()?);
                native_log_output::info_nullable(native_log_output::MAIN,
                    Some(&"Launcher.IconCache".to_utf16_vec()), Some(&message))?;
                let entry = Arc::new(Mutex::new(CacheEntry::new()?));
                lock(&entry).title = item.read(|item| item.title.clone());
                replace_entry_bitmap(&entry, icon);
                lock(&entry).content_description = item.read(|item| item.content_description.clone());
                let key = ComponentKey { package: component.0.clone(), class: component.1.clone(), user };
                if icon_fallback { self.load_fallback_icon(request.launcher_activity_info.as_ref(),
                    &entry, false, title_empty, &key)?; }
                if title_empty && lock(&entry).title.as_ref().map_or(true, Vec::is_empty) {
                    if let Some(activity) = &request.launcher_activity_info {
                        self.load_fallback_title(activity, &entry, user)?;
                    }
                }
                for request in requests { self.apply_cache_entry(&entry, &request.item_info)?; }
            }
        }
        native_trace_client::trace_end(1 << 12);
        Ok(())
    }
}
fn close_cursor(body: Result<(), CacheQueryFailure>, close: Result<(), CacheQueryFailure>)
    -> Result<(), CacheQueryFailure> {
    match (body, close) {
        (Ok(()), result) | (result, Ok(())) => result,
        (Err(primary), Err(close)) => {
            let primary = primary.into_callback_failure();
            let close = close.into_callback_failure();
            crate::util::io_utils::finish_resource::<()>(Err(primary), Err(close))
                .map_err(CacheQueryFailure::from_original)
        },
    }
}
fn bitmap(item: &ItemInfoRef) -> Result<Arc<BitmapInfo>, CallbackFailure> {
    match item { ItemInfoRef::Workspace(item) => Ok(lock(item).icon_info.bitmap.clone()),
        ItemInfoRef::App(item) => Ok(lock(item).icon_info.bitmap.clone()),
        _ => Err(CallbackFailure::new(super::UnpairedIconItem)) }
}
fn replace_item_bitmap(item:&ItemInfoRef,bitmap:Arc<BitmapInfo>)->Result<(),CallbackFailure>{
    let retired=match item{
        ItemInfoRef::Workspace(item)=>std::mem::replace(&mut lock(item).icon_info.bitmap,bitmap),
        ItemInfoRef::App(item)=>std::mem::replace(&mut lock(item).icon_info.bitmap,bitmap),
        _=>return Err(CallbackFailure::new(super::UnpairedIconItem)),
    };
    drop(retired);Ok(())
}
