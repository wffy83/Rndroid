// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

import android.app.nativeactivitythread.NativeApplicationStorageData;
import android.app.nativeactivitythread.NativeBindApplicationData;
import android.app.nativeactivitythread.NativeActivityClientTransaction;
import android.app.nativeactivitythread.NativeBroadcastDelivery;
import android.app.nativeactivitythread.NativeIntent;
import android.app.nativeactivitythread.NativeReceiverInfo;
import android.app.nativeactivitythread.NativeServiceInfo;
import android.app.nativeactivitythread.NativeServiceStartArgs;
import android.app.nativeactivitythread.NativeConfigurationData;
import android.app.nativeactivitythread.NativeLaunchBundle;
import android.content.nativecontent.INativeContentProvider;
import android.content.nativecontent.NativeAcquiredProvider;
import android.content.nativecontent.NativeContentProviderInfo;
import com.android.server.backup.nativeagent.INativeBackupAgentConnectionCallback;
import com.android.server.backup.nativeagent.NativeBackupAgentBindRequest;
import com.android.server.pm.nativepackage.NativeApplicationResources;

/**
 * @hide Native counterpart of the non-UI `IApplicationThread` callbacks used by D03.
 *
 * Application, Service, Receiver, low-memory and trim-memory lifecycle calls are unmarshaled by
 * the Binder pool and dispatched by the process main Looper. `setProcessState` and
 * `updateTimeZone` run directly on the calling Binder thread, matching API 34; former ART
 * transitional-GC work is folded away by the Native runtime.
 */
oneway interface INativeApplicationThread {
    void bindApplication(in NativeBindApplicationData data);
    void scheduleApplicationStorageChanged(in NativeApplicationStorageData storageData);
    void scheduleExit();
    void scheduleCrash(String message, int typeId, in byte[] ownerPayload);
    void setProcessState(int state);
    /** Original ApplicationThread callback: clears this process' libcore/ICU default caches. */
    void updateTimeZone();
    void scheduleCreateService(in IBinder serviceToken, in NativeServiceInfo info, int processState);
    void scheduleServiceArgs(in IBinder serviceToken, in NativeServiceStartArgs[] args);
    void scheduleBindService(in IBinder serviceToken, in NativeIntent intent,
            boolean rebind, int processState, long bindSequence);
    void scheduleUnbindService(in IBinder serviceToken, in NativeIntent intent);
    void scheduleStopService(in IBinder serviceToken);
    void scheduleTimeoutService(in IBinder serviceToken, int startId);
    void scheduleRegisteredReceiver(in IBinder receiver,
            in NativeBroadcastDelivery delivery);
    void scheduleReceiver(in NativeReceiverInfo receiver,
            in NativeBroadcastDelivery delivery);
    void dispatchPackageBroadcast(int command, in String[] packages);
    /**
     * API-34 backup-agent lifecycle on this process' canonical ApplicationThread Binder.
     *
     * The request is issued only after AMS has published its generation-bound BackupRecord.
     * ActivityThread dispatches creation and destruction on the same main Handler as every other
     * component lifecycle callback; the returned INativeBackupAgent remains a separate agent
     * Binder endpoint.
     */
    void scheduleCreateBackupAgent(in NativeBackupAgentBindRequest request,
            INativeBackupAgentConnectionCallback callback);
    void scheduleDestroyBackupAgent(int targetUserId, String packageName,
            long connectionGeneration);
    void scheduleLowMemory();
    void scheduleTrimMemory(int level);
    /** Removes process-local references for the exact dead provider Binder identity. */
    void unstableProviderDied(INativeContentProvider provider);
    /** Installs and publishes one AMS-resolved provider on the app main Handler. */
    void scheduleInstallProvider(in NativeContentProviderInfo provider);
    /** Original direct Binder-thread callback, waking the same ActivityThread ProviderKey. */
    void notifyContentProviderPublishStatus(in NativeAcquiredProvider holder,
            String authorities, int userId, boolean published);
    /** Original direct Binder-thread StrictMode notification; not a main-Looper message. */
    void notifyCleartextNetwork(in byte[] firstPacket);
    /** Original ConfigurationChangeItem preExecute followed by main H execution. */
    void scheduleConfigurationChange(in NativeConfigurationData configuration, int deviceId);
    /** Original ActivityConfigurationChangeItem, retaining its ActivityRecord token. */
    void scheduleActivityConfigurationChange(in IBinder token, in NativeConfigurationData configuration);
    /** Original MoveToDisplayItem; no synthesized display lookup on the receiver. */
    void scheduleActivityMovedToDisplay(in IBinder token, int displayId,
            in NativeConfigurationData configuration);
    /** Original lifecycle-only ClientTransaction: calling-thread preExecute then H. */
    void scheduleTransaction(in NativeActivityClientTransaction transaction);
    /** Original direct Binder-thread network sequence write, not a main-H transaction. */
    void setNetworkBlockSeq(long procStateSeq);
    /** Original ApplicationThread notification posted to the same H with what=149. */
    void scheduleEnterAnimationComplete(@nullable IBinder token);
    /** Original ApplicationThread.setCoreSettings, queued on the same H. */
    void setCoreSettings(in @nullable NativeLaunchBundle settings);
    /** Original ApplicationThread.scheduleApplicationInfoChanged for the changed asset paths. */
    void scheduleApplicationInfoChanged(in NativeApplicationResources resources);
}
