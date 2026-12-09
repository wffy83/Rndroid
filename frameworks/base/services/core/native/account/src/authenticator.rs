// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccountAuthenticatorCache state and authenticator service-binding contract.

use crate::native_account_state::model::{
    AccountError, AuthenticatorServiceDescription, AuthenticatorRequest, AuthenticatorResult,
};
use std::sync::Arc;
use std::path::PathBuf;
pub use native_framework::native_package_framework_cache::registered_services_cache::{
    RegisteredServicesCache, RegisteredServicesEnvironment, RegisteredServicesListener,
    RegisteredServiceKey, RegisteredServiceInfo, RegisteredServicesKeyCodec, CacheError,
};
use native_framework::native_system_resources_client::{PackageResources, styleables, XmlResourceError};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuthenticatorServiceInfo {
    pub description: AuthenticatorServiceDescription,
    pub direct_boot_aware: bool,
}

/// Process-lifetime registration returned by an Account dependency source. It retains the
/// dispatch state needed to keep that exact observer live; dropping it unregisters the observer
/// before Account's owner thread exits and synchronizes with any callback already in flight.
/// After the registration has dropped, its source must not enter the observer again.
pub trait AccountLifecycleRegistration: Send + Sync {}

/// Account-owned consumer contract for Package's authenticator-service query. Package keeps
/// component/signature/update resolution authority; Account keeps RegisteredServicesCache's
/// lazy per-user projection and its three `android.bg` broadcast receivers.
pub trait AccountAuthenticatorServiceSource: Send + Sync {
    /// Reads one complete, committed selection. An empty result is a valid selection for a user
    /// with no authenticators; an error is not an empty selection and must be propagated.
    fn resolved_authenticator_services(
        &self,
        user_id: u32,
        bind_instant_service_allowed: bool,
    ) -> Result<Vec<AuthenticatorServiceInfo>, AccountError>;
}

/// Account's interpretation of one original Package ResolveInfo, not a second Package query.
#[derive(Clone, Debug)]
pub struct AccountAuthenticatorCandidate {
    pub package_name: String,
    pub class_name: String,
    pub uid: u32,
    pub direct_boot_aware: bool,
    pub metadata_resource_id: Option<u32>,
}

fn skipped(candidate: &AccountAuthenticatorCandidate, message: &str) {
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
        "PackageManager", &format!("Unable to load service info {}/{}: {message}",
            candidate.package_name, candidate.class_name));
}

/// RegisteredServicesCache.parseServiceInfo and AccountAuthenticatorCache.parseServiceAttributes.
/// Resources comes from the same resolved ApplicationInfo/generation. All accepted/failed parses
/// close the original XmlBlock cursor; the TypedArray is recycled before that close.
pub fn parse_authenticator_service(candidate: &AccountAuthenticatorCandidate,
    resource_source: &dyn Fn() -> Result<PackageResources, AccountError>) -> Result<Option<AuthenticatorServiceInfo>, AccountError> {
    let Some(id) = candidate.metadata_resource_id.filter(|id| *id != 0) else {
        skipped(candidate, "No android.accounts.AccountAuthenticator meta-data");
        return Ok(None);
    };
    let resources = match resource_source() {
        Ok(resources) => resources,
        Err(error) if error.is_caught_get_xml() => {
            skipped(candidate, &format!("Failure retrieving resources for {}: {error}", candidate.package_name));
            return Ok(None);
        }
        Err(error) => return Err(error),
    };
    let mut parser = match resources.xml_classified(id) {
        Ok(parser) => parser,
        Err(error) => {
            // ApplicationPackageManager.getXml catches RuntimeException (including NotFound),
            // but not Error or an unclassified Native failure. It returns null on this edge.
            let caught = error.not_found || error.original.as_ref().map_or(false, |original|
                !original.readout().is_null() && unsafe {
                    (*original.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>()).runtime_exception
                });
            if caught {
                skipped(candidate, &format!("Failure retrieving xml 0x{id:x}: {error}"));
                return Ok(None);
            }
            let mut status = binder::Status::new_service_specific_error_str(0, Some(error.message));
            if let Some(original) = error.original { status = status.with_local_exception(original); }
            return Err(AccountError::from_callback_failure(
                native_binder_failure_sdk::status_to_callback_failure(status)));
        }
    };
    let parsed = (|| -> Result<Option<AuthenticatorServiceInfo>, AccountError> {
        loop {
            let event = match parser.next_event() {
                Ok(event) => event,
                Err(XmlResourceError::Parser(message)) => {
                    skipped(candidate, &message);
                    return Ok(None);
                }
                Err(XmlResourceError::Resource(message)) => return Err(AccountError::NotReady(message)),
            };
            if event.event_type == 1 {
                skipped(candidate, "Meta-data does not start with account-authenticator tag");
                return Ok(None);
            }
            if event.event_type != 2 { continue; }
            if event.name.as_deref() != Some("account-authenticator") {
                skipped(candidate, "Meta-data does not start with account-authenticator tag");
                return Ok(None);
            }
            break;
        }
        let mut attributes = resources.obtain_attributes(&mut parser,
            &styleables::ACCOUNTAUTHENTICATOR).map_err(AccountError::NotReady)?;
        let result = (|| -> Result<Option<AuthenticatorServiceInfo>, AccountError> {
            let account_type = attributes.get_string(styleables::ACCOUNTAUTHENTICATOR_ACCOUNTTYPE)
                .map_err(AccountError::NotReady)?;
            // Original evaluates the other five fields before checking TextUtils.isEmpty(type).
            let label_id = attributes.get_resource_id(styleables::ACCOUNTAUTHENTICATOR_LABEL, 0)
                .map_err(AccountError::NotReady)?;
            let icon_id = attributes.get_resource_id(styleables::ACCOUNTAUTHENTICATOR_ICON, 0)
                .map_err(AccountError::NotReady)?;
            let small_icon_id = attributes.get_resource_id(styleables::ACCOUNTAUTHENTICATOR_SMALLICON, 0)
                .map_err(AccountError::NotReady)?;
            let account_preferences_id = attributes.get_resource_id(
                styleables::ACCOUNTAUTHENTICATOR_ACCOUNTPREFERENCES, 0).map_err(AccountError::NotReady)?;
            let custom_tokens = attributes.get_boolean(styleables::ACCOUNTAUTHENTICATOR_CUSTOMTOKENS, false)
                .map_err(AccountError::NotReady)?;
            Ok(account_type.filter(|value| !value.is_empty()).map(|account_type| AuthenticatorServiceInfo {
                description: AuthenticatorServiceDescription { account_type,
                    package_name: candidate.package_name.clone(), class_name: candidate.class_name.clone(),
                    uid: candidate.uid, label_id, icon_id, small_icon_id, account_preferences_id, custom_tokens },
                direct_boot_aware: candidate.direct_boot_aware,
            }))
        })();
        attributes.recycle().map_err(AccountError::NotReady)?;
        result
    })();
    parser.close();
    parsed
}

/// Native specialization of RegisteredServicesCache for ACTION_AUTHENTICATOR_INTENT.
pub struct AuthenticatorCache {
    base: Arc<RegisteredServicesCache>,
}
struct KeyCodec;
impl RegisteredServicesKeyCodec for KeyCodec {
    fn parse_key(&self, element: &native_framework::native_xml::Element) -> Result<Option<RegisteredServiceKey>, CacheError> {
        element.string("type").map(|value| Some(RegisteredServiceKey(vec![value])))
            .ok_or_else(|| CacheError::Diagnostic("AuthenticatorDescription.newKey type cannot be null".to_owned()))
    }
    fn write_key(&self, key: &RegisteredServiceKey, out: &mut native_framework::native_xml::serializer::ResolvedSerializer<'_>)
        -> Result<(), CacheError> {
        let value = key.0.first().filter(|_| key.0.len() == 1)
            .ok_or_else(|| CacheError::Diagnostic("Authenticator key has wrong arity".to_owned()))?;
        out.attribute("type", value).map_err(CacheError::from_xml)
    }
}
fn cache_error(error: CacheError) -> AccountError {
    AccountError::from_callback_failure(error.into_callback_failure())
}
impl AuthenticatorCache {
    pub fn new(data_root: PathBuf, environment: Arc<dyn RegisteredServicesEnvironment>) -> Result<Self, AccountError> {
        Ok(Self { base: RegisteredServicesCache::new("android.accounts.AccountAuthenticator",
            data_root, environment, Arc::new(KeyCodec)).map_err(cache_error)? })
    }
    pub fn set_listener(&self, listener: Arc<dyn RegisteredServicesListener>,
        handler: native_framework::native_handler_runtime::Handler) {
        self.base.set_listener(listener, handler);
    }
    pub fn base(&self) -> &RegisteredServicesCache { &self.base }
    /// Package supplies ResolveInfo order, not pre-selected authenticator ownership.
    pub fn refresh_user(
        &self,
        user_id: u32,
        services: impl IntoIterator<Item = AuthenticatorServiceInfo>,
    ) -> Result<bool, AccountError> {
        self.refresh_user_changed(user_id, services, None)
    }
    pub fn refresh_user_changed(&self, user_id: u32,
        services: impl IntoIterator<Item = AuthenticatorServiceInfo>, changed_uids: Option<&[i32]>)
        -> Result<bool, AccountError> {
        let mut parsed = Vec::new();
        for service in services {
            service.description.validate()?;
            parsed.push(RegisteredServiceInfo { key: RegisteredServiceKey(vec![service.description.account_type.clone()]),
                uid: service.description.uid as i32, info: Arc::new(service) });
        }
        self.base.generate_services_map(user_id as i32, &parsed, changed_uids).map_err(cache_error)
    }

    /// Makes the previously selected services unusable after Package reported a change but its
    /// complete replacement set could not be read. Durable account rows remain untouched and
    /// are reconciled only after a later successful source read.
    pub fn invalidate_user_services(&self, user_id: u32) -> Result<(), AccountError> {
        self.base.invalidate_cache(user_id as i32).map_err(cache_error)
    }

    pub fn services_resolved(&self, user_id: u32) -> bool {
        self.base.services_resolved(user_id as i32)
    }

    pub fn remove_user(&self, user_id: u32) {
        self.base.remove_user(user_id as i32);
    }

    pub fn service_info(
        &self,
        user_id: u32,
        account_type: &str,
    ) -> Option<AuthenticatorServiceInfo> {
        self.base.service_info(user_id as i32, &RegisteredServiceKey(vec![account_type.to_owned()]))
            .map(|info| info.info.downcast_ref::<AuthenticatorServiceInfo>()
                .expect("Account specialization retains only original ServiceInfo").clone())
    }

    pub fn services(&self, user_id: u32) -> Vec<AuthenticatorServiceInfo> {
        self.base.all_services(user_id as i32).into_iter().map(|info|
            info.info.downcast_ref::<AuthenticatorServiceInfo>()
                .expect("Account specialization retains only original ServiceInfo").clone()).collect()
    }

    pub fn managed_types_for_uid(&self, user_id: u32, uid: u32) -> Vec<String> {
        self.services(user_id).into_iter().filter(|info| info.description.uid == uid)
            .map(|info| info.description.account_type).collect()
    }

    pub fn set_bind_instant_service_allowed(&self, user_id: u32, allowed: bool) -> Result<(), AccountError> {
        self.base.set_bind_instant_service_allowed(user_id as i32, allowed).map_err(cache_error)
    }

    pub fn bind_instant_service_allowed(&self, user_id: u32) -> Result<bool, AccountError> {
        self.base.bind_instant_service_allowed(user_id as i32).map_err(cache_error)
    }
}

pub trait AccountAuthenticatorCallback: Send + Sync {
    fn on_result(&self, result: AuthenticatorResult);
    fn on_request_continued(&self);
    fn on_error(&self, error_code: i32, error_message: String);
}

/// One connected `IAccountAuthenticator` endpoint. Calls are one-way on the Binder transport.
pub trait AccountAuthenticator: Send + Sync {
    fn execute(
        &self,
        request: AuthenticatorRequest,
        response: std::sync::Arc<dyn AccountAuthenticatorCallback>,
    ) -> Result<(), String>;
}

pub trait AuthenticatorConnectionCallback: Send + Sync {
    /// API-34 `Context.bindServiceAsUser` routes this through the calling system_server
    /// Context's main Handler (`LoadedApk.ServiceDispatcher`), not AccountManagerService's
    /// ServiceThread and not a connector-owned executor. The production connector preserves
    /// that dispatch before entering this callback.
    fn on_connected(&self, authenticator: std::sync::Arc<dyn AccountAuthenticator>);
    /// Delivered on that same main-Handler ServiceConnection route for a real disconnect or
    /// authenticator Binder death. Account closes the owning Session and reports API-34
    /// `ERROR_CODE_REMOTE_EXCEPTION` from this edge.
    fn on_disconnected(&self);
}

/// RAII handle for the exact bindServiceAsUser connection owned by one Account Session. `unbind`
/// releases that exact connection and must prevent a later connected callback from escaping it.
pub trait AuthenticatorBinding: Send {
    fn unbind(&mut self);
}

/// Activity/service authority adapter for the API-34 explicit authenticator component/as-user
/// bind. The adapter enters the real AMS/ActiveServices `bindServiceAsUser` route; it does not
/// manufacture an authenticator endpoint or a successful binding when AMS is unavailable. It
/// owns the platform binding flags (including AUTO_CREATE and the requested instant-service
/// policy), ServiceConnection lifetime, Binder death, and exact unbind operation. Its
/// ServiceConnection callbacks use the API-34 system_server Context main Handler route; they
/// must not be redirected to Account's dedicated I/O ServiceThread or a newly-created executor.
/// An error return must leave no live connection behind, and `unbind` must suppress any late
/// connected or disconnected callback.
pub trait AuthenticatorConnector: Send + Sync {
    fn bind(
        &self,
        user_id: u32,
        service: &AuthenticatorServiceInfo,
        allow_instant: bool,
        callback: std::sync::Arc<dyn AuthenticatorConnectionCallback>,
    ) -> Result<Box<dyn AuthenticatorBinding>, String>;
}
