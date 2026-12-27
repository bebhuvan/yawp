package io.github.bebhuvan.yawp.engine

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import io.github.bebhuvan.yawp.MainActivity
import io.github.bebhuvan.yawp.R

/**
 * Keeps an in-app voice note recording alive when the user locks the screen or switches apps. From
 * Android 13 its notification is only listed among the active apps, as yawp does not ask to send
 * notifications; the system's own microphone indicator shows either way.
 */
class RecordingForegroundService : Service() {
    private var wakeLock: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        ensureNotificationChannel()
        val type = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
        } else {
            0
        }
        val started = runCatching {
            ServiceCompat.startForeground(this, NOTIFICATION_ID, buildNotification(), type)
            true
        }.onFailure { err ->
            Log.w("yawp", "could not enter microphone foreground service: ${err.message}")
        }.getOrDefault(false)
        val token = intent?.getLongExtra(EXTRA_TOKEN, SessionGate.NONE)?.takeIf { it != SessionGate.NONE }
        val wanted = synchronized(lock) {
            if (!started && token != null && recording == token) {
                recording = null
            }
            inForeground = started
            recording != null
        }
        if (!started || !wanted) {
            stopSelf(startId)
            return START_NOT_STICKY
        }
        acquireWakeLock()
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        synchronized(lock) { inForeground = false }
        releaseWakeLock()
        runCatching {
            ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        }
        super.onDestroy()
    }

    private fun acquireWakeLock() {
        val existing = wakeLock
        if (existing != null && existing.isHeld) return
        val pm = getSystemService(Context.POWER_SERVICE) as? PowerManager ?: return
        val lock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "yawp:note-recording").apply {
            setReferenceCounted(false)
        }
        runCatching {
            // Safety ceiling slightly above the 60-minute recording limit.
            lock.acquire(WAKE_LOCK_TIMEOUT_MS)
            wakeLock = lock
        }
    }

    private fun releaseWakeLock() {
        val lock = wakeLock ?: return
        wakeLock = null
        runCatching {
            if (lock.isHeld) lock.release()
        }
    }

    private fun ensureNotificationChannel() {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager ?: return
        if (nm.getNotificationChannel(CHANNEL_ID) != null) return
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Voice notes",
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = "Shown while yawp is recording a voice note in the background."
            setShowBadge(false)
        }
        nm.createNotificationChannel(channel)
    }

    private fun buildNotification(): Notification {
        val openIntent = Intent(this, MainActivity::class.java).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        }
        val tapIntent = PendingIntent.getActivity(
            this,
            0,
            openIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_yawp_mark)
            .setContentTitle("yawp is listening")
            .setContentText("Recording a voice note on this device. Tap to return.")
            .setContentIntent(tapIntent)
            .setOngoing(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .build()
    }

    companion object {
        private const val CHANNEL_ID = "yawp_note_recording"
        private const val NOTIFICATION_ID = 4103
        private const val WAKE_LOCK_TIMEOUT_MS = 65L * 60L * 1000L
        private const val EXTRA_TOKEN = "token"

        private val lock = Any()

        /** The dictation this service is for. */
        private var recording: Long? = null
        private var inForeground = false

        fun start(context: Context, token: Long) {
            synchronized(lock) {
                recording = token
                runCatching {
                    val intent = Intent(context, RecordingForegroundService::class.java)
                        .putExtra(EXTRA_TOKEN, token)
                    ContextCompat.startForegroundService(context, intent)
                }.onFailure { err ->
                    Log.w("yawp", "could not start microphone foreground service: ${err.message}")
                    if (recording == token) recording = null
                }
            }
        }

        /**
         * Ends it when the dictation started as [token] is over. Android closes an app whose service
         * is stopped before it came to the foreground, so one still on its way there ends itself.
         */
        fun stop(context: Context, token: Long) {
            synchronized(lock) {
                if (recording != token) return
                recording = null
                if (!inForeground) return
                inForeground = false
                runCatching {
                    context.stopService(Intent(context, RecordingForegroundService::class.java))
                }
            }
        }
    }
}
