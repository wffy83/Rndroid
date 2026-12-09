// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.sharedstoragebackup.nativeobb;

/** Exactly-once terminal callback for one OBB backup or restore token. @hide */
oneway interface INativeObbOperationCallback {
    const int STATUS_SUCCESS = 0;
    const int STATUS_INVALID_REQUEST = -1;
    const int STATUS_PERMISSION_DENIED = -2;
    const int STATUS_PACKAGE_UNAVAILABLE = -3;
    const int STATUS_STORAGE_UNAVAILABLE = -4;
    const int STATUS_IO_FAILURE = -5;
    const int STATUS_CANCELLED = -6;
    const int STATUS_TIMED_OUT = -7;
    const int STATUS_BINDER_DIED = -8;
    const int STATUS_USER_STOPPED = -9;

    void onTerminal(int userId, long operationId, int status);
}
