// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-shared Native Framework client with Binder death invalidation and reconnect.

use super::DOMAIN_VERIFICATION_SERVICE_NAME;
use binder::{DeathRecipient, IBinder, StatusCode, Strong};
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::INativeDomainVerificationManager::INativeDomainVerificationManager;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainCandidate::NativeDomainCandidate;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainOwner::NativeDomainOwner;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainVerificationInfo::NativeDomainVerificationInfo;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeDomainVerificationUserState::NativeDomainVerificationUserState;
use native_domain_verification_aidl::aidl::com::android::server::pm::nativedomainverification::NativeShellResult::NativeShellResult;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

struct Connection {
    id: u64,
    service: Strong<dyn INativeDomainVerificationManager>,
    death: Option<DeathRecipient>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        if let Some(mut death) = self.death.take() {
            let mut binder = self.service.as_binder();
            let _ = binder.unlink_to_death(&mut death);
        }
    }
}

#[derive(Default)]
struct ClientConnections {
    connection: Option<Connection>,
    pending_ids: BTreeSet<u64>,
    deaths_before_install: BTreeSet<u64>,
}

struct ClientInner {
    service_name: Option<&'static str>,
    connections: Mutex<ClientConnections>,
    next_id: AtomicU64,
}

#[derive(Clone)]
pub struct NativeDomainVerificationClient {
    inner: Arc<ClientInner>,
}

impl NativeDomainVerificationClient {
    pub fn connect() -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service_name: Some(DOMAIN_VERIFICATION_SERVICE_NAME),
                connections: Mutex::new(ClientConnections::default()),
                next_id: AtomicU64::new(1),
            }),
        }
    }

    pub fn new(service: Strong<dyn INativeDomainVerificationManager>) -> Self {
        let client = Self {
            inner: Arc::new(ClientInner {
                service_name: None,
                connections: Mutex::new(ClientConnections::default()),
                next_id: AtomicU64::new(1),
            }),
        };
        // Keep injected remote endpoints on the same death path as ServiceManager lookups. The
        // constructor remains non-fallible: an endpoint that dies while being linked is exposed
        // as the normal DEAD_OBJECT result on its first call.
        let _ = client.install(service);
        client
    }

    fn connections(&self) -> MutexGuard<'_, ClientConnections> {
        self.inner
            .connections
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn service(&self) -> binder::Result<Strong<dyn INativeDomainVerificationManager>> {
        if let Some(connection) = self.connections().connection.as_ref() {
            return Ok(connection.service.clone());
        }
        let Some(name) = self.inner.service_name else {
            return Err(StatusCode::DEAD_OBJECT.into());
        };
        let service = binder::get_interface::<dyn INativeDomainVerificationManager>(name)?;
        self.install(service)
    }

    fn install(
        &self,
        service: Strong<dyn INativeDomainVerificationManager>,
    ) -> binder::Result<Strong<dyn INativeDomainVerificationManager>> {
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let mut binder = service.as_binder();
        let remote = binder.is_remote();
        let mut death = if remote {
            // Enter the pending interval before linkToDeath. A remote endpoint may die after a
            // successful link and before this thread installs its strong proxy.
            self.connections().pending_ids.insert(id);
            let weak = Arc::downgrade(&self.inner);
            let mut recipient = DeathRecipient::new(move || {
                let Some(inner) = weak.upgrade() else { return };
                let mut connections = inner
                    .connections
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let stale = if connections
                    .connection
                    .as_ref()
                    .map(|connection| connection.id)
                    == Some(id)
                {
                    connections.connection.take()
                } else {
                    if connections.pending_ids.contains(&id) {
                        connections.deaths_before_install.insert(id);
                    }
                    None
                };
                drop(connections);
                drop(stale);
            });
            if let Err(error) = binder.link_to_death(&mut recipient) {
                let mut connections = self.connections();
                connections.pending_ids.remove(&id);
                connections.deaths_before_install.remove(&id);
                if let Some(existing) = connections.connection.as_ref() {
                    return Ok(existing.service.clone());
                }
                return Err(error.into());
            }
            Some(recipient)
        } else {
            None
        };
        let mut connections = self.connections();
        if let Some(existing) = connections.connection.as_ref() {
            let existing = existing.service.clone();
            if remote {
                connections.pending_ids.remove(&id);
                connections.deaths_before_install.remove(&id);
            }
            drop(connections);
            if let Some(mut recipient) = death.take() {
                let _ = binder.unlink_to_death(&mut recipient);
            }
            return Ok(existing);
        }
        if remote {
            connections.pending_ids.remove(&id);
            if connections.deaths_before_install.remove(&id) {
                drop(connections);
                if let Some(mut recipient) = death.take() {
                    let _ = binder.unlink_to_death(&mut recipient);
                }
                return Err(StatusCode::DEAD_OBJECT.into());
            }
        }
        connections.connection = Some(Connection {
            id,
            service: service.clone(),
            death,
        });
        Ok(service)
    }

    fn call<T>(
        &self,
        operation: impl FnOnce(&Strong<dyn INativeDomainVerificationManager>) -> binder::Result<T>,
    ) -> binder::Result<T> {
        let service = self.service()?;
        let result = operation(&service);
        if result.as_ref().err().map_or(false, |error| {
            error.transaction_error() == StatusCode::DEAD_OBJECT
        }) {
            let mut connections = self.connections();
            let stale = if connections
                .connection
                .as_ref()
                .map_or(false, |connection| connection.service == service)
            {
                connections.connection.take()
            } else {
                None
            };
            drop(connections);
            drop(stale);
        }
        result
    }

    pub fn query_valid_packages(&self) -> binder::Result<Vec<String>> {
        self.call(|service| service.r#queryValidVerificationPackageNames())
    }

    pub fn info(&self, package_name: &str) -> binder::Result<Option<NativeDomainVerificationInfo>> {
        self.call(|service| service.r#getDomainVerificationInfo(package_name))
    }

    pub fn set_status(
        &self,
        domain_set_id: &str,
        domains: &[String],
        state: i32,
    ) -> binder::Result<i32> {
        self.call(|service| service.r#setDomainVerificationStatus(domain_set_id, domains, state))
    }

    pub fn set_link_handling(
        &self,
        package_name: &str,
        allowed: bool,
        user_id: i32,
    ) -> binder::Result<()> {
        self.call(|service| {
            service.r#setDomainVerificationLinkHandlingAllowed(package_name, allowed, user_id)
        })
    }

    pub fn set_user_selection(
        &self,
        domain_set_id: &str,
        domains: &[String],
        enabled: bool,
        user_id: i32,
    ) -> binder::Result<i32> {
        self.call(|service| {
            service.r#setDomainVerificationUserSelection(domain_set_id, domains, enabled, user_id)
        })
    }

    pub fn user_state(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> binder::Result<Option<NativeDomainVerificationUserState>> {
        self.call(|service| service.r#getDomainVerificationUserState(package_name, user_id))
    }

    pub fn owners(&self, domain: &str, user_id: i32) -> binder::Result<Vec<NativeDomainOwner>> {
        self.call(|service| service.r#getOwnersForDomain(domain, user_id))
    }

    pub fn set_legacy_user_state(
        &self,
        package_name: &str,
        user_id: i32,
        state: i32,
    ) -> binder::Result<bool> {
        self.call(|service| service.r#setLegacyUserState(package_name, user_id, state))
    }

    pub fn legacy_user_state(&self, package_name: &str, user_id: i32) -> binder::Result<i32> {
        self.call(|service| service.r#getLegacyUserState(package_name, user_id))
    }

    pub fn user_created(&self, user_id: i32) -> binder::Result<()> {
        self.call(|service| service.r#onUserCreated(user_id))
    }

    pub fn user_removed(&self, user_id: i32) -> binder::Result<()> {
        self.call(|service| service.r#onUserRemoved(user_id))
    }

    pub fn boot_phase(&self, phase: i32) -> binder::Result<()> {
        self.call(|service| service.r#onBootPhase(phase))
    }

    pub fn user_unlocked(&self, user_id: i32) -> binder::Result<()> {
        self.call(|service| service.r#onUserUnlocked(user_id))
    }

    pub fn verify_packages(
        &self,
        packages: Option<&[String]>,
        reverify: bool,
    ) -> binder::Result<()> {
        let packages = packages.map(|items| items.iter().cloned().map(Some).collect::<Vec<_>>());
        self.call(|service| service.r#verifyPackages(packages.as_deref(), reverify))
    }

    pub fn report_legacy(
        &self,
        verification_id: i32,
        verification_code: i32,
        failed_domains: Option<&[String]>,
    ) -> binder::Result<()> {
        let failed_domains =
            failed_domains.map(|items| items.iter().cloned().map(Some).collect::<Vec<_>>());
        self.call(|service| {
            service.r#reportLegacyVerification(
                verification_id,
                verification_code,
                failed_domains.as_deref(),
            )
        })
    }

    pub fn approval_level(
        &self,
        package_name: &str,
        host: &str,
        user_id: i32,
        include_negative: bool,
    ) -> binder::Result<i32> {
        self.call(|service| {
            service.r#approvalLevelForDomain(package_name, host, user_id, include_negative)
        })
    }

    pub fn filter_candidates(
        &self,
        host: &str,
        candidates: &[NativeDomainCandidate],
        user_id: i32,
    ) -> binder::Result<Vec<NativeDomainCandidate>> {
        self.call(|service| service.r#filterToApprovedCandidates(host, candidates, user_id))
    }

    pub fn execute_shell(
        &self,
        command: &str,
        arguments: &[String],
    ) -> binder::Result<NativeShellResult> {
        self.call(|service| service.r#executeShell(command, arguments))
    }

    pub fn backup(&self, user_id: i32) -> binder::Result<Vec<u8>> {
        self.call(|service| service.r#backupState(user_id))
    }

    pub fn restore(&self, state: &[u8], user_id: i32) -> binder::Result<()> {
        self.call(|service| service.r#restoreState(state, user_id))
    }
}
