// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ApplicationPackageManager query prefix; old and new result readers
//! share it rather than resolving an Intent twice.
use super::*;
use super::super::context_sdk::{intent_projection, package_home::generated_activity_info};
use crate::native_package_client::package_home::{NativeActivityOption, NativeActivityOptionIntent, NativeActivityQuery};
use crate::native_intent::{ComponentName, Intent};
use crate::native_spannable::PlainText;
use native_application_abi::Reference;

/// Original ResolveInfo returned to MenuBuilder, ready for its subsequent loadLabel/loadIcon.
pub(crate) struct MenuActivityOption {
    activity: crate::native_activity_info_config::Utf16ActivityInfo,
    label: Option<Vec<u16>>,
    label_id: i32,
    icon: i32,
    round_icon: i32,
    pub(crate) specific_index: i32,
}

impl From<NativeActivityOption> for MenuActivityOption {
    fn from(value: NativeActivityOption) -> Self {
        Self { activity: generated_activity_info(value.activity), label: value.nonLocalizedLabel,
            label_id: value.labelResourceId, icon: value.iconResourceId, round_icon: value.roundIconResourceId,
            specific_index: value.specificIndex }
    }
}

impl MenuActivityOption {
    pub(crate) fn component(&self) -> crate::native_intent::component_reference::ComponentReference {
        crate::native_intent::component_reference::ComponentReference::from_utf16_component(Arc::new(
            crate::native_intent::Utf16ComponentName::from_utf16(
                self.activity.original_application_info().generated_fields().expect("received ApplicationInfo").package_name.clone(),
                self.activity.original_name().cloned().expect("received ActivityInfo name"))))
    }
}

impl NativeContextPackageManager{
    /// Original getInstallerPackageName on this manager's same retained mPM.
    /// Only RemoteException is rethrown from system server; other failures escape.
    pub fn installer_package_name(&self, package: &str) -> Result<Option<String>,CallbackFailure> {
        self.fields.client.installer_package_name(package).map_err(rethrow)
    }
    pub(super) fn resolve_activity_query<T>(&self,intent:&crate::native_intent::Intent,flags:i64,
        query:impl FnOnce(&crate::native_package_client::NativePackageClient,Option<&str>,i64,i32)->binder::Result<T>)
        ->Result<T,CallbackFailure>{
        let resolver=self.context.content_resolver().map_err(super::super::context_failure::boundary)?;
        let user=self.context.registration_user_id();
        let resolved_type = self.intent_query_type(&resolver, intent, None)?;
        let flags=if intent.flags&0x100!=0{flags|0x1000_0000}else{flags};
        let flags=self.update_flags_for_component(flags,user).map_err(native_binder_death::failure::status_to_callback_failure)?;
        query(&self.fields.client,resolved_type.as_deref(),flags,user).map_err(rethrow)
    }

    fn intent_query_type(&self, resolver: &crate::native_content_runtime::NativeContentResolver,
        intent: &Intent, original_uri: Option<&std::sync::Arc<crate::native_uri::Uri>>)
        -> Result<Option<String>, CallbackFailure> {
        if intent.data_uri.is_none()&&intent.data.has_uri{return Err(super::super::context_failure::boundary(
            "resolveActivity requires the original Intent Uri identity, not decomposed data"));}
        let content_uri = intent.data_uri.as_deref().filter(|uri|
            uri.split_once(':').is_some_and(|(scheme, _)| scheme == "content"));
        let Some(content_uri) = content_uri.filter(|_| intent.mime_type.is_none()) else {
            return Ok(intent.mime_type.clone());
        };
        if let Some(component) = &intent.component {
            extern "C" { fn getuid() -> u32; }
            if matches!(unsafe { getuid() }, 0 | 1000)
                || crate::native_activity_thread_package_manager::current_activity_thread()
                    .and_then(|current| current.package_name()).as_deref() == Some(component.package_name()) {
                return Ok(None);
            }
        }
        let mime = match original_uri {
            Some(uri) => resolver.get_type_utf16(uri),
            None => {
                let uri = std::sync::Arc::new(crate::native_uri::Uri::parse(
                    &content_uri.to_utf16_vec()));
                resolver.get_type_utf16(&uri)
            }
        }?;
        mime.map(|mime| String::from_utf16(&mime).map_err(CallbackFailure::new)).transpose()
    }

    pub(crate) unsafe fn query_menu_activity_options(&self, caller: Option<&Reference>,
        specifics: Option<&[Option<&Reference>]>, base: Option<&Reference>) -> Result<Vec<MenuActivityOption>, CallbackFailure> {
        let user = self.context.registration_user_id();
        let resolver = self.context.content_resolver().map_err(super::super::context_failure::boundary)?;
        let prepare = |reference| {
            let input = unsafe { intent_projection::activity_option(reference)? };
            let resolved_type = self.intent_query_type(&resolver, &input.original, input.data_uri.as_ref())?;
            Ok::<_, CallbackFailure>(NativeActivityOptionIntent { original: option_input(input.original),
                selector: input.selector.map(option_input), resolvedType: resolved_type })
        };
        let specifics = specifics.map(|intents| intents.iter().copied().map(|intent| intent.map(prepare).transpose())
            .collect::<Result<Vec<_>, CallbackFailure>>()).transpose()?;
        let query = prepare(base.ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let flags = if query.original.intentFlags & 0x100 != 0 { 0x1000_0000 } else { 0 };
        let flags = self.update_flags_for_component(flags, user).map_err(rethrow)?;
        let caller = caller.map(intent_projection::component).transpose()?;
        self.fields.client.query_intent_activity_options(caller.as_ref(), specifics.as_deref(), &query, flags, user)
            .map(|results| results.into_iter().map(MenuActivityOption::from).collect()).map_err(rethrow)
    }

    pub(crate) fn menu_activity_label(&self, option: &MenuActivityOption)
        -> Result<Option<crate::native_spannable::TextRef>, CallbackFailure> {
        if let Some(label) = option.label.as_ref() { return Ok(Some(PlainText::from_owned(label.clone()))); }
        let activity = &option.activity;
        if option.label_id != 0 {
            let package = activity.original_package_name().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let resources = activity.original_application_info().generated_fields().and_then(|fields| fields.resources.as_ref())
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(label) = self.text_for_resolved_application_utf16(package, option.label_id as u32, resources)? {
                return Ok(Some(PlainText::from_owned(super::package_text::trim(&label))));
            }
        }
        Ok(super::package_text::generated_activity_label(Some(self), activity)?
            .map(|label| PlainText::from_owned(super::package_text::trim(&label))))
    }

    pub(crate) unsafe fn menu_activity_icon(&self, option: &MenuActivityOption)
        -> Result<Option<crate::native_view::DrawableReference>, CallbackFailure> {
        let icon = if option.round_icon != 0 && self.context.context_boolean_classified(
            super::super::resource_ids::CONFIG_USE_ROUND_ICON).map_err(CallbackFailure::new)? {
            option.round_icon
        } else { option.icon };
        let activity = &option.activity;
        let package = activity.original_package_name().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let result = if icon == 0 { None } else {
            self.drawable_for_generated_application(package, icon, activity.original_application_info())?
        };
        let result = match result {
            Some(result) => self.original_user_badged_icon(Some(&result), Some(self.context.user_id() as i32))?,
            None => self.generated_activity_icon(activity)?,
        };
        result.as_ref().map(|drawable| crate::native_graphics_drawable::sdk::acquire(drawable)).transpose()
    }
    pub fn resolve_activity_info(&self,intent:&crate::native_intent::Intent,flags:i64)
        ->Result<Option<crate::native_package_client::package_home::NativeActivityInfo>,CallbackFailure>{
        self.resolve_activity_query(intent,flags,|client,mime,flags,user|client.resolve_activity_info(intent,mime,flags,user))
    }
    pub fn activity_info(&self,component:&crate::native_intent::ComponentName,flags:i64)
        ->Result<Option<crate::native_package_client::package_home::NativeActivityInfo>,CallbackFailure>{
        let user=self.context.registration_user_id();
        // getContextUserId -> updateFlagsForComponent -> mPM, without evaluating
        // a ContentResolver (unlike resolveActivity's Intent path).
        let result=self.update_flags_for_component(flags,user)
            .and_then(|flags|self.fields.client.activity_info(component,flags,user));
        result.map_err(rethrow)
    }

    /// Original PackageManagerWrapper's IPackageManager query for a task's user.
    pub fn activity_info_for_task(&self, component: &crate::native_intent::ComponentName, user: i32)
        -> Result<Option<crate::native_package_client::package_home::NativeActivityInfo>, CallbackFailure> {
        const GET_META_DATA: i64 = 0x80;
        match self.fields.client.activity_info(component, GET_META_DATA, user) {
            Ok(info) => Ok(info),
            Err(status) if native_binder_death::is_remote_aidl_exception_status(&status) => {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "PackageManagerWrapper",
                    "Failed to resolve task ActivityInfo through IPackageManager");
                Ok(None)
            }
            Err(status) => Err(rethrow(status)),
        }
    }
}

fn option_input(intent: Intent) -> NativeActivityQuery {
    NativeActivityQuery { action: intent.action, categories: intent.categories.iter().cloned().collect(),
        dataUri: intent.data_uri, packageName: intent.package_name,
        componentPackage: intent.component.as_ref().map(ComponentName::package_name).map(str::to_owned),
        componentClass: intent.component.as_ref().map(ComponentName::class_name).map(str::to_owned),
        intentFlags: intent.flags as i32 }
}
fn rethrow(status:binder::Status)->CallbackFailure{
    native_binder_death::failure::status_to_callback_failure(
        if native_binder_death::is_remote_aidl_exception_status(&status){
            native_binder_death::remote_exception::rethrow_from_system_server(status)
        }else{status})
}
