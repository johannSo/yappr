package io.github.johannso.yappr

import android.content.Intent
import android.inputmethodservice.InputMethodService
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import androidx.core.view.WindowCompat

/**
 * Yappr Voice: what other keyboards change to when someone taps their
 * microphone. It has no keys. It listens at once, types the text and changes
 * back.
 */
class YapprVoiceService : InputMethodService(), VoiceSession.Host {
  private val main = Handler(Looper.getMainLooper())
  /** Whoever asks a text field for its text waits for the app it's in. */
  private val asking = HandlerThread("yappr-voice").apply { start() }
  private val asker = Handler(asking.looper)
  private lateinit var session: VoiceSession
  /** Android makes a new service each time a keyboard changes to this one. */
  private var begun = false
  private var typed = false
  private var gone = false
  private val leave = Runnable { changeBack() }
  private var password = false
  /** What is in front of the cursor. */
  @Volatile private var before: Char? = null

  override fun onCreate() {
    super.onCreate()
    session = VoiceSession(this, Phone.Place.VOICE_METHOD, this)
    Phone.open(this)
  }

  override fun onCreateInputView(): View {
    val look = Theme.of(this)
    window.window?.let {
      WindowCompat.getInsetsController(it, it.decorView).isAppearanceLightNavigationBars =
        look === Theme.light
    }
    Feel.read(Phone.keyboard)
    return VoiceView(this, look, null, session).also { session.view = it }
  }

  override fun onStartInputView(info: EditorInfo?, restarting: Boolean) {
    super.onStartInputView(info, restarting)
    val options = info?.imeOptions ?: 0
    val kind = Typing.field(info?.inputType ?: 0, options).kind
    // Nothing that is said aloud should become a password.
    password = kind == "password" || kind == "pin"
    // A word that was being typed isn't replaced.
    currentInputConnection?.finishComposingText()
    look()
    if (begun && !gone) return
    // It is still here if there was no keyboard to change back to. Nobody tapped
    // a microphone then.
    val asked = !begun
    begun = true
    gone = false
    typed = false
    setOnScreen(true)
    session.open(
      password,
      secret = options and EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING != 0,
      wanted = true,
      // Only the system changes to an input method, for a keyboard or for someone
      // who chose it.
      trusted = asked,
    )
  }

  override fun onUpdateSelection(
    oldStart: Int, oldEnd: Int, newStart: Int, newEnd: Int, from: Int, to: Int,
  ) {
    super.onUpdateSelection(oldStart, oldEnd, newStart, newEnd, from, to)
    look()
  }

  private fun look() {
    val connection = currentInputConnection ?: return
    asker.post { before = connection.getTextBeforeCursor(1, 0)?.lastOrNull() }
  }

  /** Nobody speaks into a field that isn't there. What was said still counts. */
  override fun onWindowHidden() {
    super.onWindowHidden()
    setOnScreen(false)
    if (!begun) return
    session.close()
    changeBack()
  }

  override fun onDestroy() {
    gone = true
    main.removeCallbacksAndMessages(null)
    asking.quitSafely()
    session.forget()
    setOnScreen(false)
    super.onDestroy()
  }

  // As in the keyboard: also with a physical one attached.
  override fun onEvaluateInputViewShown(): Boolean {
    super.onEvaluateInputViewShown()
    return true
  }

  override fun onEvaluateFullscreenMode() = false

  override fun type(text: String): Boolean {
    if (!onScreen || password) return false
    val connection = currentInputConnection ?: return false
    typed = connection.commitText(Words.spaced(text, before), 1)
    return typed
  }

  override fun back(result: Int) {
    val connection = currentInputConnection
    if (!typed || connection == null) return changeBack()
    // An app that hasn't taken the text yet would ignore it once another
    // keyboard is there. Its answer comes after the text.
    asker.post {
      connection.getTextBeforeCursor(1, 0)
      main.post(leave)
    }
    main.postDelayed(leave, 1000)
  }

  override fun openApp() {
    startActivity(
      Intent(this, MainActivity::class.java)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        .putExtra(MainActivity.EXTRA_VOICE, true),
    )
  }

  /** To the keyboard that someone came from. */
  @Suppress("DEPRECATION")
  private fun changeBack() {
    main.removeCallbacks(leave)
    if (gone) return
    gone = true
    val changed = if (Build.VERSION.SDK_INT >= 28) {
      switchToPreviousInputMethod() || switchToNextInputMethod(false)
    } else {
      val methods = getSystemService(InputMethodManager::class.java)
      val token = window.window?.attributes?.token
      methods.switchToLastInputMethod(token) || methods.switchToNextInputMethod(token, false)
    }
    if (!changed) getSystemService(InputMethodManager::class.java).showInputMethodPicker()
  }

  private fun setOnScreen(shown: Boolean) {
    if (onScreen == shown) return
    onScreen = shown
    YapprKeyboardService.onScreenChanged?.invoke()
  }

  companion object {
    /** The bubble stays away while it is. */
    @Volatile var onScreen = false
      private set
  }
}
