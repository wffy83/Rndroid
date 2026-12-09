// Copyright (C) 2020 The Android Open Source Project
// Licensed under the Apache License, Version 2.0.
//! Original services/core/java/com/android/server/pm/verify/domain/DomainVerificationCollector.java.
//!
//! Package/SystemConfig/PlatformCompat retain their original authorities. Their inputs are the
//! caller's short-lived PackageFacts projection, never a second manifest or compatibility cache.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
use super::state::PackageFacts;
use native_core_oj::native_regex_sdk_owner::{CompiledPattern, Matcher};
use native_framework::{native_handler_runtime::CallbackFailure, native_patterns};
use native_framework::native_array_set::StringSet;
use std::sync::{Arc, Mutex, OnceLock};

/// Original Collector.RESTRICT_DOMAINS, evaluated by the existing PlatformCompat adapter.
pub const RESTRICT_DOMAINS: i64 = 175_408_749;
const MAX_DOMAINS_BYTE_SIZE: i32 = 1024 * 1024;

/// Original class static: the source comes from the actual shared Patterns.DOMAIN_NAME instance.
static DOMAIN_NAME_WITH_WILDCARD: OnceLock<Result<Arc<CompiledPattern>, CallbackFailure>> =
    OnceLock::new();

/// Original service-owned domain collector, shared by its state/settings/debug consumers.
/// matcher / member ownership / same CoreOj matcher, pattern and last UTF-16 input / last collector.
/// The private mutex covers reset plus matches, without changing service locks or callback order.
pub struct DomainVerificationCollector {
    matcher: Mutex<Arc<Matcher>>,
}

impl DomainVerificationCollector {
    pub fn new() -> Result<Self, CallbackFailure> {
        let pattern = DOMAIN_NAME_WITH_WILDCARD.get_or_init(|| {
            let patterns = native_patterns::shared()?;
            let mut source = "(\\*\\.)?".encode_utf16().collect::<Vec<_>>();
            source.extend_from_slice(patterns.domain_name.pattern());
            CompiledPattern::compile(Some(&source)).map_err(|(_, failure)| failure)
        }).as_ref().map_err(Clone::clone)?;
        Ok(Self { matcher: Mutex::new(pattern.matcher(Some(&[]))?) })
    }

    pub fn collect_all_web_domains(&self, pkg: &PackageFacts)
        -> Result<StringSet, CallbackFailure> {
        self.collect_set(pkg, false, true)
    }

    pub fn collect_valid_auto_verify_domains(&self, pkg: &PackageFacts)
        -> Result<StringSet, CallbackFailure> {
        self.collect_set(pkg, true, true)
    }

    pub fn collect_invalid_auto_verify_domains(&self, pkg: &PackageFacts)
        -> Result<StringSet, CallbackFailure> {
        self.collect_set(pkg, true, false)
    }

    pub fn contains_web_domain(&self, pkg: &PackageFacts, target: &str)
        -> Result<bool, CallbackFailure> {
        self.collect_domains(pkg, false, true, |host| Ok((host == target).then_some(()))).map(|v| v.is_some())
    }

    pub fn contains_auto_verify_domain(&self, pkg: &PackageFacts, target: &str)
        -> Result<bool, CallbackFailure> {
        self.collect_domains(pkg, true, true, |host| Ok((host == target).then_some(()))).map(|v| v.is_some())
    }

    fn collect_set(&self, pkg: &PackageFacts, auto_verify: bool, valid: bool)
        -> Result<StringSet, CallbackFailure> {
        let mut domains = StringSet::new();
        self.collect_domains(pkg, auto_verify, valid, |host| {
            domains.try_add(host.to_owned())?;
            Ok(None::<()>)
        })?;
        Ok(domains)
    }

    fn collect_domains<T>(&self, pkg: &PackageFacts, auto_verify: bool, valid: bool,
        mut collect: impl FnMut(&str) -> Result<Option<T>, CallbackFailure>) -> Result<Option<T>, CallbackFailure> {
        // Legacy per-domain selection deliberately follows V2, even on a V1 package.
        let legacy = auto_verify && !pkg.restrict_domains;
        if legacy && !pkg.linked_system_app && !pkg.intent_filters.iter()
            .any(|filter| filter.auto_verify && filter.handles_auto_verify_web_uris) {
            return Ok(None);
        }
        let valid = if !pkg.restrict_domains && !auto_verify { true } else { valid };
        let mut total_size = 0i32;
        let mut under_max_size = true;
        for filter in &pkg.intent_filters {
            if !under_max_size { break; }
            if legacy {
                if !filter.handles_web_uris { continue; }
            } else if (auto_verify && !filter.auto_verify) || !filter.has_default_category
                || !(if auto_verify { filter.handles_auto_verify_web_uris }
                     else { filter.handles_web_uris }) {
                continue;
            }
            for host in &filter.hosts {
                // The original legacy loop finishes all authorities in its selected filter;
                // only the modern loop checks the size between authorities.
                if !legacy && !under_max_size { break; }
                if self.is_valid_host(host)? == valid {
                    total_size = total_size.wrapping_add(Self::byte_size_of(host));
                    under_max_size = total_size < MAX_DOMAINS_BYTE_SIZE;
                    if let Some(result) = collect(host)? { return Ok(Some(result)); }
                }
            }
        }
        Ok(None)
    }

    fn byte_size_of(value: &str) -> i32 {
        // Same android.content.pm.verify.domain.DomainVerificationUtils.estimatedByteSizeOf.
        (value.encode_utf16().count() as i32).wrapping_mul(2).wrapping_add(12)
    }

    fn is_valid_host(&self, host: &str) -> Result<bool, CallbackFailure> {
        if host.is_empty() { return Ok(false); }
        let matcher = self.matcher.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let units = host.encode_utf16().collect::<Vec<_>>();
        matcher.reset_input(Some(&units))?;
        Ok(matcher.matches())
    }
}

#[cfg(test)]
mod domain_verification_collector_test {
    // Original services/tests/PackageManagerServiceTests/unit/src/com/android/server/pm/test/
    // verify/domain/DomainVerificationCollectorTest.kt. Mockito's Package/Compat/SystemConfig
    // returns are represented by the same short-lived production projection; no mock framework.
    use super::*;
    use super::super::state::{IntentFilterFacts, LEGACY_UNDEFINED};
    use std::collections::BTreeMap;

    fn pkg(use_v2: bool, auto_verify: bool, linked: bool) -> PackageFacts {
        let filter = |auto, default, web, only_web, hosts: &[&str]| IntentFilterFacts {
            auto_verify: auto, has_default_category: default, handles_web_uris: web,
            handles_auto_verify_web_uris: only_web,
            hosts: hosts.iter().map(|host| (*host).to_owned()).collect(),
        };
        PackageFacts {
            package_name: "com.test.pkg".into(), domain_set_id: String::new(),
            signature_sha256: None, system_package: false, linked_system_app: linked,
            restrict_domains: use_v2, settings_api_v2: use_v2,
            intent_filters: vec![
                filter(auto_verify, true, true, true, &["example1.com", "invalid1"]),
                filter(false, true, true, true, &["example2.com", "invalid2"]),
                filter(auto_verify, true, true, true, &["example3.com", "invalid3"]),
                filter(auto_verify, false, true, true, &["example4.com", "invalid4"]),
                filter(auto_verify, true, false, false, &["example5.com", "invalid5"]),
                filter(auto_verify, true, false, false, &["example6.com", "invalid6"]),
                filter(auto_verify, true, false, false, &["example7.com"]),
                filter(auto_verify, true, false, false, &[]),
                filter(auto_verify, true, false, false, &[]),
            ],
            user_states: BTreeMap::new(), legacy_verification_status: LEGACY_UNDEFINED,
            legacy_user_states: BTreeMap::new(),
        }
    }
    fn check(facts: PackageFacts, auto: &[&str], invalid: &[&str]) {
        let collector = DomainVerificationCollector::new().unwrap();
        let expected = |values: &[&str]| values.iter().map(|value| (*value).to_owned()).collect::<StringSet>();
        assert_eq!(collector.collect_all_web_domains(&facts).unwrap(),
            expected(&["example1.com", "example2.com", "example3.com"]));
        assert_eq!(collector.collect_valid_auto_verify_domains(&facts).unwrap(), expected(auto));
        assert_eq!(collector.collect_invalid_auto_verify_domains(&facts).unwrap(), expected(invalid));
    }
    #[test]
    fn verify_v1() {
        check(pkg(false, true, false), &["example1.com", "example2.com", "example3.com", "example4.com"],
            &["invalid1", "invalid2", "invalid3", "invalid4"]);
    }
    #[test]
    fn verify_v1_no_auto_verify() { check(pkg(false, false, false), &[], &[]); }
    #[test]
    fn verify_v1_force_auto_verify() {
        check(pkg(false, false, true), &["example1.com", "example2.com", "example3.com", "example4.com"],
            &["invalid1", "invalid2", "invalid3", "invalid4"]);
    }
    #[test]
    fn verify_v1_no_valid_intent_filter() {
        let collector = DomainVerificationCollector::new().unwrap();
        let mut facts = pkg(false, false, false);
        facts.intent_filters.truncate(2);
        facts.intent_filters[1].auto_verify = true;
        facts.intent_filters[1].handles_auto_verify_web_uris = false;
        assert_eq!(collector.collect_all_web_domains(&facts).unwrap(),
            ["example1.com".to_owned(), "example2.com".to_owned()].into_iter().collect());
        assert!(collector.collect_valid_auto_verify_domains(&facts).unwrap().is_empty());
        assert!(collector.collect_invalid_auto_verify_domains(&facts).unwrap().is_empty());
    }
    #[test]
    fn verify_v2() { check(pkg(true, true, false), &["example1.com", "example3.com"], &["invalid1", "invalid3"]); }
    #[test]
    fn verify_v2_no_auto_verify() { check(pkg(true, false, false), &[], &[]); }
    #[test]
    fn verify_v2_force_auto_verify_ignored() { check(pkg(true, false, true), &[], &[]); }
}
