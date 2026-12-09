// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.sdksandbox.nativeservice;

/** Acknowledges that beforeUnloadSdk has been posted on the sandbox main Looper. */
oneway interface INativeUnloadSdkCallback {
    void onUnloadSdk();
}
