package io.github.johannso.yappr

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PersistableBundle
import android.provider.Settings
import android.widget.Toast
import org.json.JSONObject

/**
 * The way into Rust, where everything is decided (`src-tauri/src/android.rs`,
 * `crates/yappr-phone`). The app, the keyboard, the bubble and the tile share it.
 *
 * Everything here belongs to the main thread, except [audio] and what a
 * [SharedFile] needs.
 */
object Phone {
  /** Where someone speaks. The numbers are the same in `android.rs`. */
  enum class Place(val key: String) {
    APP("app"),
    KEYBOARD("keyboard"),
    BUBBLE("bubble"),
    TILE("tile"),
    VOICE_METHOD("voice-method"),
    VOICE_REQUEST("voice-request"),
  }

  /** What a tap on the tile does, in the order of `tile.rs`. */
  enum class Tap { NOTHING, STOP, UNLOCK, BUSY, APP, START }

  interface Listener {
    /** The connection or a setting changed: see [link]. */
    fun onLink() {}
    /** Puts a dictation's text at the cursor. False if it certainly isn't there. */
    fun type(id: Long, text: String): Boolean
    fun onEvent(event: JSONObject)
  }

  /** Something is being recorded already. */
  const val BUSY = -1L

  private val main = Handler(Looper.getMainLooper())
  private val listeners = mutableMapOf<Place, Listener>()
  private var started = false
  private lateinit var app: Context

  /**
   * How it stands with the computer that transcribes: `connecting`,
   * `connected`, `off` and so on, or `unpaired` without any. While the chosen
   * one is off, that is another one if there is one.
   */
  var link = "connecting"
    private set
  var computer: String? = null
    private set
  /** The keyboard's settings as Rust wrote them, only to see when they change. */
  var keyboard = ""
    private set

  init {
    System.loadLibrary("yappr_mobile_lib")
  }

  /** Has to come before anything else. Only the first time does something. */
  fun open(context: Context) {
    if (started) return
    app = context.applicationContext
    val dir = app.dataDir.resolve("yappr").absolutePath
    if (!nativeOpen(dir, name())) return
    started = true
    Typing.speak(app)
    nativeSnapshot()?.let { remember(JSONObject(it)) }
    Thread({
      while (true) {
        val event = JSONObject(nativeNextEvent() ?: break)
        main.post { dispatch(event) }
      }
    }, "yappr-events").apply { isDaemon = true }.start()
  }

  /** `files/speech.pcm`, 16 kHz with 16 bits, see `mobile/README.md`. */
  fun pretendedSpeech() = if (started) app.filesDir.resolve("speech.pcm") else null

  /** What its owner calls this phone. */
  private fun name(): String {
    val given = try {
      Settings.Global.getString(app.contentResolver, Settings.Global.DEVICE_NAME)
    } catch (_: SecurityException) {
      null
    }
    return given?.takeIf { it.isNotBlank() } ?: Build.MODEL ?: "phone"
  }

  fun listen(place: Place, listener: Listener?) {
    if (listener == null) listeners.remove(place) else listeners[place] = listener
  }

  /** Unless someone else is listening there by now. */
  fun forget(place: Place, listener: Listener) {
    if (listeners[place] === listener) listeners.remove(place)
  }

  private fun remember(snapshot: JSONObject) {
    val computers = snapshot.optJSONArray("computers")
    val transcriber = (0 until (computers?.length() ?: 0))
      .mapNotNull { computers?.optJSONObject(it) }
      .find { it.optString("id") == snapshot.optString("transcriber") }
    link = transcriber?.optString("link") ?: "unpaired"
    computer = transcriber?.optString("name")
    keyboard = snapshot.optJSONObject("settings")?.optString("keyboard") ?: ""
  }

  private fun dispatch(event: JSONObject) {
    val type = event.optString("type")
    if (type == "link") {
      remember(event)
      listeners.values.toList().forEach { it.onLink() }
      return
    }
    val place = Place.entries.find { it.key == event.optString("place") } ?: return
    val listener = listeners[place]
    if (type == "text") {
      val text = event.optString("text")
      val typed = listener?.type(event.optLong("id"), text) == true
      if (!typed) copy(text)
      nativeTyped(event.optLong("id"))
      event.put("copied", !typed)
    } else if (type == "there" && !event.isNull("text")) {
      copy(event.optString("text"))
      event.put("copied", true)
    }
    if (listener != null) {
      listener.onEvent(event)
    } else if (event.optBoolean("copied")) {
      // Whoever recorded it is gone. Without this nobody would know.
      Toast.makeText(app, R.string.copied, Toast.LENGTH_LONG).show()
    }
  }

  fun copy(text: String) {
    val clip = ClipData.newPlainText(app.getString(R.string.app_name), text)
    // Android shows what is copied, and this may be private.
    clip.description.extras = PersistableBundle().apply {
      putBoolean(
        if (Build.VERSION.SDK_INT >= 33) ClipDescription.EXTRA_IS_SENSITIVE
        else "android.content.extra.IS_SENSITIVE",
        true,
      )
    }
    app.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
  }

  /** Someone is on the screen and may want to speak. */
  fun enter(place: Place) = nativeEnter(place.ordinal)
  fun leave(place: Place) = nativeLeave(place.ordinal)
  fun reconnect() = nativeReconnect()

  /** The recording's number, 0 if there can't be one, or [BUSY]. */
  fun start(place: Place, toComputer: Boolean, private: Boolean) =
    nativeStart(place.ordinal, toComputer, private)
  /** What a tap on the tile has to do now. */
  fun tap(locked: Boolean, microphone: Boolean, notifications: Boolean) =
    Tap.entries[nativeTap(locked, microphone, notifications)]
  /** 16 kHz, one channel, 16 bits. From the microphone's thread. */
  fun audio(id: Long, pcm: ByteArray) = nativeAudio(id, pcm)
  fun stop(id: Long) = nativeStop(id)
  fun cancel(id: Long) = nativeCancel(id)

  /** Another app shares a recording. Its number, or 0 if there can't be one. */
  fun share() = nativeShare()
  /** How long the file says it is. False if the rest isn't needed. */
  fun sharedLength(id: Long, microseconds: Long) = nativeSharedLength(id, microseconds)
  /** False if the rest isn't needed. The encoding is one of `AudioFormat`. */
  fun sharedSound(id: Long, rate: Int, channels: Int, encoding: Int, pcm: ByteArray) =
    nativeSharedSound(id, rate, channels, encoding, pcm)
  /** That was all of it, or all that could be read. Takes a while. */
  fun shared(id: Long, whole: Boolean) = nativeShared(id, whole)

  fun levels() = nativeLevels()
  /** From 0 to 1. */
  fun loudness() = nativeLoudness()
  fun dots(scene: Int, frame: Float, part: Float, colours: FloatArray): FloatArray? =
    nativeDots(scene, frame, part, colours)
  fun smallDots(state: Int, frame: Float, part: Float): FloatArray? =
    nativeSmallDots(state, frame, part)

  @JvmStatic private external fun nativeOpen(dir: String, name: String): Boolean
  @JvmStatic private external fun nativeNextEvent(): String?
  @JvmStatic private external fun nativeSnapshot(): String?
  @JvmStatic private external fun nativeEnter(place: Int)
  @JvmStatic private external fun nativeLeave(place: Int)
  @JvmStatic private external fun nativeReconnect()
  @JvmStatic private external fun nativeStart(place: Int, toComputer: Boolean, private: Boolean): Long
  @JvmStatic private external fun nativeTap(
    locked: Boolean, microphone: Boolean, notifications: Boolean,
  ): Int
  @JvmStatic private external fun nativeAudio(id: Long, pcm: ByteArray)
  @JvmStatic private external fun nativeStop(id: Long)
  @JvmStatic private external fun nativeCancel(id: Long)
  @JvmStatic private external fun nativeTyped(id: Long)
  @JvmStatic private external fun nativeShare(): Long
  @JvmStatic private external fun nativeSharedLength(id: Long, microseconds: Long): Boolean
  @JvmStatic private external fun nativeSharedSound(
    id: Long, rate: Int, channels: Int, encoding: Int, pcm: ByteArray,
  ): Boolean
  @JvmStatic private external fun nativeShared(id: Long, whole: Boolean)
  @JvmStatic private external fun nativeLevels(): Long
  @JvmStatic private external fun nativeLoudness(): Float
  @JvmStatic private external fun nativeDots(
    scene: Int, frame: Float, part: Float, colours: FloatArray,
  ): FloatArray?
  @JvmStatic private external fun nativeSmallDots(state: Int, frame: Float, part: Float): FloatArray?
}
