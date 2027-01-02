package io.github.johannso.yappr

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.drawable.Icon
import android.os.Build
import android.os.IBinder
import android.provider.Settings
import android.util.Log
import android.widget.Toast

/**
 * Records the tile's notes while someone uses another app or turns the screen
 * off. As long as it does, a notification says so and has the buttons to stop.
 * It never shows what was said: others can see it on the lock screen.
 */
class NoteService : Service() {
  private lateinit var dictation: Dictation
  private lateinit var notifications: NotificationManager
  private var shown = Dictation.Phase.IDLE
  private var startedAt = 0L
  private var poppedUp = false
  /** The number of the last command, so that a newer one isn't stopped. */
  private var last = 0

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    notifications = getSystemService(NotificationManager::class.java)
    makeChannels()
    // Nothing is ever typed from here.
    dictation = Dictation(this, Phone.Place.TILE, ::render, ::say) { false }
    dictation.sayKept = ::sayKept
    dictation.open()
    running = this
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    last = startId
    when (intent?.action) {
      START -> begin()
      STOP -> dictation.stop()
      CANCEL -> if (dictation.phase == Dictation.Phase.RECORDING) {
        dictation.cancel()
        say(getString(R.string.cancelled))
      }
      // Swiped away. Nothing may listen without saying so.
      SHOW -> if (dictation.phase != Dictation.Phase.IDLE) show(dictation.phase)
    }
    NoteActivity.done()
    if (dictation.phase == Dictation.Phase.IDLE) stopSelf(last)
    return START_NOT_STICKY
  }

  override fun onDestroy() {
    if (running === this) running = null
    // What was said until now still becomes text.
    dictation.close()
    Phone.listen(Phone.Place.TILE, null)
    YapprTileService.redraw()
    super.onDestroy()
  }

  private fun begin() {
    if (dictation.phase == Dictation.Phase.RECORDING) return
    startedAt = System.currentTimeMillis()
    poppedUp = false
    try {
      // Before the microphone, which Android would mute otherwise.
      show(Dictation.Phase.RECORDING)
    } catch (e: RuntimeException) {
      // Whoever tapped was gone again before this came.
      Log.w("yappr", "can't record a note: $e")
      return sayNoMicrophone(this)
    }
    notifications.cancel(RESULT)
    if (!dictation.start()) show(dictation.phase)
  }

  private fun popUp() {
    if (poppedUp || shown != Dictation.Phase.RECORDING) return
    poppedUp = true
    notifications.notify(LISTENING, listening(recording = true, popUp = true))
  }

  /** Something changed, perhaps only the connection. */
  private fun render() {
    val phase = dictation.phase
    if (phase == shown) return
    show(phase)
    if (phase == Dictation.Phase.IDLE) stopSelf(last)
  }

  private fun show(phase: Dictation.Phase) {
    val notification = listening(phase == Dictation.Phase.RECORDING)
    when {
      phase == Dictation.Phase.IDLE -> stopForeground(STOP_FOREGROUND_REMOVE)
      shown != Dictation.Phase.IDLE -> notifications.notify(LISTENING, notification)
      Build.VERSION.SDK_INT >= 30 ->
        startForeground(LISTENING, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
      else -> startForeground(LISTENING, notification)
    }
    shown = phase
    YapprTileService.redraw()
  }

  private fun listening(recording: Boolean, popUp: Boolean = false): Notification {
    val builder = Notification.Builder(this, CHANNEL_LISTENING)
      .setSmallIcon(R.drawable.ic_keyboard_mic)
      .setColor(Theme.of(this).accentInk)
      .setContentTitle(getString(if (recording) R.string.note_listening else R.string.note_writing))
      .setOngoing(true)
      .setOnlyAlertOnce(!popUp)
      .setLocalOnly(true)
      .setVisibility(Notification.VISIBILITY_PUBLIC)
      .setDeleteIntent(command(SHOW))
    if (Build.VERSION.SDK_INT >= 31) {
      builder.setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
    }
    if (recording) {
      builder
        .setWhen(startedAt)
        .setShowWhen(true)
        .setUsesChronometer(true)
        .addAction(action(R.drawable.ic_keyboard_check, R.string.note_done, STOP).build())
        .addAction(
          action(R.drawable.ic_keyboard_close, R.string.note_cancel, CANCEL).apply {
            // In a pocket, only stopping may happen by accident.
            if (Build.VERSION.SDK_INT >= 31) setAuthenticationRequired(true)
          }.build(),
        )
    }
    // Afterwards there is no button: it would be where "Done" just was, and take
    // the second tap of a finger that taps twice.
    return builder.build()
  }

  private fun action(icon: Int, label: Int, what: String) =
    Notification.Action.Builder(Icon.createWithResource(this, icon), getString(label), command(what))

  private fun command(what: String) = PendingIntent.getService(
    this, 0, Intent(this, NoteService::class.java).setAction(what), PendingIntent.FLAG_IMMUTABLE,
  )

  private fun makeChannels() {
    // It pops up, but in silence: a sound would be in the recording.
    val listening = NotificationChannel(
      CHANNEL_LISTENING,
      getString(R.string.note_channel_listening),
      NotificationManager.IMPORTANCE_HIGH,
    ).apply {
      description = getString(R.string.note_channel_listening_about)
      setSound(null, null)
      enableVibration(false)
      setShowBadge(false)
    }
    val done = NotificationChannel(
      CHANNEL_DONE, getString(R.string.note_channel_done), NotificationManager.IMPORTANCE_LOW,
    )
    notifications.createNotificationChannels(listOf(listening, done))
  }

  private fun say(message: String) {
    Toast.makeText(this, message, Toast.LENGTH_LONG).show()
  }

  /** The way to a note in the history, but not what it says. */
  private fun sayKept(id: Long, problem: String?) {
    val open = Intent(this, MainActivity::class.java)
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      .putExtra(MainActivity.EXTRA_ENTRY, id)
    val notification = Notification.Builder(this, CHANNEL_DONE)
      .setSmallIcon(R.drawable.ic_keyboard_mic)
      .setColor(Theme.of(this).accentInk)
      .setContentTitle(getString(if (problem == null) R.string.saved else R.string.note_waits))
      .setContentText(problem)
      .setAutoCancel(true)
      .setContentIntent(
        PendingIntent.getActivity(
          this, RESULT, open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        ),
      )
      .build()
    notifications.notify(RESULT, notification)
  }

  companion object {
    private const val START = "start"
    private const val STOP = "stop"
    private const val CANCEL = "cancel"
    private const val SHOW = "show"
    private const val LISTENING = 1
    private const val RESULT = 2
    private const val CHANNEL_LISTENING = "listening"
    private const val CHANNEL_DONE = "done"

    private var running: NoteService? = null

    /** What the tile shows. */
    val phase get() = running?.shown ?: Dictation.Phase.IDLE

    /** Only from something that is on the screen, see [NoteActivity]. */
    fun start(context: Context) {
      try {
        context.startService(Intent(context, NoteService::class.java).setAction(START))
      } catch (e: IllegalStateException) {
        Log.w("yappr", "can't record a note: $e")
        sayNoMicrophone(context)
        NoteActivity.done()
      }
    }

    fun sayNoMicrophone(context: Context) =
      Toast.makeText(context, R.string.no_microphone, Toast.LENGTH_LONG).show()

    fun stop() {
      running?.dictation?.stop()
    }

    /** Before that, older versions don't let the notification pop up. */
    fun panelClosed() {
      running?.popUp()
    }

    /** Whether Android would show that it listens. */
    fun canBeSeen(context: Context): Boolean {
      val manager = context.getSystemService(NotificationManager::class.java)
      return manager.areNotificationsEnabled() &&
        manager.getNotificationChannel(CHANNEL_LISTENING)?.importance !=
        NotificationManager.IMPORTANCE_NONE
    }

    /** Where Android can be told to show it. */
    fun settings(context: Context): Intent {
      val manager = context.getSystemService(NotificationManager::class.java)
      // If only this kind is off, the app's page looks as if all were well.
      val intent = if (manager.areNotificationsEnabled()) {
        Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
          .putExtra(Settings.EXTRA_CHANNEL_ID, CHANNEL_LISTENING)
      } else {
        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
      }
      return intent.putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName)
    }

    /** The app shows how the last note ended. */
    fun forgetResult(context: Context) =
      context.getSystemService(NotificationManager::class.java).cancel(RESULT)
  }
}
