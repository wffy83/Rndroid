// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.providers.settings.nativesettings;

import com.android.providers.settings.nativesettings.NativeDeviceConfigProperty;

/** @hide Narrow typed projection of DeviceConfig.Properties. */
parcelable NativeDeviceConfigProperties {
    String namespace;
    long generation;
    NativeDeviceConfigProperty[] properties;
}
