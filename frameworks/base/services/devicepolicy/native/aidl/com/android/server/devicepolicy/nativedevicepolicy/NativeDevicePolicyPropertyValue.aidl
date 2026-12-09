// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.devicepolicy.nativedevicepolicy;

import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyBundle;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyComponent;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyPersistableBundle;
import com.android.server.devicepolicy.nativedevicepolicy.NativeDevicePolicyTrustAgent;

/**
 * @hide Typed Android 14 ActiveAdmin, DevicePolicyData, and PolicyDefinition value.
 *
 * `kind` selects exactly one scalar/container field.  A null `stringValues` is distinct from an
 * empty array for the few DevicePolicy APIs whose persisted list may be null.
 */
parcelable NativeDevicePolicyPropertyValue {
    int kind;
    boolean booleanValue;
    int integerValue;
    long longValue;
    @nullable String stringValue;
    @nullable String[] stringValues;
    @nullable NativeDevicePolicyComponent componentValue;
    @nullable NativeDevicePolicyBundle bundleValue;
    @nullable NativeDevicePolicyBundle[] bundleValues;
    @nullable NativeDevicePolicyPersistableBundle persistableBundleValue;
    @nullable NativeDevicePolicyTrustAgent[] trustAgentValues;
}
