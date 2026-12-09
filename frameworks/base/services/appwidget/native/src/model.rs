// Copyright 2026 The Android Open Source Project
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//      http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! AppWidget-owned state used by both the ordinary widget path and backup/restore.

use std::collections::{BTreeMap, BTreeSet};

pub type UserId = i32;
pub type Uid = u32;

pub const SYSTEM_UID: Uid = 1000;
pub const INVALID_APPWIDGET_ID: u32 = 0;

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct PackageName(String);

impl PackageName {
    pub fn parse(value: &str) -> Result<Self, String> {
        if value.is_empty()
            || value.len() > 255
            || value
                .bytes()
                .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
        {
            return Err("invalid package name".to_owned());
        }
        Ok(Self(value.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ComponentName {
    pub package: PackageName,
    pub class_name: String,
}

impl ComponentName {
    pub fn parse(package: &str, class_name: &str) -> Result<Self, String> {
        if class_name.is_empty()
            || class_name.len() > 1024
            || class_name
                .bytes()
                .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
        {
            return Err("invalid component class".to_owned());
        }
        Ok(Self {
            package: PackageName::parse(package)?,
            class_name: class_name.to_owned(),
        })
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ProviderKey {
    pub user_id: UserId,
    pub component: ComponentName,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct HostKey {
    pub user_id: UserId,
    pub package: PackageName,
    pub host_id: u32,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct WidgetKey {
    pub host_user_id: UserId,
    pub app_widget_id: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderRecord {
    pub key: ProviderKey,
    pub uid: Option<Uid>,
    pub available: bool,
    pub has_provider_info: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostRecord {
    pub key: HostKey,
    pub uid: Option<Uid>,
    pub available: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct WidgetOptions {
    pub min_width: Option<u32>,
    pub min_height: Option<u32>,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub host_category: Option<u32>,
    pub restore_completed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WidgetRecord {
    pub key: WidgetKey,
    pub restored_id: u32,
    pub host: HostKey,
    pub provider: Option<ProviderKey>,
    pub options: WidgetOptions,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum RestoreTarget {
    Provider(ProviderKey),
    Host(HostKey),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestoreUpdate {
    pub target: RestoreTarget,
    pub old_id: u32,
    pub new_id: u32,
    pub notified: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct AppWidgetState {
    pub providers: BTreeMap<ProviderKey, ProviderRecord>,
    pub hosts: BTreeMap<HostKey, HostRecord>,
    pub widgets: BTreeMap<WidgetKey, WidgetRecord>,
    pub next_app_widget_ids: BTreeMap<UserId, u32>,
    pub loaded_users: BTreeSet<UserId>,
}

impl AppWidgetState {
    pub fn allocate_app_widget_id(&mut self, user_id: UserId) -> u32 {
        let next = self
            .next_app_widget_ids
            .entry(user_id)
            .or_insert(INVALID_APPWIDGET_ID + 1);
        *next = next.saturating_add(1);
        *next
    }

    pub fn observe_app_widget_id(&mut self, user_id: UserId, app_widget_id: u32) {
        let next = self
            .next_app_widget_ids
            .entry(user_id)
            .or_insert(INVALID_APPWIDGET_ID + 1);
        *next = (*next).max(app_widget_id.saturating_add(1));
    }

    pub fn widgets_for_user(&self, user_id: UserId) -> impl Iterator<Item = &WidgetRecord> {
        self.widgets
            .values()
            .filter(move |widget| widget.host.user_id == user_id)
    }
}
