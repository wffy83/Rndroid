// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.sdksandbox.nativeservice;

/** Persistent application callback for SDK sandbox process death. */
oneway interface INativeSdkSandboxProcessDeathCallback {
    void onSdkSandboxDied();
}
