package io.github.johannso.yappr

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.SystemClock
import org.json.JSONObject

/**
 * One dictation at a time, from pressing the button to the text. The app, the
 * keyboard, the bubble, the tile's notes and the voice input for others each have
 * one and only show what it says.
 */
class Dictation(
  private val context: Context,
  private val place: Phone.Place,
  /** Something to draw changed. */
  private val changed: () -> Unit,
  /** A line to show for a moment. */
  private val say: (String) -> Unit,
  /** Puts text at the cursor of this phone. False if that didn't work. */
  private val type: (String) -> Boolean,
) : Phone.Listener {
  enum class Phase { IDLE, RECORDING, WRITING }

  /** Says that this one is in the history, with the problem if it has no text. */
  var sayKept: (Long, String?) -> Unit = { _, problem ->
    say(problem?.let { context.getString(R.string.kept, it) } ?: context.getString(R.string.saved))
  }

  /**
   * For someone who asked for this dictation alone, and wants to know how it
   * ended. They never get the text of an earlier one.
   */
  var ended: ((JSONObject) -> Unit)? = null

  var phase = Phase.IDLE
    private set
  private var id = 0L
  private var recorder: Recorder? = null
  private var stoppedAt = -DOUBLE_TAP_MS

  fun open() {
    Phone.open(context)
    Phone.listen(place, this)
    Phone.enter(place)
  }

  /** What is being said until now still becomes text, on the clipboard. */
  fun close() {
    stop()
    Phone.leave(place)
  }

  /** Whoever had this one is gone. */
  fun forget() = Phone.forget(place, this)

  fun microphoneAllowed() =
    context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) ==
      PackageManager.PERMISSION_GRANTED

  /** Whether only the app can help: to pair, or to allow the microphone. */
  fun needsApp() =
    !microphoneAllowed() || Phone.link in listOf("unpaired", "not-paired", "wrong-computer")

  /**
   * Whether a finger that came down at this time, on the clock of touches, only
   * tapped twice to stop. If the text is faster than the second tap, that one
   * would begin a recording nobody knows about.
   */
  fun justStopped(at: Long = SystemClock.uptimeMillis()) = at - stoppedAt < DOUBLE_TAP_MS

  /** Also without a connection. The recording waits in the history then. */
  fun start(toComputer: Boolean = false, private: Boolean = false): Boolean {
    if (phase == Phase.RECORDING) return false
    val id = Phone.start(place, toComputer, private)
    if (id <= 0L) {
      val why = if (id == Phone.BUSY) R.string.already_listening else R.string.cant_record
      say(context.getString(why))
      return false
    }
    val recorder = Recorder(id)
    if (!recorder.start()) {
      Phone.cancel(id)
      say(context.getString(R.string.no_microphone))
      return false
    }
    this.id = id
    this.recorder = recorder
    phase = Phase.RECORDING
    changed()
    return true
  }

  fun stop() {
    if (phase != Phase.RECORDING) return
    recorder?.stop(send = true)
    recorder = null
    stoppedAt = SystemClock.uptimeMillis()
    phase = Phase.WRITING
    changed()
  }

  /**
   * Throws the recording away, or stops waiting for its text. Only for
   * something nobody does by accident: never for a tap where stop just was.
   */
  fun cancel() {
    if (phase == Phase.IDLE) return
    recorder?.stop(send = false)
    recorder = null
    Phone.cancel(id)
    phase = Phase.IDLE
    changed()
  }

  override fun onLink() = changed()

  override fun type(id: Long, text: String) =
    (ended == null || id == this.id) && type.invoke(text)

  override fun onEvent(event: JSONObject) {
    // Late news about an earlier one still says where its text is.
    val current = event.optLong("id") == id
    when (event.optString("type")) {
      "stopped" -> if (current && phase == Phase.RECORDING) {
        recorder?.stop(send = false)
        recorder = null
        stoppedAt = SystemClock.uptimeMillis()
        phase = Phase.WRITING
        say(context.getString(R.string.long_enough))
      }
      "text" -> {
        if (current) phase = Phase.IDLE
        if (event.optBoolean("copied")) say(context.getString(R.string.copied))
      }
      "there" -> {
        if (current) phase = Phase.IDLE
        val name = event.optString("computer")
        say(
          when (event.optString("how")) {
            "typed" -> context.getString(R.string.there_typed, name)
            "copied-there" -> context.getString(R.string.there_copied, name)
            "not-allowed" -> context.getString(R.string.there_not_allowed, name)
            "locked" -> context.getString(R.string.there_locked, name)
            "unknown" -> context.getString(R.string.there_unknown, name)
            else -> context.getString(R.string.there_failed, name)
          },
        )
      }
      "nothing" -> {
        if (current) phase = Phase.IDLE
        if (!event.optBoolean("short")) say(context.getString(R.string.nothing_heard))
      }
      "failed" -> {
        if (current) phase = Phase.IDLE
        val problem = event.optString("problem").replaceFirstChar { it.uppercase() }
        sayKept(event.optLong("id"), problem)
      }
      "saved" -> {
        if (current) phase = Phase.IDLE
        sayKept(event.optLong("id"), null)
      }
      else -> return
    }
    changed()
    if (current && phase == Phase.IDLE) ended?.invoke(event)
  }

  private companion object {
    /** Longer than Android's own, which slow fingers miss. */
    const val DOUBLE_TAP_MS = 500L
  }
}
