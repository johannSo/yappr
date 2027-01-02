package io.github.johannso.yappr

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.view.inputmethod.InputMethodInfo
import android.view.inputmethod.InputMethodManager
import android.widget.Toast
import org.json.JSONObject

/**
 * For other keyboards and apps that have a microphone button: how they find
 * Yappr, and what Rust decides about it (`crates/yappr-phone/src/voice.rs`).
 */
object Voice {
  enum class First { LISTEN, WAIT, SETUP, PASSWORD, NOBODY }

  /** How it ended. */
  enum class End(val key: String) {
    TEXT("text"),
    COPIED("copied"),
    NOTHING("nothing"),
    SHORT("short"),
    FAILED("failed"),
    CANCELLED("cancelled"),
    NO_RECORDING("no-recording"),
    SETUP("setup"),
    PASSWORD("password"),
    NOBODY("nobody"),
  }

  /** After how many milliseconds, or null after a tap, and with which result. */
  class Back(val after: Long?, val result: Int)

  fun first(microphone: Boolean, password: Boolean, wanted: Boolean, trusted: Boolean): First {
    val first = nativeFirst(microphone, password, wanted, trusted)?.trim('"')
    return First.entries.find { it.name.lowercase() == first } ?: First.NOBODY
  }

  fun back(end: End): Back {
    val back = nativeBack(end.key)?.let(::JSONObject) ?: return Back(0, 0)
    val after = if (back.isNull("after")) null else back.optLong("after")
    return Back(after, back.optInt("result"))
  }

  // For the page in the app's settings

  private fun method(context: Context) = ComponentName(context, YapprVoiceService::class.java)

  /** Other apps may ask for a text. Off until someone wants it. */
  fun answers(context: Context) =
    context.packageManager.getComponentEnabledSetting(request(context)) ==
      PackageManager.COMPONENT_ENABLED_STATE_ENABLED

  fun answer(context: Context, on: Boolean) = context.packageManager.setComponentEnabledSetting(
    request(context),
    if (on) PackageManager.COMPONENT_ENABLED_STATE_ENABLED
    else PackageManager.COMPONENT_ENABLED_STATE_DEFAULT,
    PackageManager.DONT_KILL_APP,
  )

  private fun request(context: Context) = ComponentName(context, VoiceInputActivity::class.java)

  /** What is set up, and which keyboard someone uses. */
  fun status(context: Context): JSONObject {
    val methods = context.getSystemService(InputMethodManager::class.java).enabledInputMethodList
    val current = Settings.Secure
      .getString(context.contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD)
      ?.let(ComponentName::unflattenFromString)
    val keyboard = methods.find { it.component == current && it.packageName != context.packageName }
    // It takes the place of Yappr if the keyboard finds it first.
    val other = methods.find {
      it.packageName != context.packageName && it !== keyboard && it.speaks()
    }
    fun name(method: InputMethodInfo) = method.loadLabel(context.packageManager).toString()
    return JSONObject()
      .put("method", methods.any { it.component == method(context) })
      .put("requests", answers(context))
      .put("keyboard", keyboard?.let(::name) ?: JSONObject.NULL)
      .put("reaches", keyboard?.let { nativeReaches(it.packageName) }?.trim('"') ?: "unknown")
      .put("other", other?.let(::name) ?: JSONObject.NULL)
  }

  private fun InputMethodInfo.speaks() =
    (0 until subtypeCount).any { getSubtypeAt(it).mode == "voice" }

  @JvmStatic private external fun nativeFirst(
    microphone: Boolean, password: Boolean, wanted: Boolean, trusted: Boolean,
  ): String?
  @JvmStatic private external fun nativeBack(end: String): String?
  @JvmStatic private external fun nativeReaches(name: String): String?
}

/**
 * One dictation for another keyboard or app, from the tap on their microphone
 * until they have the text. It ends by itself, in every case.
 */
class VoiceSession(
  private val context: Context,
  place: Phone.Place,
  private val host: Host,
) : VoiceView.Listener {
  interface Host {
    /** Hands the text over. False if it certainly didn't arrive. */
    fun type(text: String): Boolean
    /** Goes back to whoever asked. Called once, unless [close] came first. */
    fun back(result: Int)
    fun openApp()
  }

  private val main = Handler(Looper.getMainLooper())
  private val dictation = Dictation(context, place, ::render, ::say, ::type).also {
    it.ended = ::onEnd
  }
  /** Nothing should be remembered of this one. */
  private var secret = false
  private var isOpen = false
  /** A line instead of the usual one, for as long as this lasts. */
  private var message: String? = null
  /** How it would end now. */
  private var end = Voice.End.CANCELLED
  private val leave = Runnable {
    val result = Voice.back(end).result
    if (shut()) host.back(result)
  }

  /** The one that is on the screen. */
  var view: VoiceView? = null
    set(value) {
      field = value
      render()
    }

  fun open(password: Boolean, secret: Boolean, wanted: Boolean, trusted: Boolean) {
    isOpen = true
    this.secret = secret
    message = null
    end = Voice.End.CANCELLED
    dictation.open()
    when (Voice.first(dictation.microphoneAllowed(), password, wanted, trusted)) {
      Voice.First.LISTEN -> listen()
      Voice.First.WAIT -> render()
      Voice.First.SETUP -> end(Voice.End.SETUP, context.getString(R.string.voice_setup))
      Voice.First.PASSWORD -> end(Voice.End.PASSWORD, context.getString(R.string.keyboard_password))
      Voice.First.NOBODY -> end(Voice.End.NOBODY, null)
    }
  }

  /**
   * They are gone, or went somewhere else. What was said until now still becomes
   * text, but on the clipboard. The result is null if it was over already.
   */
  fun close(): Int? {
    val end = if (dictation.phase == Dictation.Phase.IDLE) end else Voice.End.CANCELLED
    return if (shut()) Voice.back(end).result else null
  }

  /** False if it was over already. */
  private fun shut(): Boolean {
    if (!isOpen) return false
    isOpen = false
    main.removeCallbacks(leave)
    dictation.close()
    return true
  }

  /** Nothing can reach this one any more. */
  fun forget() {
    close()
    dictation.forget()
  }

  private fun listen() {
    main.removeCallbacks(leave)
    message = null
    end = Voice.End.CANCELLED
    if (!dictation.start(private = secret)) end(Voice.End.NO_RECORDING, message)
  }

  private fun end(how: Voice.End, message: String?) {
    this.message = message
    end = how
    main.removeCallbacks(leave)
    render()
    Voice.back(how).after?.let { main.postDelayed(leave, it) }
  }

  private fun onEnd(event: JSONObject) {
    if (!isOpen) return
    val how = when (event.optString("type")) {
      "text" -> if (event.optBoolean("copied")) Voice.End.COPIED else Voice.End.TEXT
      "nothing" -> if (event.optBoolean("short")) Voice.End.SHORT else Voice.End.NOTHING
      else -> Voice.End.FAILED
    }
    end(how, message)
  }

  private fun type(text: String) = isOpen && host.type(text)

  private fun say(line: String) {
    if (!isOpen) {
      Toast.makeText(context, line, Toast.LENGTH_LONG).show()
      return
    }
    message = line
    render()
  }

  override fun onTalk() {
    when {
      !isOpen || dictation.phase == Dictation.Phase.WRITING -> {}
      end == Voice.End.SETUP -> {
        host.openApp()
        leave.run()
      }
      end == Voice.End.PASSWORD -> {}
      dictation.phase == Dictation.Phase.RECORDING -> dictation.stop()
      // The text may be faster than the second tap of a double tap on stop.
      !dictation.justStopped() && end != Voice.End.TEXT -> listen()
    }
  }

  override fun onCancel() {
    if (!isOpen) return
    if (dictation.phase != Dictation.Phase.IDLE) {
      dictation.cancel()
      end = Voice.End.CANCELLED
    }
    main.removeCallbacks(leave)
    leave.run()
  }

  private fun render() {
    val phase = dictation.phase
    val usual = when {
      phase == Dictation.Phase.WRITING -> context.getString(R.string.voice_writing)
      phase == Dictation.Phase.IDLE -> context.getString(R.string.voice_tap)
      // It may still come back while someone speaks.
      Phone.link == "off" -> context.getString(
        R.string.computer_off, Phone.computer ?: context.getString(R.string.your_computer),
      )
      else -> context.getString(R.string.voice_listening)
    }
    view?.show(
      phase, message ?: usual,
      setup = end == Voice.End.SETUP && phase == Dictation.Phase.IDLE,
      failed = end == Voice.End.FAILED && phase == Dictation.Phase.IDLE,
      canTalk = phase != Dictation.Phase.WRITING && end != Voice.End.PASSWORD,
    )
  }
}
