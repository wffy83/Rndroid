// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The process-wide libcore.net.NetworkSecurityPolicy and its original default.
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

/// The policy installed by the original application binding.
pub trait NetworkSecurityPolicy: Send + Sync {
    /// Determines whether this hostname permits cleartext traffic.
    fn cleartext_permitted(&self, hostname: Option<&[u16]>) -> Result<bool, String>;
    /// Determines whether this hostname requires certificate transparency.
    fn certificate_transparency_required(&self, hostname: Option<&[u16]>) -> Result<bool, String>;
}

static INSTANCE: Lazy<Mutex<Option<Arc<dyn NetworkSecurityPolicy>>>> = Lazy::new(|| Mutex::new(None));

pub fn set(policy: Arc<dyn NetworkSecurityPolicy>) {
    let previous = INSTANCE.lock().unwrap_or_else(|e| e.into_inner()).replace(policy);
    drop(previous);
}

pub fn cleartext_permitted(hostname: Option<&[u16]>) -> Result<bool, String> {
    let policy = INSTANCE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match policy {
        Some(policy) => policy.cleartext_permitted(hostname),
        None => Ok(true),
    }
}

pub fn certificate_transparency_required(hostname: Option<&[u16]>) -> Result<bool, String> {
    let policy = INSTANCE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match policy {
        Some(policy) => policy.certificate_transparency_required(hostname),
        None => Ok(false),
    }
}
