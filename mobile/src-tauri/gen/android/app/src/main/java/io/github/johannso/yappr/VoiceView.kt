package io.github.johannso.yappr

import android.annotation.SuppressLint
import android.content.Context
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.RippleDrawable
import android.text.TextUtils
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import android.widget.ImageButton
import android.widget.LinearLayout
import android.widget.TextView
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import kotlin.math.roundToInt

/**
 * The panel while Yappr listens for another keyboard or app. It names the
 * [receiver] of the text, unless it goes into the field right above.
 */
@SuppressLint("ViewConstructor")
class VoiceView(
  context: Context,
  private val look: Theme,
  receiver: String?,
  private val on: Listener,
) : LinearLayout(context) {
  interface Listener {
    fun onTalk()
    fun onCancel()
  }

  private val line = TextView(context).apply {
    textSize = 15f
    typeface = Fonts.text(context)
    setTextColor(look.ink2)
    gravity = Gravity.CENTER
    minLines = 2
    maxLines = 2
    ellipsize = TextUtils.TruncateAt.END
    accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
  }
  private val dots = DotsView(context, look)
  private val cancel = ImageButton(context).apply {
    setImageResource(R.drawable.ic_keyboard_close)
    imageTintList = ColorStateList.valueOf(look.ink2)
    background = pressed(null)
    contentDescription = context.getString(R.string.keyboard_cancel)
    setOnClickListener {
      Feel.tap(it)
      on.onCancel()
    }
  }
  private val talk = ImageButton(context).apply {
    setOnClickListener {
      Feel.tap(it)
      on.onTalk()
    }
  }

  private fun dp(value: Int) = (value * resources.displayMetrics.density).roundToInt()

  private fun round(color: Int) = GradientDrawable().apply {
    cornerRadius = dp(28).toFloat()
    setColor(color)
  }

  private fun pressed(under: GradientDrawable?) = RippleDrawable(
    ColorStateList.valueOf(look.selected), under, round(look.ink),
  )

  init {
    orientation = VERTICAL
    setBackgroundColor(look.panel)
    // Nobody may lay something over this and let someone tap it unseen.
    filterTouchesWhenObscured = true
    if (receiver != null) {
      val title = TextView(context).apply {
        text = context.getString(R.string.voice_for, receiver)
        textSize = 17f
        typeface = Fonts.display(context)
        setTextColor(look.ink)
        gravity = Gravity.CENTER
        maxLines = 1
        ellipsize = TextUtils.TruncateAt.END
      }
      addView(title, LayoutParams(-1, -2).apply { setMargins(dp(20), dp(16), dp(20), 0) })
    }
    addView(line, LayoutParams(-1, -2).apply { setMargins(dp(20), dp(8), dp(20), 0) })
    addView(dots, LayoutParams(-1, 0).apply { setMargins(dp(12), dp(6), dp(12), dp(6)) })
    fit(resources.configuration)
    val buttons = FrameLayout(context)
    buttons.addView(cancel, FrameLayout.LayoutParams(dp(56), dp(56), Gravity.START))
    buttons.addView(talk, FrameLayout.LayoutParams(dp(120), dp(56), Gravity.CENTER_HORIZONTAL))
    addView(buttons, LayoutParams(-1, dp(56)).apply { setMargins(dp(12), 0, dp(12), dp(12)) })
    // Room for Android's own buttons and the camera where the panel is behind them.
    ViewCompat.setOnApplyWindowInsetsListener(this) { view, insets ->
      val room = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
      )
      view.setPadding(room.left, 0, room.right, room.bottom)
      insets
    }
  }

  /** A phone on its side has little room, and the text field needs some of it. */
  private fun fit(configuration: Configuration) {
    val low = configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
    dots.layoutParams.height = dp(if (low) 36 else 78)
    dots.requestLayout()
  }

  override fun onConfigurationChanged(configuration: Configuration) {
    super.onConfigurationChanged(configuration)
    fit(configuration)
  }

  /** Draws how things are. */
  fun show(
    phase: Dictation.Phase, text: String, setup: Boolean, failed: Boolean, canTalk: Boolean,
  ) {
    val recording = phase == Dictation.Phase.RECORDING
    if (line.text.toString() != text) line.text = text
    dots.scene = when {
      recording -> DotsView.Scene.VOICE
      phase == Dictation.Phase.WRITING -> DotsView.Scene.WRITING
      failed -> DotsView.Scene.FAILED
      else -> DotsView.Scene.IDLE
    }
    talk.setImageResource(
      when {
        recording -> R.drawable.ic_keyboard_check
        setup -> R.drawable.ic_keyboard_settings
        else -> R.drawable.ic_keyboard_mic
      },
    )
    talk.contentDescription = context.getString(
      when {
        recording -> R.string.keyboard_done
        setup -> R.string.voice_open
        else -> R.string.keyboard_speak
      },
    )
    talk.background = pressed(round(if (recording) look.live else look.ink))
    talk.imageTintList = ColorStateList.valueOf(look.panel)
    talk.alpha = if (canTalk) 1f else 0.4f
    keepScreenOn = phase != Dictation.Phase.IDLE
  }
}
