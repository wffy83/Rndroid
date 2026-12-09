// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.providers.settings.nativesettings;

/** @hide One changed or atomically-read DeviceConfig property. */
parcelable NativeDeviceConfigProperty {
    String name;
    @nullable String value;
}
