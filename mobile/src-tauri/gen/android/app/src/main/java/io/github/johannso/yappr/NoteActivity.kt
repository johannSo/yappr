package io.github.johannso.yappr

import android.app.Activity
import android.app.ActivityManager
import android.app.ActivityManager.RunningAppProcessInfo
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.WindowManager

/**
 * Nobody sees this. It's there for the moment in which a note begins: Android
 * only promises the microphone to a service that was started while the app was on
 * the screen, and a tile doesn't count.
 */
class NoteActivity : Activity() {
  private val main = Handler(Looper.getMainLooper())
  private var until = 0L

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    // Touches and the keyboard stay with the app underneath.
    window.addFlags(
      WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
        WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE,
    )
    waiting = this
  }

  override fun onResume() {
    super.onResume()
    if (until != 0L) return
    until = SystemClock.uptimeMillis() + LONGEST_MS
    begin()
  }

  /**
   * Straight after unlocking, this is here before Android counts it as on the
   * screen. The service would be refused then, or hear nothing.
   */
  private fun begin() {
    val seen = RunningAppProcessInfo().also(ActivityManager::getMyMemoryState).importance
    when {
      seen <= RunningAppProcessInfo.IMPORTANCE_FOREGROUND -> {
        NoteService.start(this)
        main.postDelayed(::finish, LONGEST_MS)
      }
      SystemClock.uptimeMillis() < until -> main.postDelayed(::begin, 50)
      else -> {
        NoteService.sayNoMicrophone(this)
        finish()
      }
    }
  }

  override fun onDestroy() {
    main.removeCallbacksAndMessages(null)
    if (waiting === this) waiting = null
    super.onDestroy()
  }

  companion object {
    /** If the screen or the service never comes. */
    private const val LONGEST_MS = 3000L
    private var waiting: NoteActivity? = null

    /** The microphone is on, or it certainly won't be. */
    fun done() {
      waiting?.finish()
    }
  }
}
