package io.github.bebhuvan.yawp.data

import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.core.PinnedAsset
import io.github.bebhuvan.yawp.core.PinnedFile
import org.apache.commons.compress.archivers.tar.TarArchiveEntry
import org.apache.commons.compress.archivers.tar.TarArchiveOutputStream
import org.apache.commons.compress.compressors.bzip2.BZip2CompressorOutputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.util.concurrent.atomic.AtomicBoolean

class ModelInstallerTest {
    @get:Rule
    val temp = TemporaryFolder()

    private fun buildTarBz2(buildEntries: (TarArchiveOutputStream) -> Unit): ByteArray {
        val baos = ByteArrayOutputStream()
        BZip2CompressorOutputStream(baos).use { bz ->
            TarArchiveOutputStream(bz).use { tar ->
                tar.setLongFileMode(TarArchiveOutputStream.LONGFILE_POSIX)
                buildEntries(tar)
            }
        }
        return baos.toByteArray()
    }

    private fun addFile(tar: TarArchiveOutputStream, name: String, content: ByteArray) {
        val entry = TarArchiveEntry(name)
        entry.size = content.size.toLong()
        tar.putArchiveEntry(entry)
        tar.write(content)
        tar.closeArchiveEntry()
    }

    @Test
    fun installsVerifiedArchiveAtomicallyAndRejectsMismatchedSha() {
        val modelsDir = temp.newFolder("models")
        val archiveBytes = buildTarBz2 { tar ->
            addFile(tar, "parakeet-110m/tokens.txt", "a 0\n".toByteArray())
            addFile(tar, "parakeet-110m/encoder.int8.onnx", "enc".toByteArray())
        }
        val tmpArchive = File(temp.root, "model.tar.bz2").apply { writeBytes(archiveBytes) }
        val goodSha = ModelInstaller.sha256(tmpArchive)

        val installer = ModelInstaller(
            modelsDir = modelsDir,
            transport = object : DownloadTransport {
                override fun download(
                    url: String,
                    destination: File,
                    onBytes: (Long) -> Unit,
                    cancel: AtomicBoolean,
                ) {
                    destination.writeBytes(archiveBytes)
                    onBytes(archiveBytes.size.toLong())
                }
            },
        )

        val goodAsset = PinnedAsset(
            name = "custom-ok",
            kind = "parakeet",
            files = listOf(
                PinnedFile(
                    sha256 = goodSha,
                    bytes = archiveBytes.size.toLong(),
                    url = "https://example.com/custom-ok.tar.bz2",
                ),
            ),
        )
        val staging = File(modelsDir, ".fetch.custom-ok").apply { mkdirs() }
        val phases = LinkedHashSet<InstallPhase>()
        installer.installOne(
            asset = goodAsset,
            staging = staging,
            onBytes = { phases.add(InstallPhase.DOWNLOADING) },
            cancel = AtomicBoolean(false),
            onPhaseProgress = { phase, _, _ -> phases.add(phase) },
        )
        staging.deleteRecursively()

        assertTrue(ModelCatalog.isInstalled(modelsDir, "custom-ok"))
        assertTrue(File(modelsDir, "custom-ok/tokens.txt").isFile)
        assertEquals(
            setOf(InstallPhase.DOWNLOADING, InstallPhase.VERIFYING, InstallPhase.UNPACKING),
            phases,
        )

        // Wrong checksum must throw and discard
        val badAsset = goodAsset.copy(
            name = "custom-bad",
            files = goodAsset.files.map { it.copy(sha256 = "0".repeat(64)) },
        )
        val badStaging = File(modelsDir, ".fetch.custom-bad").apply { mkdirs() }
        var failed = false
        try {
            installer.installOne(badAsset, badStaging, {}, AtomicBoolean(false))
        } catch (e: IOException) {
            failed = e.message?.contains("SHA-256") == true
        } finally {
            badStaging.deleteRecursively()
        }
        assertTrue(failed)
        assertFalse(ModelCatalog.isInstalled(modelsDir, "custom-bad"))
    }

    @Test
    fun aModelPinnedFileByFileArrivesWholeOrNotAtAll() {
        val modelsDir = temp.newFolder("by-file")
        val contents = mapOf("encoder.int8.onnx" to "enc", "tokens.txt" to "a 0\n")
        val progress = ArrayList<Long>()
        val installer = ModelInstaller(
            modelsDir = modelsDir,
            transport = object : DownloadTransport {
                override fun download(
                    url: String,
                    destination: File,
                    onBytes: (Long) -> Unit,
                    cancel: AtomicBoolean,
                ) {
                    destination.writeText(contents.getValue(url.substringAfterLast('/')))
                    onBytes(destination.length())
                }
            },
        )
        val asset = PinnedAsset(
            name = "by-file",
            kind = "parakeet",
            files = contents.map { (name, text) ->
                val file = File(temp.root, name).apply { writeText(text) }
                PinnedFile(ModelInstaller.sha256(file), file.length(), "https://example.com/abc/$name")
            },
        )
        assertEquals(7L, asset.bytes)

        // The last file is not the one pinned, so none of the model is installed.
        val tampered = asset.copy(files = asset.files.dropLast(1) + asset.files.last().copy(sha256 = "0".repeat(64)))
        val refused = File(modelsDir, ".fetch.refused").apply { mkdirs() }
        assertThrows(IOException::class.java) {
            installer.installOne(tampered, refused, {}, AtomicBoolean(false))
        }
        assertFalse(ModelCatalog.isInstalled(modelsDir, "by-file"))

        val staging = File(modelsDir, ".fetch.by-file").apply { mkdirs() }
        installer.installOne(asset, staging, { progress.add(it) }, AtomicBoolean(false))
        assertTrue(ModelCatalog.isInstalled(modelsDir, "by-file"))
        assertEquals("enc", File(modelsDir, "by-file/encoder.int8.onnx").readText())
        assertEquals(listOf(3L, 7L), progress)
    }

    @Test
    fun aDroppedDownloadGoesOnWhereItStopped() {
        val destination = File(temp.root, "resumed")
        val starts = ArrayList<Long>()
        resuming(destination, AtomicBoolean(false), pause = {}) { from ->
            starts.add(from)
            destination.appendText("abc")
            if (starts.size < 3) throw IOException("connection reset")
        }
        assertEquals(listOf(0L, 3L, 6L), starts)
        assertEquals("abcabcabc", destination.readText())
    }

    @Test
    fun aDownloadIsNotTriedForeverNorAgainAfterARefusalOrACancel() {
        fun tries(cancelled: Boolean, error: IOException): Int {
            var tries = 0
            assertThrows(IOException::class.java) {
                resuming(File(temp.root, "never"), AtomicBoolean(cancelled), pause = {}) {
                    tries += 1
                    throw error
                }
            }
            return tries
        }
        // It never began to arrive.
        assertEquals(5, tries(cancelled = false, IOException("connection reset")))
        assertEquals(1, tries(cancelled = false, RefusedException("HTTP 404 from server")))
        assertEquals(1, tries(cancelled = true, IOException("cancelled")))
    }

    @Test
    fun manyDropsDoNotAddUpWhileMoreArrives() {
        val destination = File(temp.root, "slow")
        val pauses = ArrayList<Long>()
        var tries = 0
        assertThrows(IOException::class.java) {
            resuming(destination, AtomicBoolean(false), pause = { pauses.add(it) }) {
                tries += 1
                if (tries <= 30) destination.appendText("a")
                throw IOException("connection reset")
            }
        }
        assertEquals(38, tries)
        assertEquals(List(30) { 2_000L }, pauses.take(30))
        // Then about four minutes of patience.
        assertEquals(240_000L, pauses.drop(30).sum())
    }

    @Test
    fun onlyAnArchiveNeedsRoomTwice() {
        val accurate = ModelCatalog.asset("parakeet-v2")!!
        val fast = ModelCatalog.asset("parakeet-110m")!!
        assertTrue(accurate.stagingBytes < accurate.bytes * 11 / 10)
        assertTrue(accurate.stagingBytes >= accurate.bytes)
        assertEquals(fast.bytes * 5 / 2, fast.stagingBytes)
    }

    @Test
    fun theVoiceDetectorIsFetchedByItselfAndStillChecked() {
        val modelsDir = temp.newFolder("own-model")
        val asked = ArrayList<String>()
        val installer = ModelInstaller(
            modelsDir = modelsDir,
            transport = object : DownloadTransport {
                override fun download(
                    url: String,
                    destination: File,
                    onBytes: (Long) -> Unit,
                    cancel: AtomicBoolean,
                ) {
                    asked.add(url)
                    destination.writeText("not the detector")
                }
            },
        )
        val refused = assertThrows(IOException::class.java) {
            installer.install(ModelCatalog.DETECTOR_NAME, AtomicBoolean(false))
        }
        assertTrue(refused.message!!.contains("SHA-256"))
        assertEquals(ModelCatalog.asset(ModelCatalog.DETECTOR_NAME)!!.files.map { it.url }, asked)
        assertTrue(ModelCatalog.asset(ModelCatalog.DETECTOR_NAME)!!.bytes < 1_000_000L)
        assertFalse(ModelCatalog.isInstalled(modelsDir, ModelCatalog.DETECTOR_NAME))
    }

    @Test
    fun refusesSymlinksAndPathTraversalInArchives() {
        val modelsDir = temp.newFolder("models")
        val installer = ModelInstaller(modelsDir)

        val symlinkArchive = File(temp.root, "symlink.tar.bz2").apply {
            writeBytes(
                buildTarBz2 { tar ->
                    val link = TarArchiveEntry("model/escape", TarArchiveEntry.LF_SYMLINK)
                    link.linkName = "/etc/passwd"
                    tar.putArchiveEntry(link)
                    tar.closeArchiveEntry()
                },
            )
        }

        val unpack1 = temp.newFolder("unpack1")
        var rejectedLink = false
        try {
            installer.extractTarBz2Safely(symlinkArchive, unpack1, AtomicBoolean(false))
        } catch (e: IOException) {
            rejectedLink = e.message?.contains("link") == true
        }
        assertTrue(rejectedLink)

        val slipArchive = File(temp.root, "slip.tar.bz2").apply {
            writeBytes(
                buildTarBz2 { tar ->
                    addFile(tar, "../../outside.txt", "evil".toByteArray())
                },
            )
        }
        val unpack2 = temp.newFolder("unpack2")
        var rejectedSlip = false
        try {
            installer.extractTarBz2Safely(slipArchive, unpack2, AtomicBoolean(false))
        } catch (e: IOException) {
            rejectedSlip = e.message?.contains("escapes") == true
        }
        assertTrue(rejectedSlip)
    }

    @Test
    fun sweepsLeftoverStagingAndRemovingDirs() {
        val modelsDir = temp.newFolder("models")
        File(modelsDir, ".fetch.parakeet-v2/unpacked").mkdirs()
        File(modelsDir, "parakeet-v3.removing").mkdirs()
        File(modelsDir, "parakeet-110m").mkdirs()

        ModelInstaller.sweepStaleDirs(modelsDir)
        assertEquals(listOf("parakeet-110m"), modelsDir.list()?.toList())
    }

    @Test
    fun aDownloadCutOffAfterItsLastByteIsWhole() {
        assertTrue(hasItAll(416, 100L))
        assertFalse(hasItAll(416, 0L))
        assertFalse(hasItAll(404, 100L))
    }
}
