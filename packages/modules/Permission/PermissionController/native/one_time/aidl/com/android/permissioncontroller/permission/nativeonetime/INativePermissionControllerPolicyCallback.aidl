// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.permissioncontroller.permission.nativeonetime;

/**
 * One-shot completion for PermissionPolicy's PermissionController operations.
 *
 * The callback preserves the API-34 AndroidFuture completion boundary. Binder death and an
 * absent callback are handled by the caller's ServiceConnector request timeout; the app owner
 * must invoke exactly one terminal method after its real policy mutation has finished.
 *
 * @hide
 */
oneway interface INativePermissionControllerPolicyCallback {
    void onComplete(boolean successful);
    void onError(String message);
}
