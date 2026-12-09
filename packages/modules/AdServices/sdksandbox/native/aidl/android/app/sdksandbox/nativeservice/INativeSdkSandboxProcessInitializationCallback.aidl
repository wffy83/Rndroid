// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.sdksandbox.nativeservice;

/** Completes the fail-closed initialization of one real SDK sandbox process. */
oneway interface INativeSdkSandboxProcessInitializationCallback {
    void onInitializationComplete();
    void onInitializationFailure(String message);
}
