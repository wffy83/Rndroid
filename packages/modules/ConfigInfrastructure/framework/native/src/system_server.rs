// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Platform-only DeviceConfig Context projection; shared listener state remains in its original owner.
#![allow(missing_docs)]
use crate::native_core_oj::native_decimal_parse;
use crate::{native_floating_decimal, native_long};
use super::read::{malformed, ObserverConfigReader};
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Context as NativeApplicationContext;
use native_device_config_values::NativeDeviceConfigProperties;
use native_settings_config_sdk::{NativeDeviceConfigBooleanSnapshot, Config as NativeDeviceConfigClient};

#[derive(Clone)]
pub(super) struct SystemServerDeviceConfig {
    context: NativeApplicationContext,
    client: NativeDeviceConfigClient,
}
impl SystemServerDeviceConfig {
    /// `client` must be a clone of Integration's one shared DeviceConfig client, not connect().
    pub(super) fn new(context: impl Into<NativeApplicationContext>, client: NativeDeviceConfigClient) -> Self {
        Self { context: context.into(), client }
    }
    pub(super) fn read_properties(
        &self,
        namespace: &str,
        names: &[&str],
    ) -> binder::Result<NativeDeviceConfigProperties> {
        self.client.read_properties(&self.context, namespace, names)
    }
    pub(super) fn get_boolean_snapshot(
        &self,
        namespace: &str,
        name: &str,
        default: bool,
    ) -> binder::Result<NativeDeviceConfigBooleanSnapshot> {
        let mut properties = self.read_properties(namespace, &[name])?;
        Ok(NativeDeviceConfigBooleanSnapshot {
            generation: properties.generation,
            value: properties
                .properties
                .remove(name)
                .flatten()
                .map_or(default, |value| value.eq_ignore_ascii_case("true")),
        })
    }
    pub(super) fn get_string(&self, namespace: &str, name: &str) -> binder::Result<Option<String>> {
        Ok(self
            .read_properties(namespace, &[name])?
            .properties
            .remove(name)
            .flatten())
    }
    pub(super) fn get_int(&self, namespace: &str, name: &str, default: i32) -> binder::Result<i32> {
        let Some(value) = self.get_string(namespace, name)? else { return Ok(default); };
        match native_decimal_parse::i32_from_utf16(&value.to_utf16_vec()) {
            Some(value) => Ok(value),
            None => {
                malformed("integer", namespace, name);
                Ok(default)
            }
        }
    }
    pub(super) fn get_long(&self, namespace: &str, name: &str, default: i64) -> binder::Result<i64> {
        let Some(value) = self.get_string(namespace, name)? else { return Ok(default); };
        match native_long::parse_decimal(&value.to_utf16_vec()) {
            Some(value) => Ok(value),
            None => {
                malformed("long", namespace, name);
                Ok(default)
            }
        }
    }

    pub(super) fn get_float(&self, namespace: &str, name: &str, default: f32) -> binder::Result<f32> {
        let Some(value) = self.get_string(namespace, name)? else { return Ok(default); };
        match native_floating_decimal::parse(&value) {
            Ok(value) => Ok(value),
            Err(_) => {
                malformed("float", namespace, name);
                Ok(default)
            }
        }
    }
}

impl ObserverConfigReader for SystemServerDeviceConfig {
    fn read_properties(&self, namespace: &str) -> binder::Result<NativeDeviceConfigProperties> {
        Self::read_properties(self, namespace, &[])
    }
    fn user_id(&self) -> i32 { unsafe { (self.context.user_id)(self.context.object.as_ptr()) } }
    fn target_sdk(&self) -> binder::Result<i32> {
        native_context_content_sdk::application_target_sdk(&self.context).map_err(native_context_content_sdk::Error::into_status)
    }
    fn resolver(&self) -> binder::Result<native_context_content_sdk::ContentResolver> {
        native_context_content_sdk::content_resolver(&self.context).map_err(native_context_content_sdk::Error::into_status)
    }
}
