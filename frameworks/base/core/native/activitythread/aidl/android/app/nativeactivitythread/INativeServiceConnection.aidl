// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeComponentName;

/** @hide Native counterpart of the app-owned `IServiceConnection` Binder callback. */
oneway interface INativeServiceConnection {
    void connected(in NativeComponentName component, in @nullable IBinder endpoint, boolean dead);
}
