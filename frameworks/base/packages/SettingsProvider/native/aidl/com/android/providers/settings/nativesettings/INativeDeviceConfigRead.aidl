// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.providers.settings.nativesettings;

import com.android.providers.settings.nativesettings.NativeDeviceConfigValue;
import com.android.providers.settings.nativesettings.NativeDeviceConfigProperties;

/** @hide Narrow typed read extension on Android's existing device_config Binder. */
interface INativeDeviceConfigRead {
    /** callingPackage is the caller's real ContentProvider attribution package. */
    NativeDeviceConfigValue readProperty(String namespace, String name, String callingPackage);
    /** Empty names reads the complete namespace; otherwise the snapshot contains requested keys. */
    NativeDeviceConfigProperties readProperties(String namespace, in String[] names,
            String callingPackage);
    /** callingPackage is checked against the original Binder UID before permission evaluation. */
    long getLong(String namespace, String name, long defaultValue, String callingPackage);

}
