package io.github.johannso.yappr

import android.Manifest
import android.annotation.SuppressLint
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.widget.Toast

/**
 * The tile in Quick Settings. Tap it to speak a note and again when it's said.
 * What a tap does is decided in Rust (`crates/yappr-phone/src/tile.rs`), and
 * [NoteService] records.
 */
class YapprTileService : TileService() {
  override fun onTileAdded() = remember(true)

  override fun onTileRemoved() = remember(false)

  private fun remember(added: Boolean) =
    getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE).edit().putBoolean(ADDED, added).apply()

  override fun onStartListening() {
    visible = this
    draw()
  }

  override fun onStopListening() {
    if (visible === this) visible = null
    NoteService.panelClosed()
  }

  override fun onDestroy() {
    if (visible === this) visible = null
    super.onDestroy()
  }

  /**
   * Never unavailable: a tap is how someone finds out what is missing. Rust
   * isn't asked, because this happens whenever someone opens Quick Settings.
   */
  private fun draw() {
    val tile = qsTile ?: return
    val phase = NoteService.phase
    val now = getString(
      when (phase) {
        Dictation.Phase.IDLE -> R.string.tile_idle
        Dictation.Phase.RECORDING -> R.string.tile_recording
        Dictation.Phase.WRITING -> R.string.tile_writing
      },
    )
    tile.state =
      if (phase == Dictation.Phase.RECORDING) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
    tile.label = getString(R.string.tile_name)
    if (Build.VERSION.SDK_INT >= 29) {
      tile.subtitle = now
    } else if (phase != Dictation.Phase.IDLE) {
      tile.label = now
    }
    tile.updateTile()
  }

  override fun onClick() = tap(isLocked)

  private fun tap(locked: Boolean) {
    Phone.open(this)
    val microphone =
      checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
    when (Phone.tap(locked, microphone, NoteService.canBeSeen(this))) {
      Phone.Tap.NOTHING -> {}
      Phone.Tap.STOP -> NoteService.stop()
      Phone.Tap.UNLOCK -> unlockAndRun { tap(locked = false) }
      Phone.Tap.BUSY -> Toast.makeText(this, R.string.already_listening, Toast.LENGTH_LONG).show()
      Phone.Tap.APP ->
        open(Intent(this, MainActivity::class.java).putExtra(MainActivity.EXTRA_TILE, true))
      Phone.Tap.START -> open(Intent(this, NoteActivity::class.java))
    }
  }

  @SuppressLint("StartActivityAndCollapseDeprecated")
  private fun open(intent: Intent) {
    intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    if (Build.VERSION.SDK_INT >= 34) {
      startActivityAndCollapse(
        PendingIntent.getActivity(
          this, 0, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        ),
      )
    } else {
      @Suppress("DEPRECATION") startActivityAndCollapse(intent)
    }
  }

  companion object {
    private const val PREFERENCES = "tile"
    private const val ADDED = "added"

    /** The one someone is looking at. */
    private var visible: YapprTileService? = null

    /** Something about the note changed. */
    fun redraw() {
      visible?.draw()
    }

    /** Android only says when it's added or removed. */
    fun added(context: Context) =
      context.getSharedPreferences(PREFERENCES, Context.MODE_PRIVATE).getBoolean(ADDED, false)
  }
}
