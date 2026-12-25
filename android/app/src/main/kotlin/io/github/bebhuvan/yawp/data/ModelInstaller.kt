package io.github.bebhuvan.yawp.data

import io.github.bebhuvan.yawp.BuildConfig
import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.core.PinnedAsset
import org.apache.commons.compress.archivers.tar.TarArchiveInputStream
import org.apache.commons.compress.compressors.bzip2.BZip2CompressorInputStream
import java.io.BufferedInputStream
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.FilterInputStream
import java.io.IOException
import java.io.InputStream
import java.io.InterruptedIOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicBoolean
import javax.net.ssl.HttpsURLConnection

enum class InstallPhase {
    DOWNLOADING,
    VERIFYING,
    UNPACKING,
}

interface DownloadTransport {
    fun download(
        url: String,
        destination: File,
        onBytes: (Long) -> Unit,
        cancel: AtomicBoolean,
    )
}

/** Asking again would not help: the server said no, or there is nowhere to write. */
class RefusedException(message: String) : IOException(message)

/**
 * Tells how long a download still takes from how fast it went lately: over the last half to whole
 * minute, as a connection's speed changes. The same as `Pace` in `linux/src/models.rs`.
 */
internal class Pace(now: Double, done: Long) {
    private var older = now to done
    private var newer = older

    /** Seconds left at time [now] with [done] of [total] bytes here, once that can be told. */
    fun left(now: Double, done: Long, total: Long): Double? {
        if (now - newer.first >= WINDOW) {
            older = newer
            newer = now to done
        }
        val passed = now - older.first
        val came = done - older.second
        if (passed < SOONEST || came <= 0L) return null
        return (total - done).coerceAtLeast(0L) * passed / came
    }

    private companion object {
        const val WINDOW = 30.0

        /** Before this the speed is a guess. */
        const val SOONEST = 3.0
    }
}

/** How many tries in a row may bring nothing new, as in `linux/src/models.rs`. */
private const val DOWNLOAD_TRIES = 9
private const val FIRST_DOWNLOAD_TRIES = 5
private const val LONGEST_PAUSE_MS = 60_000L

/**
 * Runs [attempt] with the number of bytes [destination] already holds until it succeeds, so that a
 * dropped connection goes on where it stopped. The checksum still decides whether the file is right.
 * Every failure in a row that brings nothing new doubles the [pause].
 */
internal fun resuming(
    destination: File,
    cancel: AtomicBoolean,
    pause: (Long) -> Unit,
    attempt: (from: Long) -> Unit,
) {
    val before = destination.length()
    var most = before
    var failures = 0
    while (true) {
        try {
            return attempt(if (destination.isFile) destination.length() else 0L)
        } catch (e: IOException) {
            if (e is RefusedException || cancel.get()) throw e
            if (destination.length() > most) {
                most = destination.length()
                failures = 0
            }
            failures += 1
            if (failures >= if (most == before) FIRST_DOWNLOAD_TRIES else DOWNLOAD_TRIES) throw e
            pause((1_000L shl failures).coerceAtMost(LONGEST_PAUSE_MS))
        }
    }
}

/** Whether a server asked for the rest of a file says there is none: all of it is here already. */
internal fun hasItAll(code: Int, from: Long): Boolean = code == 416 && from > 0L

/** Waits, but not for longer than it takes to notice a cancel. */
private fun rest(ms: Long, cancel: AtomicBoolean) {
    var left = ms
    while (left > 0 && !cancel.get()) {
        Thread.sleep(100)
        left -= 100
    }
}

/**
 * HTTPS-only downloader matching `linux/src/models.rs` (DECISIONS.md D23):
 * refuses plaintext HTTP on initial URL or any redirect, validates redirects manually.
 */
object HttpsDownloadTransport : DownloadTransport {
    private const val MAX_REDIRECTS = 5
    private const val CONNECT_TIMEOUT_MS = 30_000
    /** Short, as going on with a new connection costs little and a dead one never recovers. */
    private const val READ_TIMEOUT_MS = 20_000

    override fun download(
        url: String,
        destination: File,
        onBytes: (Long) -> Unit,
        cancel: AtomicBoolean,
    ) = resuming(destination, cancel, { rest(it, cancel) }) { from ->
        attempt(url, destination, from, onBytes, cancel)
    }

    /** One connection, adding to [destination] from byte [from] on if the server agrees to. */
    private fun attempt(
        url: String,
        destination: File,
        from: Long,
        onBytes: (Long) -> Unit,
        cancel: AtomicBoolean,
    ) {
        var currentUrl = url
        var redirects = 0
        while (true) {
            if (cancel.get()) throw InterruptedIOException("cancelled")
            if (!currentUrl.startsWith("https://")) {
                throw IOException("Refusing non-HTTPS URL: $currentUrl")
            }
            val conn = (URL(currentUrl).openConnection() as? HttpsURLConnection)
                ?: throw IOException("Expected HTTPS connection")
            conn.instanceFollowRedirects = false
            conn.connectTimeout = CONNECT_TIMEOUT_MS
            conn.readTimeout = READ_TIMEOUT_MS
            conn.requestMethod = "GET"
            conn.setRequestProperty("User-Agent", "yawp-android/${BuildConfig.VERSION_NAME}")
            if (from > 0L) conn.setRequestProperty("Range", "bytes=$from-")
            try {
                val code = conn.responseCode
                if (code in 300..399) {
                    val location = conn.getHeaderField("Location")
                        ?: throw IOException("Redirect $code without Location header")
                    if (redirects >= MAX_REDIRECTS) {
                        throw IOException("Too many redirects")
                    }
                    val resolved = URL(URL(currentUrl), location).toString()
                    if (!resolved.startsWith("https://")) {
                        throw IOException("Refusing redirect to non-HTTPS URL")
                    }
                    currentUrl = resolved
                    redirects += 1
                    continue
                }
                // The checksum tells whether it is the right file.
                if (hasItAll(code, from)) return
                if (code == 408 || code == 429 || code >= 500) throw IOException("HTTP $code from server")
                if (code !in 200..299) {
                    throw RefusedException("HTTP $code from server")
                }
                // 206 is the rest of the file; anything else is all of it again.
                val resumed = code == HttpURLConnection.HTTP_PARTIAL
                var downloaded = if (resumed) from else 0L
                val buf = ByteArray(65_536)
                BufferedInputStream(conn.inputStream).use { input ->
                    FileOutputStream(destination, resumed).use { output ->
                        while (true) {
                            if (cancel.get()) throw InterruptedIOException("cancelled")
                            val read = input.read(buf)
                            if (read < 0) break
                            try {
                                output.write(buf, 0, read)
                            } catch (e: IOException) {
                                throw RefusedException("Cannot save the download: ${e.message}")
                            }
                            downloaded += read
                            onBytes(downloaded)
                        }
                        output.fd.sync()
                    }
                }
                return
            } finally {
                conn.disconnect()
            }
        }
    }
}

/**
 * SHA-256-verified model installer matching `linux/src/models.rs` (D5, D23, D26).
 */
class ModelInstaller(
    private val modelsDir: File,
    private val transport: DownloadTransport = HttpsDownloadTransport,
) {
    private val installLock = Any()

    /** Where what has arrived of an unfinished download waits for the next try (DECISIONS.md D87). */
    private fun arrivedDir(name: String) = File(modelsDir, "$PARTIAL$name")

    /** How much of [asset] is here already. Each file is kept under its checksum, so only pinned ones count. */
    internal fun arrivedBytes(asset: PinnedAsset): Long =
        asset.files.sumOf { File(arrivedDir(asset.name), it.sha256).length() }

    /** Deletes what an unfinished download of [name] left. Renamed first, so a new one starts afresh. */
    fun discard(name: String) {
        val arrived = arrivedDir(name)
        if (!ModelCatalog.isPinned(name) || !arrived.exists()) return
        val doomed = File(modelsDir, "$name.removing")
        if (doomed.exists()) doomed.deleteRecursively()
        if (!arrived.renameTo(doomed) || !doomed.deleteRecursively()) {
            throw IOException("Cannot delete the unfinished download")
        }
    }

    fun install(
        name: String,
        cancel: AtomicBoolean,
        onPhaseProgress: (phase: InstallPhase, doneBytes: Long, totalBytes: Long) -> Unit = { _, _, _ -> },
    ) {
        synchronized(installLock) {
            if (!modelsDir.exists() && !modelsDir.mkdirs()) {
                throw IOException("Cannot create models directory")
            }
            sweepStaleDirs(modelsDir)

            val primary = ModelCatalog.asset(name)
                ?: throw IOException("Unknown model '$name'")
            val wanted = ArrayList<PinnedAsset>(2)
            wanted.add(primary)
            if (name != ModelCatalog.DETECTOR_NAME &&
                !ModelCatalog.isInstalled(modelsDir, ModelCatalog.DETECTOR_NAME)
            ) {
                val vad = ModelCatalog.asset(ModelCatalog.DETECTOR_NAME)
                    ?: throw IOException("Missing silero-vad manifest entry")
                wanted.add(vad)
            }

            val totalBytes = wanted.sumOf { it.bytes }.coerceAtLeast(1L)
            val requiredSpace = wanted.sumOf { (it.stagingBytes - arrivedBytes(it)).coerceAtLeast(0L) }
            val usableSpace = modelsDir.usableSpace
            if (usableSpace > 0L && usableSpace < requiredSpace) {
                val needMb = (requiredSpace / (1024L * 1024L)).coerceAtLeast(1L)
                val availMb = usableSpace / (1024L * 1024L)
                throw IOException("Not enough storage space ($availMb MB free, needs ~$needMb MB)")
            }
            var doneBytes = 0L
            for ((i, asset) in wanted.withIndex()) {
                // Already here, so it counts from the start, though its turn comes later.
                val later = wanted.drop(i + 1).sumOf { arrivedBytes(it) }
                val staging = File(modelsDir, ".fetch.${asset.name}")
                if (staging.exists()) staging.deleteRecursively()
                if (!staging.mkdirs()) {
                    throw IOException("Cannot create staging directory ${staging.name}")
                }
                val arrived = arrivedDir(asset.name)
                if (!arrived.isDirectory && !arrived.mkdirs()) {
                    throw IOException("Cannot create ${arrived.name}")
                }
                try {
                    installOne(
                        asset = asset,
                        staging = staging,
                        arrived = arrived,
                        onBytes = { assetBytes ->
                            onPhaseProgress(InstallPhase.DOWNLOADING, doneBytes + assetBytes + later, totalBytes)
                        },
                        cancel = cancel,
                        onPhaseProgress = onPhaseProgress,
                    )
                } finally {
                    staging.deleteRecursively()
                }
                arrived.deleteRecursively()
                doneBytes += asset.bytes
            }
            onPhaseProgress(InstallPhase.UNPACKING, totalBytes, totalBytes)
        }
    }

    fun remove(name: String) {
        if (!ModelCatalog.isValidModelName(name)) {
            throw IOException("Invalid model name '$name'")
        }
        val dir = File(modelsDir, name)
        if (!dir.exists()) return
        val doomed = File(modelsDir, "$name.removing")
        if (doomed.exists()) doomed.deleteRecursively()
        if (!dir.renameTo(doomed)) {
            throw IOException("Cannot mark $name for removal")
        }
        if (!doomed.deleteRecursively()) {
            throw IOException("Cannot delete $name")
        }
    }

    internal fun installOne(
        asset: PinnedAsset,
        staging: File,
        arrived: File,
        onBytes: (Long) -> Unit,
        cancel: AtomicBoolean,
        onPhaseProgress: (phase: InstallPhase, doneBytes: Long, totalBytes: Long) -> Unit = { _, _, _ -> },
    ) {
        var doneBytes = 0L
        for (file in asset.files) {
            val downloaded = File(arrived, file.sha256)
            val before = doneBytes
            if (downloaded.length() != file.bytes) {
                transport.download(file.url, downloaded, { onBytes(before + it) }, cancel)
            }
            checkCancelled(cancel)

            val fileBytes = downloaded.length().coerceAtLeast(1L)
            onPhaseProgress(InstallPhase.VERIFYING, 0L, fileBytes)
            val actualSha = sha256(downloaded, cancel) { hashed ->
                onPhaseProgress(InstallPhase.VERIFYING, hashed, fileBytes)
            }
            if (!actualSha.equals(file.sha256, ignoreCase = true)) {
                downloaded.delete()
                throw IOException(
                    "${asset.name}: download does not match its recorded SHA-256 and was discarded",
                )
            }
            checkCancelled(cancel)
            doneBytes += file.bytes
        }

        val unpacked = File(staging, "unpacked")
        if (!unpacked.mkdirs()) throw IOException("Cannot create unpack directory")
        val loose = File(unpacked, asset.name)
        for (file in asset.files) {
            val downloaded = File(arrived, file.sha256)
            val fileName = file.url.substringAfterLast('/')
                .takeIf { it.isNotEmpty() && it != "." && it != ".." }
                ?: throw IOException("Invalid URL for ${asset.name}")
            if (fileName.contains(".tar.")) {
                val fileBytes = downloaded.length().coerceAtLeast(1L)
                onPhaseProgress(InstallPhase.UNPACKING, 0L, fileBytes)
                extractTarBz2Safely(downloaded, unpacked, cancel) { compressedRead ->
                    onPhaseProgress(InstallPhase.UNPACKING, compressedRead, fileBytes)
                }
                downloaded.delete()
            } else {
                if (!loose.isDirectory && !loose.mkdirs()) throw IOException("Cannot create ${loose.name}")
                AtomicFileOps.moveReplacing(downloaded, File(loose, fileName))
            }
        }
        val readyDir = singleDirectory(unpacked)

        // Write `kind` last so presence of `kind` means the whole verified directory arrived.
        File(readyDir, "kind").writeText("${asset.kind}\n", Charsets.UTF_8)
        AtomicFileOps.syncAll(readyDir)
        checkCancelled(cancel)

        val dest = File(modelsDir, asset.name)
        val previous = File(staging, "previous")
        val replacing = dest.exists()
        if (replacing && !dest.renameTo(previous)) {
            throw IOException("Cannot move aside previous ${asset.name}")
        }
        if (!readyDir.renameTo(dest)) {
            if (replacing) {
                previous.renameTo(dest)
            }
            throw IOException("Cannot install ${asset.name}")
        }
    }

    internal fun extractTarBz2Safely(
        archive: File,
        destRoot: File,
        cancel: AtomicBoolean,
        onCompressedBytes: (Long) -> Unit = {},
    ) {
        val canonicalRoot = destRoot.canonicalFile
        FileInputStream(archive).use { fis ->
            val counting = CountingInputStream(fis, onCompressedBytes)
            BufferedInputStream(counting, 65_536).use { bis ->
                BZip2CompressorInputStream(bis).use { bz ->
                    TarArchiveInputStream(bz).use { tar ->
                        while (true) {
                            checkCancelled(cancel)
                            val entry = tar.nextEntry ?: break
                            if (entry.isSymbolicLink || entry.isLink) {
                                throw IOException(
                                    "The archive contains a link (${entry.name}); refused",
                                )
                            }
                            val outFile = File(canonicalRoot, entry.name).canonicalFile
                            val rootPath = canonicalRoot.path
                            if (outFile.path != rootPath &&
                                !outFile.path.startsWith(rootPath + File.separator)
                            ) {
                                throw IOException("Archive path escapes destination: ${entry.name}")
                            }
                            if (entry.isDirectory) {
                                if (!outFile.exists() && !outFile.mkdirs()) {
                                    throw IOException("Cannot create directory ${entry.name}")
                                }
                            } else {
                                outFile.parentFile?.let { parent ->
                                    if (!parent.exists() && !parent.mkdirs()) {
                                        throw IOException("Cannot create parent for ${entry.name}")
                                    }
                                }
                                FileOutputStream(outFile).use { out ->
                                    val buf = ByteArray(32_768)
                                    while (true) {
                                        checkCancelled(cancel)
                                        val n = tar.read(buf)
                                        if (n < 0) break
                                        out.write(buf, 0, n)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    internal fun singleDirectory(dir: File): File {
        val entries = dir.listFiles()?.toList().orEmpty()
        if (entries.size != 1) {
            throw IOException("Unexpected archive layout (${entries.size} top-level entries)")
        }
        val only = entries[0]
        if (!only.isDirectory || java.nio.file.Files.isSymbolicLink(only.toPath())) {
            throw IOException("Unexpected archive layout")
        }
        return only
    }

    private fun checkCancelled(cancel: AtomicBoolean) {
        if (cancel.get()) throw InterruptedIOException("cancelled")
    }

    companion object {
        /** Begins the name of a directory with what has arrived of a model. */
        private const val PARTIAL = ".partial."

        fun sweepStaleDirs(modelsDir: File) {
            val entries = modelsDir.listFiles() ?: return
            for (entry in entries) {
                if (entry.name.startsWith(".fetch.") || entry.name.endsWith(".removing")) {
                    entry.deleteRecursively()
                } else if (entry.name.startsWith(PARTIAL)) {
                    // What arrived of a file that is no longer the pinned one is no use.
                    val pinned = ModelCatalog.asset(entry.name.removePrefix(PARTIAL))?.files.orEmpty()
                    entry.listFiles()?.filter { file -> pinned.none { it.sha256 == file.name } }
                        ?.forEach { it.delete() }
                }
            }
        }

        fun sha256(
            file: File,
            cancel: AtomicBoolean? = null,
            onBytes: (Long) -> Unit = {},
        ): String {
            val digest = MessageDigest.getInstance("SHA-256")
            var total = 0L
            FileInputStream(file).use { input ->
                val buf = ByteArray(65_536)
                while (true) {
                    if (cancel?.get() == true) throw InterruptedIOException("cancelled")
                    val read = input.read(buf)
                    if (read <= 0) break
                    digest.update(buf, 0, read)
                    total += read
                    onBytes(total)
                }
            }
            return digest.digest().joinToString("") { "%02x".format(it) }
        }
    }
}

private class CountingInputStream(
    input: InputStream,
    private val onTotal: (Long) -> Unit,
) : FilterInputStream(input) {
    private var total = 0L

    override fun read(): Int {
        val b = super.read()
        if (b >= 0) {
            total += 1L
            onTotal(total)
        }
        return b
    }

    override fun read(b: ByteArray, off: Int, len: Int): Int {
        val n = super.read(b, off, len)
        if (n > 0) {
            total += n
            onTotal(total)
        }
        return n
    }
}
