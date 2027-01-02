package io.github.johannso.yappr

import android.Manifest
import android.app.StatusBarManager
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.drawable.Icon
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.provider.Settings
import android.service.quicksettings.TileService
import android.view.HapticFeedbackConstants
import android.view.View
import android.view.WindowManager
import android.view.inputmethod.InputMethodManager
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge
import androidx.core.content.IntentCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.json.JSONObject

class MainActivity : TauriActivity() {
  /** Set when the keyboard sent the user here to finish setting it up. */
  @Volatile private var setupRequested = false
  @Volatile private var keyboardRequested = false
  @Volatile private var tileRequested = false
  /** An entry's number, or [LIST] for all of them. */
  @Volatile private var historyRequested = NONE
  @Volatile private var voiceRequested = false
  private var permissionAskedAt = 0L
  private lateinit var dictation: Dictation
  private var page: WebView? = null
  @Volatile private var bottom = 0

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    // Before the screens, so that they find everything ready.
    Phone.open(this)
    dictation = Dictation(this, Phone.Place.APP, ::render, ::say) { text ->
      // There is no cursor here.
      Phone.copy(text)
      true
    }
    super.onCreate(savedInstanceState)
    intent?.let(::remember)
    // Android gives the same intent again to an app it had ended, or that is
    // opened from the list of recent ones.
    val old = savedInstanceState != null ||
      (intent?.flags ?: 0) and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
    if (!old) intent?.let(::receive)

    // Edge to edge, Android no longer resizes the window for the keyboard;
    // it slides the whole page up instead, status bar and all. Make room for
    // the keyboard here so the page keeps its place and only gets shorter.
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val keyboard = insets.getInsets(WindowInsetsCompat.Type.ime())
      view.setPadding(0, 0, 0, keyboard.bottom)
      val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars()).bottom
      // With the keyboard up, that already makes the room.
      bottom = if (keyboard.bottom > 0) 0 else (bars / resources.displayMetrics.density).toInt()
      tell("bottom", bottom)
      insets
    }

    requestLocalNetworkAccess()
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    remember(intent)
    receive(intent)
    // If they are on the screen already, nothing else tells them.
    tell("asked", true)
  }

  /** Another app shares something with Yappr. The screens show what becomes of it. */
  private fun receive(intent: Intent) {
    if (intent.action != Intent.ACTION_SEND) return
    val file = IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
    SharedFile(applicationContext, file).read()
  }

  /** What the keyboard, the bubble or the tile sent someone here for. */
  private fun remember(intent: Intent) {
    if (intent.getBooleanExtra(EXTRA_SETUP, false)) setupRequested = true
    if (intent.getBooleanExtra(EXTRA_KEYBOARD, false)) keyboardRequested = true
    if (intent.getBooleanExtra(EXTRA_TILE, false)) tileRequested = true
    // Whoever holds the tile looks for the notes.
    if (intent.action == TileService.ACTION_QS_TILE_PREFERENCES) historyRequested = LIST
    if (intent.hasExtra(EXTRA_ENTRY)) historyRequested = intent.getLongExtra(EXTRA_ENTRY, LIST)
    if (intent.getBooleanExtra(EXTRA_VOICE, false)) voiceRequested = true
  }

  override fun onWebViewCreate(webView: WebView) {
    // The page only ever loads the app's own bundled files.
    webView.addJavascriptInterface(SetupBridge(), "YapprSetup")
    webView.addJavascriptInterface(DictationBridge(), "YapprDictation")
    page = webView
  }

  override fun onStart() {
    super.onStart()
    dictation.open()
    NoteService.forgetResult(this)
  }

  /** Nobody speaks to an app that isn't there. What was said still counts. */
  override fun onStop() {
    dictation.close()
    super.onStop()
  }

  override fun onDestroy() {
    Phone.listen(Phone.Place.APP, null)
    super.onDestroy()
  }

  private fun tell(name: String, detail: Any) {
    page?.evaluateJavascript(
      "window.dispatchEvent(new CustomEvent('$name', { detail: $detail }))", null,
    )
  }

  private fun render() {
    val phase = dictation.phase
    if (phase == Dictation.Phase.RECORDING) {
      window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    } else {
      window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }
    tell("dictation", JSONObject.quote(phase.name.lowercase()))
  }

  private fun say(message: String) = tell("say", JSONObject.quote(message))

  /** The button on the Dictation page. */
  private inner class DictationBridge {
    @JavascriptInterface
    fun start(toComputer: Boolean) = runOnUiThread {
      if (!dictation.microphoneAllowed()) {
        requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), REQUEST_FROM_SETUP)
        permissionAskedAt = SystemClock.elapsedRealtime()
      } else if (!dictation.justStopped()) {
        dictation.start(toComputer)
      }
    }

    @JavascriptInterface
    fun stop() = runOnUiThread { dictation.stop() }

    @JavascriptInterface
    fun cancel() = runOnUiThread { dictation.cancel() }

    @JavascriptInterface
    fun copy(text: String) = runOnUiThread { Phone.copy(text) }

    @JavascriptInterface
    fun feel() = runOnUiThread {
      page?.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
    }
  }

  // From Android 17 on, an app can't reach anything on the local network
  // until the user allows it: connections just time out, as if the computer
  // were off. Ask up front, since nothing in this app works without it.
  private fun requestLocalNetworkAccess() {
    if (Build.VERSION.SDK_INT < 37) return
    if (checkSelfPermission(LOCAL_NETWORK) != PackageManager.PERMISSION_GRANTED) {
      requestPermissions(arrayOf(LOCAL_NETWORK), REQUEST_AT_LAUNCH)
    }
  }

  private fun granted(permission: String) =
    checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

  override fun onRequestPermissionsResult(
    requestCode: Int,
    permissions: Array<out String>,
    grantResults: IntArray,
  ) {
    super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    if (requestCode != REQUEST_FROM_SETUP) return
    val denied = grantResults.isEmpty() || grantResults[0] != PackageManager.PERMISSION_GRANTED
    // An answer this fast is Android's, not the user's: it has stopped
    // asking. The app's settings page is the only place left to allow it.
    if (denied && SystemClock.elapsedRealtime() - permissionAskedAt < 500) openAppSettings()
  }

  /**
   * Whether Android gets to see the keyboard. No app may turn off a keyboard,
   * not even its own, but it may take it away. Android then goes back to another.
   */
  private var keyboardOffered: Boolean
    get() = packageManager.getComponentEnabledSetting(keyboard) !=
      PackageManager.COMPONENT_ENABLED_STATE_DISABLED
    set(on) = packageManager.setComponentEnabledSetting(
      keyboard,
      if (on) PackageManager.COMPONENT_ENABLED_STATE_DEFAULT
      else PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
      PackageManager.DONT_KILL_APP,
    )

  private val keyboard get() = ComponentName(this, YapprKeyboardService::class.java)

  /** Whether the floating bubble is switched on in the accessibility settings. */
  private fun bubbleEnabled(): Boolean {
    val on = Settings.Secure.getString(
      contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
    ) ?: return false
    val bubble = ComponentName(this, YapprBubbleService::class.java)
    return on.split(':').any { ComponentName.unflattenFromString(it) == bubble }
  }

  private fun openAppSettings() {
    startActivity(
      Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")),
    )
  }

  /**
   * What the keyboard setup screen (`src/setup`) needs
   * from Android. The WebView calls these off the main thread.
   */
  private inner class SetupBridge {
    /** The height of the gesture bar. The page isn't always told. */
    @JavascriptInterface
    fun bottom() = bottom

    /** Where setup stands, as JSON. */
    @JavascriptInterface
    fun status(): String {
      val methods = getSystemService(InputMethodManager::class.java)
      // Yappr Voice is another one of this app.
      val enabled = keyboardOffered && methods.enabledInputMethodList.any { it.component == keyboard }
      val current = Settings.Secure.getString(contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD)
        ?.let(ComponentName::unflattenFromString)
      return JSONObject()
        .put("microphone", granted(Manifest.permission.RECORD_AUDIO))
        // Before Android 17 the local network needs no permission.
        .put("localNetwork", Build.VERSION.SDK_INT < 37 || granted(LOCAL_NETWORK))
        .put("localNetworkNeeded", Build.VERSION.SDK_INT >= 37)
        .put("keyboardEnabled", enabled)
        .put("keyboardSelected", enabled && current == keyboard)
        .put("bubbleEnabled", bubbleEnabled())
        .put("notifications", NoteService.canBeSeen(this@MainActivity))
        .put("tileAdded", YapprTileService.added(this@MainActivity))
        .put("tileOffered", Build.VERSION.SDK_INT >= 33)
        .put("voice", Voice.status(this@MainActivity))
        .toString()
    }

    /** True once after the keyboard sent the user here. */
    @JavascriptInterface
    fun takeSetupRequest(): Boolean {
      val requested = setupRequested
      setupRequested = false
      return requested
    }

    /** The same for the settings of the keyboard. */
    @JavascriptInterface
    fun takeKeyboardRequest(): Boolean {
      val requested = keyboardRequested
      keyboardRequested = false
      return requested
    }

    /** The same for how a note can't be recorded yet. */
    @JavascriptInterface
    fun takeTileRequest(): Boolean {
      val requested = tileRequested
      tileRequested = false
      return requested
    }

    /** The same for the history: an entry's number, 0 for the list, or -1. */
    @JavascriptInterface
    fun takeHistoryRequest(): Long {
      val requested = historyRequested
      historyRequested = NONE
      return requested
    }

    /** The same for the page about other keyboards. */
    @JavascriptInterface
    fun takeVoiceRequest(): Boolean {
      val requested = voiceRequested
      voiceRequested = false
      return requested
    }

    /** Opens the system's list of keyboards, and leaves Yappr's as it is. */
    @JavascriptInterface
    fun openInputMethods() {
      runOnUiThread { startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)) }
    }

    /** Asks for "microphone", "localNetwork" or "notifications". */
    @JavascriptInterface
    fun requestPermission(which: String) {
      val permission = when (which) {
        "microphone" -> Manifest.permission.RECORD_AUDIO
        "notifications" -> NOTIFICATIONS
        else -> LOCAL_NETWORK
      }
      runOnUiThread {
        // Turned off in the settings, or older than the question.
        if (permission == NOTIFICATIONS && (Build.VERSION.SDK_INT < 33 || granted(permission))) {
          startActivity(NoteService.settings(this@MainActivity))
          return@runOnUiThread
        }
        permissionAskedAt = SystemClock.elapsedRealtime()
        requestPermissions(arrayOf(permission), REQUEST_FROM_SETUP)
      }
    }

    /**
     * Turns the "bubble" or the "keyboard" off, or back on, or whether other apps
     * get an answer to their "requests" for a text. False if only
     * Android's settings can do that, which is always so for turning on the
     * bubble. The keyboard comes back in a moment if it was on before.
     */
    @JavascriptInterface
    fun turn(which: String, on: Boolean): Boolean {
      if (which == "bubble") return !on && YapprBubbleService.turnOff()
      if (which == "requests") {
        Voice.answer(this@MainActivity, on)
        return true
      }
      if (keyboardOffered == on) return false
      keyboardOffered = on
      return true
    }

    /** Asks Android to put the tile into Quick Settings. */
    @JavascriptInterface
    fun addTile() {
      if (Build.VERSION.SDK_INT < 33) return
      runOnUiThread {
        getSystemService(StatusBarManager::class.java).requestAddTileService(
          ComponentName(this@MainActivity, YapprTileService::class.java),
          getString(R.string.tile_name),
          Icon.createWithResource(this@MainActivity, R.drawable.ic_keyboard_mic),
          mainExecutor,
        ) {}
      }
    }

    /** Opens the system's list of keyboards, where Yappr's is turned on. */
    @JavascriptInterface
    fun openKeyboardSettings() {
      keyboardOffered = true
      runOnUiThread { startActivity(Intent(Settings.ACTION_INPUT_METHOD_SETTINGS)) }
    }

    /**
     * Opens the system's accessibility settings, where the bubble is turned
     * on, pointing at its entry where the settings app knows how.
     */
    @JavascriptInterface
    fun openBubbleSettings() {
      val bubble = ComponentName(this@MainActivity, YapprBubbleService::class.java).flattenToString()
      val intent = Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)
        .putExtra(":settings:fragment_args_key", bubble)
        .putExtra(":settings:show_fragment_args", Bundle().apply {
          putString(":settings:fragment_args_key", bubble)
        })
      runOnUiThread { startActivity(intent) }
    }

    /**
     * Opens the app's page in the system settings. Android greys out the
     * bubble's switch for an app installed from a file until "Allow
     * restricted settings" is chosen there.
     */
    @JavascriptInterface
    fun openAppSettings() {
      runOnUiThread { this@MainActivity.openAppSettings() }
    }

    /** Shows the system's keyboard chooser. */
    @JavascriptInterface
    fun showKeyboardPicker() {
      runOnUiThread { getSystemService(InputMethodManager::class.java).showInputMethodPicker() }
    }
  }

  companion object {
    const val EXTRA_SETUP = "setup"
    const val EXTRA_KEYBOARD = "keyboard"
    const val EXTRA_TILE = "tile"
    const val EXTRA_ENTRY = "entry"
    private const val NONE = -1L
    private const val LIST = 0L
    private const val NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS"
    const val EXTRA_VOICE = "voice"
    private const val LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"
    private const val REQUEST_AT_LAUNCH = 4701
    private const val REQUEST_FROM_SETUP = 4702
  }
}
