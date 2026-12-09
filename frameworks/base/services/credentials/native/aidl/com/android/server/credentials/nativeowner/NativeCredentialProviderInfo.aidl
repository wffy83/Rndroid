// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.credentials.nativeowner;

/** @hide Package-owned facts consumed by the Credential provider-discovery policy. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeCredentialProviderInfo {
    String componentName;
    String packageName;
    int uid;
    String processName;
    @nullable String serviceLabel;
    @nullable String overrideLabel;
    @nullable String settingsSubtitle;
    int iconResourceId;
    boolean exported;
    boolean directBootAware;
    String[] capabilities;
    boolean systemProvider;
    boolean enabled;
    boolean primary;
}
