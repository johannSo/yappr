package io.github.johannso.yappr

import android.Manifest
import android.app.Activity
import android.app.ActivityOptions
import android.app.PendingIntent
import android.app.SearchManager
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.speech.RecognizerIntent
import android.view.Gravity
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.core.content.IntentCompat
import androidx.core.view.WindowCompat

/**
 * Listens for an app that asks Android for `ACTION_RECOGNIZE_SPEECH`, as SwiftKey
 * does. Any app can open this. So it says who gets the text, listens only while
 * it's in front, and hands out nothing but what was said just now.
 */
class VoiceInputActivity : Activity(), VoiceSession.Host {
  private var session: VoiceSession? = null
  private var begun = false
  /** Gets the text instead of whoever opened this, if they said so. */
  private var reply: PendingIntent? = null
  private var extras: Bundle? = null
  private var receivers = emptyList<String>()

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    // Android ended the app meanwhile. Nobody expects it to listen now.
    if (savedInstanceState != null) return finish()
    try {
      reply = IntentCompat.getParcelableExtra(
        intent, RecognizerIntent.EXTRA_RESULTS_PENDINGINTENT, PendingIntent::class.java,
      )
      extras = intent.getBundleExtra(RecognizerIntent.EXTRA_RESULTS_PENDINGINTENT_BUNDLE)
    } catch (_: RuntimeException) {
      // Whatever they put in there, it isn't what it should be.
      return finish()
    }
    // The one who gets the text comes first.
    receivers = listOfNotNull(reply?.creatorPackage, callingPackage)
    Phone.open(this)
    Feel.read(Phone.keyboard)

    val session = VoiceSession(this, Phone.Place.VOICE_REQUEST, this)
    this.session = session
    val look = Theme.of(this)
    val panel = VoiceView(this, look, receivers.firstOrNull()?.let(::nameOf), session)
    session.view = panel
    val whole = FrameLayout(this)
    whole.addView(panel, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM))
    window.setLayout(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
    setContentView(whole)
    // The panel reaches behind the gesture bar.
    WindowCompat.setDecorFitsSystemWindows(window, false)
    WindowCompat.getInsetsController(window, whole).isAppearanceLightNavigationBars =
      look === Theme.light
  }

  /** Only now it's certain that someone sees it, and not the lock screen. */
  override fun onWindowFocusChanged(focused: Boolean) {
    super.onWindowFocusChanged(focused)
    if (!focused || begun || isFinishing) return
    begun = true
    session?.open(
      password = false,
      secret = false,
      wanted = receivers.isNotEmpty(),
      trusted = receivers.all(::mayListen),
    )
  }

  /** Something else is in front, so nobody would see that this listens. */
  override fun onPause() {
    session?.close()?.let(::tell)
    if (!isFinishing) finish()
    super.onPause()
  }

  override fun onDestroy() {
    session?.forget()
    super.onDestroy()
  }

  private fun mayListen(name: String) =
    packageManager.checkPermission(Manifest.permission.RECORD_AUDIO, name) ==
      PackageManager.PERMISSION_GRANTED

  private fun nameOf(name: String) = try {
    packageManager.getApplicationLabel(packageManager.getApplicationInfo(name, 0)).toString()
  } catch (_: PackageManager.NameNotFoundException) {
    name
  }

  override fun type(text: String): Boolean {
    val answer = Intent()
    if (reply != null) extras?.let(answer::putExtras)
    answer.putStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS, arrayListOf(text))
    val reply = reply
    if (reply == null) {
      setResult(RESULT_OK, answer)
      return true
    }
    // Where a search looks for it.
    answer.putExtra(SearchManager.QUERY, text)
    return try {
      reply.send(this, RESULT_OK, answer, null, null, null, open())
      true
    } catch (_: PendingIntent.CanceledException) {
      false
    }
  }

  /** The answer may open a page of the app. Someone just spoke for that. */
  private fun open(): Bundle? {
    if (Build.VERSION.SDK_INT < 34) return null
    @Suppress("DEPRECATION")
    val mode = if (Build.VERSION.SDK_INT >= 36) {
      ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOW_IF_VISIBLE
    } else {
      ActivityOptions.MODE_BACKGROUND_ACTIVITY_START_ALLOWED
    }
    return ActivityOptions.makeBasic().setPendingIntentBackgroundActivityStartMode(mode).toBundle()
  }

  override fun back(result: Int) {
    tell(result)
    finish()
  }

  /** The text has set its own result, and would be lost with a new one. */
  private fun tell(result: Int) {
    if (result != RESULT_OK) setResult(result)
  }

  override fun openApp() {
    startActivity(
      Intent(this, MainActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        .putExtra(MainActivity.EXTRA_VOICE, true),
    )
  }
}
