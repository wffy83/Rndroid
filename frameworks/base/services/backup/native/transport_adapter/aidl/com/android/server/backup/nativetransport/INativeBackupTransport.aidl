// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

import android.os.ParcelFileDescriptor;
import com.android.server.backup.nativetransport.INativeBackupTransportCallback;
import com.android.server.backup.nativetransport.NativeBackupTransportConnection;
import com.android.server.backup.nativetransport.NativeBackupTransportPackage;
import com.android.server.backup.nativetransport.NativeFullBackupRequest;
import com.android.server.backup.nativetransport.NativeKeyValueBackupRequest;
import com.android.server.backup.nativetransport.NativeRestoreSessionRequest;

/**
 * Native system-app transport authority.
 *
 * Every operation ID, backup-pass ID, and session ID is positive and scoped to one Binder
 * connection generation. Every stateful backup or restore request carries the same
 * adapter-issued `NativeBackupTransportConnection` identity for that D03 bind lease; its Binder
 * capability, not the numeric generation alone, authorizes the request. Calls in one backup pass
 * or restore session are consumed in Binder arrival order. The transport completes each accepted
 * operation exactly once, oneway, with the same operation ID; an unknown, stale,
 * cross-generation, or already-terminal pass/session fails instead of being attached to another
 * operation. Binder death, timeout, or cancellation terminally retires the current operation and
 * it is never replayed after reconnect.
 *
 * `backupPassId` is the opaque token for one continuous API-34 `finishBackup()` transaction.
 * It is distinct from `fullBackupSessionId`, which identifies only the full-backup stream nested
 * in that pass. A full request carries both IDs and binds them one-to-one. `finishBackupPass()`
 * consumes the matching backup-pass ID; `cancelFullBackup()` consumes the matching full-stream
 * ID and also retires its associated backup pass. A repeated finish/cancel must fail.
 *
 * Each ParcelFileDescriptor received by the transport is its Binder-duplicated descriptor. The
 * transport owns and closes that duplicate on every terminal path; it must not retain a restore
 * chunk descriptor after completing the corresponding operation.
 */
oneway interface INativeBackupTransport {
    const int NO_MORE_FULL_RESTORE_DATA = -1;
    const int TRANSPORT_OK = 0;
    const int TRANSPORT_ERROR = -1000;
    const int TRANSPORT_NOT_INITIALIZED = -1001;
    const int TRANSPORT_PACKAGE_REJECTED = -1002;
    const int AGENT_ERROR = -1003;
    const int AGENT_UNKNOWN = -1004;
    const int TRANSPORT_QUOTA_EXCEEDED = -1005;
    const int TRANSPORT_NON_INCREMENTAL_BACKUP_REQUIRED = -1006;

    const int FLAG_USER_INITIATED = 1;
    const int FLAG_INCREMENTAL = 2;
    const int FLAG_NON_INCREMENTAL = 4;
    const int FLAG_DATA_NOT_CHANGED = 8;

    const int CAPABILITY_CLIENT_SIDE_ENCRYPTION = 1;
    const int CAPABILITY_DEVICE_TO_DEVICE_TRANSFER = 2;
    const int CAPABILITY_FAKE_CLIENT_SIDE_ENCRYPTION = -2147483648;

    void getRegistration(long operationId, in INativeBackupTransportCallback callback);
    void getSchedule(long operationId, in INativeBackupTransportCallback callback);
    void getRestoreCatalog(long operationId, in INativeBackupTransportCallback callback);
    void getBackupPolicy(long operationId, in NativeBackupTransportPackage packageInfo,
            boolean fullBackup, in INativeBackupTransportCallback callback);

    void initializeDevice(long operationId, in NativeBackupTransportConnection connection,
            long backupPassId,
            in INativeBackupTransportCallback callback);
    void startKeyValueBackup(long operationId, in NativeBackupTransportConnection connection,
            in NativeKeyValueBackupRequest request,
            in ParcelFileDescriptor data, in INativeBackupTransportCallback callback);
    void clearBackupPackage(long operationId, in NativeBackupTransportConnection connection,
            long backupPassId,
            in NativeBackupTransportPackage packageInfo,
            in INativeBackupTransportCallback callback);
    void finishBackupPass(long operationId, in NativeBackupTransportConnection connection,
            long backupPassId,
            in INativeBackupTransportCallback callback);

    void startFullBackup(long operationId, in NativeBackupTransportConnection connection,
            in NativeFullBackupRequest request,
            in ParcelFileDescriptor socket, in INativeBackupTransportCallback callback);
    void checkFullBackupSize(long operationId, in NativeBackupTransportConnection connection,
            long fullBackupSessionId, long sizeBytes,
            in INativeBackupTransportCallback callback);
    void sendFullBackupData(long operationId, in NativeBackupTransportConnection connection,
            long fullBackupSessionId, int byteCount,
            in INativeBackupTransportCallback callback);
    void cancelFullBackup(long operationId, in NativeBackupTransportConnection connection,
            long fullBackupSessionId,
            in INativeBackupTransportCallback callback);

    void startRestoreSession(long operationId, in NativeBackupTransportConnection connection,
            in NativeRestoreSessionRequest request,
            in INativeBackupTransportCallback callback);
    void nextRestorePackage(long operationId, in NativeBackupTransportConnection connection,
            long restoreSessionId,
            in INativeBackupTransportCallback callback);
    void writeRestoreData(long operationId, in NativeBackupTransportConnection connection,
            long restoreSessionId,
            in ParcelFileDescriptor output, in INativeBackupTransportCallback callback);
    void writeNextFullRestoreChunk(long operationId,
            in NativeBackupTransportConnection connection, long restoreSessionId,
            in ParcelFileDescriptor output, in INativeBackupTransportCallback callback);
    void abortFullRestore(long operationId, in NativeBackupTransportConnection connection,
            long restoreSessionId,
            in INativeBackupTransportCallback callback);
    void finishRestoreSession(long operationId, in NativeBackupTransportConnection connection,
            long restoreSessionId,
            in INativeBackupTransportCallback callback);

    /**
     * Retires exactly this already-active D03 connection identity after adapter timeout,
     * non-death uncertainty, or disposal. It has no backup/restore completion semantics and must
     * never create endpoint state for an unknown, stale, or already-terminal carrier.
     */
    void retireTransportConnection(in NativeBackupTransportConnection connection);
}
