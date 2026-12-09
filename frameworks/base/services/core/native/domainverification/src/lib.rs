// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 DomainVerification owner: authority, persistence, Binder, Shell, and client.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_domain_verification;

mod binder_service;
mod collector;
mod error;
#[cfg(not(native_services_image))]
pub use collector::DomainVerificationCollector;
pub use error::DomainVerificationError;
mod client;
mod persistence;
mod runtime;
mod state;
mod system_server;
#[cfg(target_os = "android")]
mod settings_reader;
#[cfg(target_os = "android")]
pub use settings_reader::DomainVerificationSettingsReadError;

#[cfg(not(native_services_image))]
pub use binder_service::NativeDomainVerificationService;
#[cfg(not(native_services_image))]
pub use client::NativeDomainVerificationClient;
pub use persistence::{
    DomainVerificationSettingsAttachment,
    DomainVerificationSettingsFragments,
    NativeDomainVerificationSettingsParticipant,
};
#[cfg(not(native_services_image))]
pub use persistence::{DomainVerificationSettingsCodec};
pub use runtime::{
    DomainVerificationPackageInstallOperation,
    DomainVerificationPackageInstallTransaction,
    DomainVerificationPackageIntentFilter,
    DomainVerificationPackageLifecycleEvent,
    DomainVerificationPackageProjection,
    DomainVerificationPackageRemovalTransaction,
    DomainVerificationPackageUserState,
    DomainVerificationParsedPackageInstallFacts,
    DomainVerificationScheduler,
    DomainVerificationTemporaryAllowlist,
    DomainVerificationVerifierComponent,
    DomainVerificationVerifierSnapshot,
    VerificationBroadcast,
};
#[cfg(not(native_services_image))]
pub use runtime::{
    DomainVerificationBroadcastOptions,
    DomainVerificationBroadcastPayloadCodec,
    DomainVerificationOpaqueBroadcastPayload,
    LegacyVerificationRequest,
    DOMAIN_VERIFICATION_SYSTEM_UID,
    PHASE_ACTIVITY_MANAGER_READY,
    PHASE_BOOT_COMPLETED,
    RESTRICT_DOMAINS_CHANGE_ID,
    SETTINGS_API_V2_CHANGE_ID,
};
#[cfg(not(native_services_image))]
pub use state::{
    PackageFacts, APPROVAL_DISABLED, APPROVAL_INSTANT_APP, APPROVAL_LEGACY_ALWAYS,
    APPROVAL_LEGACY_ASK, APPROVAL_NONE, APPROVAL_NOT_INSTALLED, APPROVAL_SELECTION,
    APPROVAL_UNDECLARED, APPROVAL_UNVERIFIED, APPROVAL_VERIFIED, ERROR_DOMAIN_SET_ID_INVALID,
    ERROR_UNABLE_TO_APPROVE, ERROR_UNKNOWN_DOMAIN, STATUS_OK,
};
pub use system_server::{
    compose_native_domain_verification,
    DomainVerificationActivityManagerEffects,
    DomainVerificationBroadcastEffects,
    DomainVerificationDeviceIdleEffects,
    DomainVerificationPackageEffects,
    DomainVerificationPackageFactsEffects,
    DomainVerificationPermissionEffects,
    DomainVerificationPlatformCompatEffects,
    DomainVerificationSettingsEffects,
    DomainVerificationSystemConfigEffects,
    DomainVerificationUserEffects,
    NativeDomainVerificationActivityManagerAdapter,
    NativeDomainVerificationLegacyAdapter,
    NativeDomainVerificationPackageAdapter,
    NativeDomainVerificationSystemServerDependencies,
};
#[cfg(not(native_services_image))]
pub use system_server::{NativeDomainVerificationUserAdapter, UnpublishedNativeDomainVerificationService};

/// Context.DOMAIN_VERIFICATION_SERVICE. This owner replaces the existing authority; it does not
/// publish a parallel Native-only service name.
pub const DOMAIN_VERIFICATION_SERVICE_NAME: &str = "domain_verification";
