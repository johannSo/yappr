package io.github.johannso.yappr

import android.content.ContentResolver
import android.content.Context
import android.content.res.AssetFileDescriptor
import android.media.AudioFormat
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import java.io.File
import java.io.FileOutputStream
import java.io.IOException

/**
 * A recording that another app shares. Android decodes it, whatever it can.
 * What the sound has to be like and what becomes of it is decided in Rust.
 */
class SharedFile(private val context: Context, private val uri: Uri?) {
  /** From the main thread, so that the screens know of it at once. */
  fun read() {
    val id = Phone.share()
    if (id == 0L) return
    Thread({
      val whole = try {
        decode(id)
      } catch (_: IOException) {
        false
      } catch (_: RuntimeException) {
        // A decoder that can't go on, or whatever the other app came up with.
        false
      }
      Phone.shared(id, whole)
    }, "yappr-shared").start()
  }

  /** False if there is no sound in it, or if something in it is broken. */
  private fun decode(id: Long): Boolean {
    val extractor = MediaExtractor()
    var decoder: MediaCodec? = null
    try {
      open().use(extractor::setDataSource)
      val formats = (0 until extractor.trackCount).map(extractor::getTrackFormat)
      val track = formats.indexOfFirst { kind(it).startsWith("audio/") }
      if (track < 0) return false
      val format = formats[track]
      if (format.containsKey(MediaFormat.KEY_DURATION) &&
        !Phone.sharedLength(id, format.getLong(MediaFormat.KEY_DURATION))
      ) return false
      extractor.selectTrack(track)
      decoder = MediaCodec.createDecoderByType(kind(format))
      decoder.configure(format, null, null, 0)
      decoder.start()
      return pump(id, extractor, decoder)
    } finally {
      decoder?.release()
      extractor.release()
    }
  }

  private fun kind(format: MediaFormat) = format.getString(MediaFormat.KEY_MIME) ?: ""

  private fun pump(id: Long, extractor: MediaExtractor, decoder: MediaCodec): Boolean {
    val piece = MediaCodec.BufferInfo()
    var format: MediaFormat? = null
    var allIn = false
    var moved = SystemClock.elapsedRealtime()
    while (SystemClock.elapsedRealtime() - moved < STUCK_MS) {
      val room = if (allIn) -1 else decoder.dequeueInputBuffer(0)
      if (room >= 0) {
        val size = extractor.readSampleData(decoder.getInputBuffer(room)!!, 0)
        allIn = size < 0
        if (allIn) {
          decoder.queueInputBuffer(room, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
        } else {
          decoder.queueInputBuffer(room, 0, size, extractor.sampleTime, 0)
          extractor.advance()
        }
        moved = SystemClock.elapsedRealtime()
      }

      // While there is room, the decoder gets more to do instead of waiting for it.
      val out = decoder.dequeueOutputBuffer(piece, if (room >= 0) 0 else WAIT_US)
      if (out == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED) format = null
      if (out < 0) continue
      val sound = format ?: decoder.getOutputFormat(out).also { format = it }
      val pcm = ByteArray(piece.size)
      decoder.getOutputBuffer(out)!!.apply { position(piece.offset) }.get(pcm)
      decoder.releaseOutputBuffer(out, false)
      if (pcm.isNotEmpty() && !hand(id, sound, pcm)) return false
      if (piece.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) return true
      moved = SystemClock.elapsedRealtime()
    }
    return false
  }

  private fun hand(id: Long, sound: MediaFormat, pcm: ByteArray): Boolean {
    // Without a word about it, it's 16 bits.
    val encoding = if (sound.containsKey(MediaFormat.KEY_PCM_ENCODING)) {
      sound.getInteger(MediaFormat.KEY_PCM_ENCODING)
    } else {
      AudioFormat.ENCODING_PCM_16BIT
    }
    return Phone.sharedSound(
      id,
      sound.getInteger(MediaFormat.KEY_SAMPLE_RATE),
      sound.getInteger(MediaFormat.KEY_CHANNEL_COUNT),
      encoding,
      pcm,
    )
  }

  private fun open(): AssetFileDescriptor {
    // Only what another app hands out. A path could name a file of Yappr's own.
    if (uri?.scheme != ContentResolver.SCHEME_CONTENT) throw IOException("not from an app")
    val file = context.contentResolver.openAssetFileDescriptor(uri, "r")
      ?: throw IOException("nothing there")
    return if (canSeek(file)) file else file.use(::copy)
  }

  /** Some apps don't give a file but only a stream of it. */
  private fun canSeek(file: AssetFileDescriptor) = try {
    Os.lseek(file.fileDescriptor, 0, OsConstants.SEEK_CUR)
    true
  } catch (_: ErrnoException) {
    false
  }

  /** Android jumps back and forth while it decodes, so it needs all of it. */
  private fun copy(stream: AssetFileDescriptor): AssetFileDescriptor {
    val copy = File.createTempFile("shared", null, context.cacheDir)
    val open = ParcelFileDescriptor.open(copy, ParcelFileDescriptor.MODE_READ_WRITE)
    // It goes away with the last one who has it open, whatever happens.
    copy.delete()
    try {
      stream.createInputStream().use { it.copyTo(FileOutputStream(open.fileDescriptor)) }
    } catch (e: IOException) {
      open.close()
      throw e
    }
    return AssetFileDescriptor(open, 0, AssetFileDescriptor.UNKNOWN_LENGTH)
  }

  private companion object {
    const val WAIT_US = 10_000L
    /** A decoder that does nothing for this long never will. */
    const val STUCK_MS = 10_000L
  }
}
