// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.providers.settings.nativesettings;

/** @hide One Settings.Config record, retaining absent separately from a present Java null. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativeDeviceConfigValue {
    /** SettingsProvider's live generation for this property's namespace prefix. */
    long generation;
    boolean present;
    @nullable String value;
}
