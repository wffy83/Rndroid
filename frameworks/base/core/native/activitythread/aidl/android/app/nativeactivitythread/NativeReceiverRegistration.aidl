// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeIntentFilter;

/** @hide Context.registerReceiver facts supplied to ActivityManager. */
parcelable NativeReceiverRegistration {
    /** ContextImpl.mMainThread.getApplicationThread(), distinct from the receiver/IPC caller. */
    @nullable IBinder caller;
    @nullable IBinder receiver;
    NativeIntentFilter filter;
    String packageName;
    @nullable String featureId;
    @nullable String receiverId;
    @nullable String requiredPermission;
    int userId;
    int flags;
}
