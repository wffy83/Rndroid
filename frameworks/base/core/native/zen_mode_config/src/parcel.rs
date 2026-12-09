// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! android.service.notification.ZenModeConfig and its nested ZenRule Parcel values.

use crate::native_zen_mode_config::{config::ZenModeConfig, rule::ZenRule};
use binder::{binder_impl::BorrowedParcel, Status, StatusCode};
use native_binder_death::proxy::{read_string16_original, write_string16};
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::Utf16ComponentName;
use crate::native_notification_condition::Condition;
use crate::native_uri::StringUri;
use crate::native_zen_policy::ZenPolicy;
use std::sync::{Arc, Mutex};

type Result<T> = std::result::Result<T, CallbackFailure>;
const RULE: &str = "android.service.notification.ZenModeConfig$ZenRule";
const CONDITION: &str = "android.service.notification.Condition";
const STRING_URI: &str = "android.net.Uri$StringUri";
const COMPONENT: &str = "android.content.ComponentName";
const POLICY: &str = "android.service.notification.ZenPolicy";

fn parcel_error(status: StatusCode) -> CallbackFailure {
    status_to_callback_failure(Status::from(status))
}

fn write_string(parcel: &mut BorrowedParcel<'_>, value: Option<&[u16]>) -> Result<()> {
    write_string16(parcel, value).map_err(status_to_callback_failure)
}

fn read_int(parcel: &BorrowedParcel<'_>) -> Result<i32> {
    parcel.read().map_err(parcel_error)
}

fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<()> {
    parcel.write(&value).map_err(parcel_error)
}

fn write_value<T>(
    parcel: &mut BorrowedParcel<'_>,
    value: Option<&T>,
    class: &str,
    write: impl FnOnce(&T, &mut BorrowedParcel<'_>) -> Result<()>,
) -> Result<()> {
    let Some(value) = value else { return write_string(parcel, None) };
    let name: Vec<u16> = class.encode_utf16().collect();
    write_string(parcel, Some(&name))?;
    write(value, parcel)
}

fn read_value<T>(
    parcel: &BorrowedParcel<'_>,
    class: &str,
    read: impl FnOnce(&BorrowedParcel<'_>) -> Result<T>,
) -> Result<Option<T>> {
    let Some(name) = read_string16_original(parcel)? else { return Ok(None) };
    if name.iter().copied().ne(class.encode_utf16()) {
        return Err(native_binder_death::proxy::bad_type_parcelable_message(
            &format!("Expected Parcelable {class}, received {}", String::from_utf16_lossy(&name))
                .encode_utf16().collect::<Vec<_>>(),
        ));
    }
    read(parcel).map(Some)
}

fn write_uri(parcel: &mut BorrowedParcel<'_>, uri: Option<&StringUri>) -> Result<()> {
    write_value(parcel, uri, STRING_URI, |uri, parcel|
        uri.write_to_parcel(parcel).map_err(status_to_callback_failure))
}

fn read_uri(parcel: &BorrowedParcel<'_>) -> Result<Option<StringUri>> {
    read_value(parcel, STRING_URI, |parcel| {
        StringUri::read_from_parcel(parcel).map_err(status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    })
}

fn write_condition(condition: &Condition, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
    write_uri(parcel, Some(condition.id()))?;
    write_string(parcel, Some(condition.summary()))?;
    write_string(parcel, condition.line1())?;
    write_string(parcel, condition.line2())?;
    write_int(parcel, condition.icon())?;
    write_int(parcel, condition.state())?;
    write_int(parcel, condition.flags())
}

fn read_condition(parcel: &BorrowedParcel<'_>) -> Result<Condition> {
    Condition::new(
        read_uri(parcel)?, read_string16_original(parcel)?,
        read_string16_original(parcel)?, read_string16_original(parcel)?,
        read_int(parcel)?, read_int(parcel)?, read_int(parcel)?,
    ).map_err(|error| native_throwable_sdk::illegal_argument_message(
        Some(&error.encode_utf16().collect::<Vec<_>>())))
}

fn write_component(parcel: &mut BorrowedParcel<'_>, value: Option<&Utf16ComponentName>) -> Result<()> {
    write_value(parcel, value, COMPONENT, |value, parcel| {
        write_string(parcel, Some(value.package_utf16()))?;
        write_string(parcel, Some(value.class_utf16()))
    })
}

fn read_component(parcel: &BorrowedParcel<'_>) -> Result<Option<Utf16ComponentName>> {
    read_value(parcel, COMPONENT, |parcel| {
        let package = read_string16_original(parcel)?;
        let class = read_string16_original(parcel)?;
        Ok(Utf16ComponentName::from_utf16(
            package.ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            class.ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        ))
    })
}

fn write_rule(rule: &ZenRule, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
    write_int(parcel, i32::from(rule.enabled))?;
    write_int(parcel, i32::from(rule.snoozing))?;
    write_optional_text(parcel, rule.name.as_deref())?;
    write_int(parcel, rule.zen_mode)?;
    write_uri(parcel, rule.condition_id.as_ref())?;
    write_value(parcel, rule.condition.as_ref(), CONDITION, write_condition)?;
    write_component(parcel, rule.component.as_ref())?;
    write_component(parcel, rule.configuration_activity.as_ref())?;
    write_optional_text(parcel, rule.id.as_deref())?;
    parcel.write(&rule.creation_time).map_err(parcel_error)?;
    write_optional_text(parcel, rule.enabler.as_deref())?;
    write_value(parcel, rule.policy.as_ref(), POLICY, |policy, parcel|
        policy.write_to_parcel(parcel).map_err(parcel_error))?;
    write_int(parcel, i32::from(rule.modified))?;
    write_string(parcel, rule.package.as_deref())
}

fn write_optional_text(parcel: &mut BorrowedParcel<'_>, value: Option<&[u16]>) -> Result<()> {
    write_int(parcel, i32::from(value.is_some()))?;
    if value.is_some() { write_string(parcel, value)?; }
    Ok(())
}

fn read_optional_text(parcel: &BorrowedParcel<'_>) -> Result<Option<Vec<u16>>> {
    if read_int(parcel)? == 1 { read_string16_original(parcel) } else { Ok(None) }
}

fn read_rule(parcel: &BorrowedParcel<'_>) -> Result<ZenRule> {
    Ok(ZenRule {
        enabled: read_int(parcel)? == 1,
        snoozing: read_int(parcel)? == 1,
        name: read_optional_text(parcel)?,
        zen_mode: read_int(parcel)?,
        condition_id: read_uri(parcel)?,
        condition: read_value(parcel, CONDITION, read_condition)?,
        component: read_component(parcel)?,
        configuration_activity: read_component(parcel)?,
        id: read_optional_text(parcel)?,
        creation_time: parcel.read().map_err(parcel_error)?,
        enabler: read_optional_text(parcel)?,
        policy: read_value(parcel, POLICY, |parcel|
            ZenPolicy::read_from_parcel(parcel).map_err(parcel_error))?,
        modified: read_int(parcel)? == 1,
        package: read_string16_original(parcel)?,
    })
}

impl ZenModeConfig {
    /// The original Parcelable reply of INotificationManager.getZenModeConfig.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
        for allow in [self.allow_calls, self.allow_repeat_callers, self.allow_messages,
            self.allow_reminders, self.allow_events] {
            write_int(parcel, i32::from(allow))?;
        }
        write_int(parcel, self.calls_from)?;
        write_int(parcel, self.messages_from)?;
        write_int(parcel, self.user)?;
        let manual = self.manual_rule.as_ref().map(|rule|
            rule.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        write_value(parcel, manual.as_deref(), RULE, write_rule)?;
        drop(manual);

        let count = i32::try_from(self.automatic_rules.len())
            .map_err(|_| parcel_error(StatusCode::BAD_VALUE))?;
        write_int(parcel, count)?;
        if count != 0 {
            write_int(parcel, count)?; // String[] length
            for (id, _) in &self.automatic_rules { write_string(parcel, Some(id))?; }
            write_int(parcel, count)?; // ZenRule[] length
            for (_, rule) in &self.automatic_rules {
                write_int(parcel, 1)?; // non-null typed object
                write_rule(&rule.lock().unwrap_or_else(std::sync::PoisonError::into_inner), parcel)?;
            }
        }
        write_int(parcel, i32::from(self.allow_alarms))?;
        write_int(parcel, i32::from(self.allow_media))?;
        write_int(parcel, i32::from(self.allow_system))?;
        write_int(parcel, self.suppressed_visual_effects)?;
        write_int(parcel, i32::from(self.channels_bypass_dnd))?;
        write_int(parcel, i32::from(self.allow_conversations))?;
        write_int(parcel, self.conversations_from)
    }

    /// The original CREATOR for configurations published by the live ZenModeHelper.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        let mut config = Self {
            allow_calls: read_int(parcel)? == 1,
            allow_repeat_callers: read_int(parcel)? == 1,
            allow_messages: read_int(parcel)? == 1,
            allow_reminders: read_int(parcel)? == 1,
            allow_events: read_int(parcel)? == 1,
            calls_from: read_int(parcel)?,
            messages_from: read_int(parcel)?,
            user: read_int(parcel)?,
            manual_rule: read_value(parcel, RULE, read_rule)?.map(|rule| Arc::new(Mutex::new(rule))),
            ..Self::default()
        };
        let count = read_int(parcel)?;
        if count > 0 {
            if read_int(parcel)? != count { return Err(parcel_error(StatusCode::BAD_VALUE)); }
            let mut ids = Vec::new();
            ids.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            for _ in 0..count {
                ids.push(read_string16_original(parcel)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?);
            }
            if read_int(parcel)? != count { return Err(parcel_error(StatusCode::BAD_VALUE)); }
            for id in ids {
                if read_int(parcel)? == 0 { return Err(native_throwable_sdk::null_pointer_failure()); }
                config.put_automatic_rule(id, read_rule(parcel)?);
            }
        }
        config.allow_alarms = read_int(parcel)? == 1;
        config.allow_media = read_int(parcel)? == 1;
        config.allow_system = read_int(parcel)? == 1;
        config.suppressed_visual_effects = read_int(parcel)?;
        config.channels_bypass_dnd = read_int(parcel)? == 1;
        config.allow_conversations = read_int(parcel)? != 0;
        config.conversations_from = read_int(parcel)?;
        Ok(config)
    }
}
