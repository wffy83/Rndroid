// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.pm.nativeshortcut;

/** @hide Native value form of android.app.Person persisted by ShortcutInfo. */
@RustDerive(Clone=true, PartialEq=true)
parcelable NativePerson {
    @nullable String name;
    @nullable String uri;
    @nullable String key;
    @nullable byte[] iconPng;
    boolean bot;
    boolean important;
}
