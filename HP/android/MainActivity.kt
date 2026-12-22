package id.web.misterx.slidebarlite

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.provider.OpenableColumns
import androidx.activity.enableEdgeToEdge
import java.io.File
import java.io.IOException

/**
 * Berkas yang dibuka atau dibagikan dari aplikasi lain (WhatsApp, Files, Gmail, …) disalin ke
 * folder "masuk" milik aplikasi. Tampilan (app.js › checkShared) yang menanyakan mau diapakan.
 * Disalin langsung karena izin membaca dari aplikasi asal hanya berlaku sebentar.
 */
class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // layar diputar atau aplikasi dipulihkan: niat yang sama jangan diproses dua kali
    if (savedInstanceState == null) receive(intent)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    receive(intent)
  }

  private fun receive(i: Intent?) {
    if (i == null || (i.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) return
    val uris = uris(i)
      // hanya content:// dari aplikasi LAIN; alamat file:// bisa menunjuk data pribadi aplikasi ini
      .filter { it.scheme == "content" && it.authority?.startsWith(packageName) != true }
      .distinct()
      .take(MAX_FILES)
    if (uris.isEmpty()) return
    Thread { uris.forEachIndexed { n, u -> copy(u, n) } }.start()
  }

  @Suppress("DEPRECATION")
  private fun uris(i: Intent): List<Uri> = try {
    when (i.action) {
      Intent.ACTION_VIEW -> listOfNotNull(i.data)
      Intent.ACTION_SEND -> listOfNotNull(i.getParcelableExtra<Uri>(Intent.EXTRA_STREAM))
      Intent.ACTION_SEND_MULTIPLE -> i.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)?.filterNotNull() ?: emptyList()
      else -> emptyList()
    }
  } catch (_: RuntimeException) { // isi niat rusak
    emptyList()
  }

  private fun copy(u: Uri, n: Int) {
    val dir = File(applicationInfo.dataDir, "masuk").apply { mkdirs() }
    val name = "${System.currentTimeMillis()}$n~${safeName(u)}"
    val part = File(dir, "$name.part")
    try {
      val input = contentResolver.openInputStream(u) ?: return
      input.use { src ->
        part.outputStream().use { out ->
          val buf = ByteArray(64 * 1024)
          var total = 0L
          while (true) {
            val r = src.read(buf)
            if (r < 0) break
            total += r
            if (total > MAX_BYTES) throw IOException("terlalu besar")
            out.write(buf, 0, r)
          }
        }
      }
      part.renameTo(File(dir, name))
    } catch (_: Exception) { // sumber ditutup, izin dicabut, atau memori penuh
    } finally {
      part.delete()
    }
  }

  private fun safeName(u: Uri): String {
    val shown = try {
      contentResolver.query(u, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
        if (c.moveToFirst()) c.getString(0) else null
      }
    } catch (_: Exception) {
      null
    }
    var s = (shown ?: u.lastPathSegment ?: "berkas").substringAfterLast('/')
      .replace(Regex("[\\\\/:*?\"<>|\\p{Cntrl}]"), "_").trim().trim('.')
    if (!s.contains('.')) s += "." + (EXT[contentResolver.getType(u)] ?: "bin")
    // akhiran tetap utuh bila namanya dipotong
    return if (s.length <= 100) s else s.take(80) + "." + s.substringAfterLast('.').take(10)
  }

  private companion object {
    const val MAX_FILES = 20
    const val MAX_BYTES = 48L * 1024 * 1024
    val EXT = mapOf(
      "application/pdf" to "pdf",
      "image/jpeg" to "jpg",
      "image/png" to "png",
      "text/csv" to "csv",
      "text/plain" to "txt",
      "application/vnd.openxmlformats-officedocument.wordprocessingml.document" to "docx",
      "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" to "xlsx",
      "application/vnd.openxmlformats-officedocument.presentationml.presentation" to "pptx",
      "application/vnd.ms-excel" to "xls",
    )
  }
}
