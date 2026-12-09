// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** @hide One IntentFilter host and optional port; -1 means no declared port. */
parcelable NativeDataAuthority {
    String host;
    int port = -1;
}
