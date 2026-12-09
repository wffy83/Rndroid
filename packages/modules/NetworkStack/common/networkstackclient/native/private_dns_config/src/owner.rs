// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStack's android.net.shared.PrivateDnsConfig value authority.

use std::{net::IpAddr, sync::Arc};

struct Fields {
    use_tls: bool,
    hostname: String,
    ips: Vec<IpAddr>,
}

/// Shared immutable configuration selected by Connectivity's DNS manager.
#[derive(Clone)]
pub struct PrivateDnsConfig(Arc<Fields>);

impl PrivateDnsConfig {
    /// Original no-argument and boolean constructors use an empty hostname and address array.
    pub fn new(use_tls: bool) -> Self {
        Self(Arc::new(Fields {
            use_tls,
            hostname: String::new(),
            ips: Vec::new(),
        }))
    }

    /// Original (hostname, null) constructor. An absent or empty hostname disables TLS.
    pub fn from_hostname(hostname: Option<&str>) -> Self {
        let hostname = hostname.unwrap_or_default();
        Self(Arc::new(Fields {
            use_tls: !hostname.is_empty(),
            hostname: hostname.to_owned(),
            ips: Vec::new(),
        }))
    }

    /// Whether this configuration enables DNS over TLS.
    pub fn use_tls(&self) -> bool {
        self.0.use_tls
    }

    /// Whether TLS must authenticate the configured provider hostname.
    pub fn in_strict_mode(&self) -> bool {
        self.0.use_tls && !self.0.hostname.is_empty()
    }

    /// The configured strict-mode hostname, empty when no provider is selected.
    pub fn hostname(&self) -> &str {
        &self.0.hostname
    }

    /// The count of resolved provider addresses already attached to this configuration.
    pub fn ip_count(&self) -> usize {
        self.0.ips.len()
    }
}
