// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! `DnsManager` constructor, the original private-DNS Settings read, and per-network maps.
//! Framework LinkProperties and NetworkStack PrivateDnsConfig keep their own value owners.

use binder::SpIBinder;
use native_connectivity_network_values_client::LinkProperties;
use native_context_sdk::ContentResolver as NativeContentResolver;
use native_settings_int_sdk::NativeSettingsIntClient;
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::CallbackFailure;
use native_private_dns_config::PrivateDnsConfig;
use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, RwLock};

#[derive(Clone, Copy, Eq, PartialEq)]
#[allow(dead_code)] // Populated only after private-DNS configuration for a live network.
enum ValidationStatus {
    InProgress,
    Failed,
    Succeeded,
}

#[allow(dead_code)] // Original HashMap is empty at construction and Handler-thread owned.
struct PrivateDnsValidationStatuses {
    records: HashMap<(String, IpAddr), ValidationStatus>,
}

const PRIVATE_DNS_MODE: &str = "private_dns_mode";
const PRIVATE_DNS_DEFAULT_MODE: &str = "private_dns_default_mode";
const PRIVATE_DNS_SPECIFIER: &str = "private_dns_specifier";
// DnsManager.PRIVATE_DNS_OFF is one class-static reference, not a new object per service.
static PRIVATE_DNS_OFF: Lazy<PrivateDnsConfig> = Lazy::new(|| PrivateDnsConfig::new(false));

/// One DnsManager. The NetworkStack value is retained by this original service owner, while
/// LinkProperties is still supplied by its framework owner when a live network is registered.
#[allow(dead_code)] // Paired by the complete ConnectivityService constructor.
pub struct DnsManager {
    context: NativeApplicationContext,
    content_resolver: NativeContentResolver,
    dns_resolver: SpIBinder,
    private_dns_off: PrivateDnsConfig,
    // Java ConcurrentHashMap is separately synchronized from the three Handler-thread maps.
    private_dns: RwLock<HashMap<i32, PrivateDnsConfig>>,
    validation: Mutex<HashMap<i32, PrivateDnsValidationStatuses>>,
    link_properties: Mutex<HashMap<i32, LinkProperties>>,
    transports: Mutex<HashMap<i32, Vec<i32>>>,
    sample_validity: i32,
    success_threshold: i32,
    min_samples: i32,
    max_samples: i32,
}

impl DnsManager {
    /// Original class static value is constructed before the constructor body. The body reads
    /// this Context's ContentResolver and allocates four independent empty maps; resolver
    /// parameters remain zero until the later settings update.
    pub fn new(context: NativeApplicationContext, dns_resolver: SpIBinder) -> Result<Self, native_context_sdk::Error> {
        let private_dns_off = (*PRIVATE_DNS_OFF).clone();
        let content_resolver = context.content_resolver()?;
        Ok(Self {
            context,
            content_resolver,
            dns_resolver,
            private_dns_off,
            private_dns: RwLock::new(HashMap::new()),
            validation: Mutex::new(HashMap::new()),
            link_properties: Mutex::new(HashMap::new()),
            transports: Mutex::new(HashMap::new()),
            sample_validity: 0,
            success_threshold: 0,
            min_samples: 0,
            max_samples: 0,
        })
    }

    /// DnsManager.getPrivateDnsConfig() delegates to ConnectivitySettingsUtils on the same
    /// Context. Read `private_dns_mode` first; only a null/empty value reads the default mode.
    /// Unknown strings use opportunistic mode, and strict mode separately reads the specifier.
    /// The caller passes the original process Settings view, not a second resolver or cache.
    pub fn get_private_dns_config(
        &self,
        settings: &NativeSettingsIntClient,
    ) -> Result<PrivateDnsConfig, CallbackFailure> {
        let mut mode = settings.global_string(PRIVATE_DNS_MODE)?;
        if mode.as_ref().map_or(true, String::is_empty) {
            mode = settings.global_string(PRIVATE_DNS_DEFAULT_MODE)?;
        }
        match mode.as_deref() {
            Some("off") => Ok(PrivateDnsConfig::new(false)),
            Some("hostname") => {
                let hostname = settings.global_string(PRIVATE_DNS_SPECIFIER)?;
                Ok(PrivateDnsConfig::from_hostname(hostname.as_deref()))
            }
            _ => Ok(PrivateDnsConfig::new(true)),
        }
    }

    /// The original ConcurrentHashMap.getOrDefault returns its retained per-network value or
    /// the one static OFF value; this does not read Settings or synthesize network state.
    pub fn get_private_dns_config_for_network(&self, net_id: i32) -> PrivateDnsConfig {
        self.private_dns
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&net_id)
            .cloned()
            .unwrap_or_else(|| self.private_dns_off.clone())
    }
}
