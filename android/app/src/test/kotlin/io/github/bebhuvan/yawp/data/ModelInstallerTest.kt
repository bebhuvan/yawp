package io.github.bebhuvan.yawp.data

import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.core.PinnedAsset
import io.github.bebhuvan.yawp.core.PinnedFile
import io.github.bebhuvan.yawp.ui.screens.downloadingText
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
            arrived = temp.newFolder("arrived-ok"),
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
            installer.installOne(badAsset, badStaging, temp.newFolder("arrived-bad"), {}, AtomicBoolean(false))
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
            installer.installOne(tampered, refused, temp.newFolder("arrived-refused"), {}, AtomicBoolean(false))
        }
        assertFalse(ModelCatalog.isInstalled(modelsDir, "by-file"))

        val staging = File(modelsDir, ".fetch.by-file").apply { mkdirs() }
        installer.installOne(asset, staging, temp.newFolder("arrived"), { progress.add(it) }, AtomicBoolean(false))
        assertTrue(ModelCatalog.isInstalled(modelsDir, "by-file"))
        assertEquals("enc", File(modelsDir, "by-file/encoder.int8.onnx").readText())
        assertEquals(listOf(3L, 7L), progress)
    }

    /** A first try is cut off, and a second one, after yawp was closed, goes on from there. */
    @Test
    fun aStoppedInstallIsGoneOnWith() {
        val modelsDir = temp.newFolder("stopped")
        val detector = ModelCatalog.asset(ModelCatalog.DETECTOR_NAME)!!
        fun installer(transport: (File) -> Unit) = ModelInstaller(
            modelsDir,
            object : DownloadTransport {
                override fun download(
                    url: String,
                    destination: File,
                    onBytes: (Long) -> Unit,
                    cancel: AtomicBoolean,
                ) = transport(destination)
            },
        )
        assertThrows(IOException::class.java) {
            installer { file ->
                file.writeText("half")
                throw IOException("connection reset")
            }.install(detector.name, AtomicBoolean(false))
        }
        assertEquals(4L, installer {}.arrivedBytes(detector))
        var found = ""
        assertThrows(IOException::class.java) {
            installer { file ->
                found = file.readText()
                file.appendText(" and not the right rest")
            }.install(detector.name, AtomicBoolean(false))
        }
        assertEquals("half", found)
        // All of it came and it was wrong, so none of it is tried again.
        assertEquals(0L, installer {}.arrivedBytes(detector))
        assertFalse(ModelCatalog.isInstalled(modelsDir, detector.name))
    }

    /** What a power cut right after an install left: `kind` was there, but empty. */
    @Test
    fun aModelWithAnEmptyKindIsNotInstalledAndCanBeFetchedAgain() {
        val modelsDir = temp.newFolder("power-cut")
        val broken = File(modelsDir, "m").apply { mkdirs() }
        File(broken, "kind").writeText("")
        File(broken, "tokens.txt").writeText("")
        assertFalse(ModelCatalog.isInstalled(modelsDir, "m"))

        val text = File(temp.root, "whole-tokens.txt").apply { writeText("a 0\n") }
        val pin = PinnedFile(ModelInstaller.sha256(text), 4L, "https://example.com/tokens.txt")
        val arrived = temp.newFolder("power-cut-arrived")
        text.copyTo(File(arrived, pin.sha256))
        val staging = File(modelsDir, ".fetch.m").apply { mkdirs() }
        ModelInstaller(modelsDir)
            .installOne(PinnedAsset("m", "parakeet", listOf(pin)), staging, arrived, {}, AtomicBoolean(false))
        assertTrue(ModelCatalog.isInstalled(modelsDir, "m"))
        assertEquals("a 0\n", File(broken, "tokens.txt").readText())
    }

    @Test
    fun aFileThatIsHereAlreadyIsNotAskedForAgain() {
        val arrived = temp.newFolder("whole")
        val text = File(temp.root, "tokens.txt").apply { writeText("a 0\n") }
        val pin = PinnedFile(ModelInstaller.sha256(text), 4L, "https://example.com/tokens.txt")
        text.copyTo(File(arrived, pin.sha256))
        val modelsDir = temp.newFolder("whole-models")
        val installer = ModelInstaller(
            modelsDir,
            object : DownloadTransport {
                override fun download(
                    url: String,
                    destination: File,
                    onBytes: (Long) -> Unit,
                    cancel: AtomicBoolean,
                ) = throw IOException("no network")
            },
        )
        val staging = File(modelsDir, ".fetch.m").apply { mkdirs() }
        installer.installOne(PinnedAsset("m", "parakeet", listOf(pin)), staging, arrived, {}, AtomicBoolean(false))
        assertEquals("a 0\n", File(modelsDir, "m/tokens.txt").readText())
    }

    @Test
    fun theTimeLeftFollowsTheSpeedOfTheLastMinute() {
        // Half was here already: only what arrives now counts.
        val pace = Pace(0.0, 500L)
        assertEquals(null, pace.left(1.0, 510L, 1000L))
        assertEquals(40.0, pace.left(10.0, 600L, 1000L)!!, 1e-9)
        assertEquals(20.0, pace.left(30.0, 800L, 1000L)!!, 1e-9)
        // It slows down to a tenth, and after a minute the early speed is forgotten.
        assertEquals(170.0, pace.left(60.0, 830L, 1000L)!!, 1e-9)
        assertEquals(null, Pace(0.0, 0L).left(20.0, 0L, 1000L))
    }

    @Test
    fun aDownloadSaysHowFarItIs() {
        fun at(left: Double?) = downloadingText(312_000_000L, 661_000_000L, left)
        assertEquals("312 MB of 661 MB", at(null))
        assertEquals("312 MB of 661 MB · under a minute left", at(20.0))
        assertEquals("312 MB of 661 MB · about 4 min left", at(200.0))
        assertEquals("312 MB of 661 MB · about 1 h 5 min left", at(3900.0))
        assertEquals("312 MB of 661 MB · more than a day left", at(Double.MAX_VALUE))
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
        // Half a download stays, unless the file it belongs to is no longer the pinned one.
        val partial = File(modelsDir, ".partial.parakeet-v2").apply { mkdirs() }
        val accurate = ModelCatalog.asset("parakeet-v2")!!
        File(partial, accurate.files[0].sha256).writeText("half")
        File(partial, "f".repeat(64)).writeText("replaced at its source")

        ModelInstaller.sweepStaleDirs(modelsDir)
        assertEquals(setOf("parakeet-110m", ".partial.parakeet-v2"), modelsDir.list()?.toSet())
        assertEquals(1, partial.list()?.size)
        assertEquals(4L, ModelInstaller(modelsDir).arrivedBytes(accurate))

        ModelInstaller(modelsDir).discard("parakeet-v2")
        assertEquals(listOf("parakeet-110m"), modelsDir.list()?.toList())
    }

    @Test
    fun aDownloadCutOffAfterItsLastByteIsWhole() {
        assertTrue(hasItAll(416, 100L))
        assertFalse(hasItAll(416, 0L))
        assertFalse(hasItAll(404, 100L))
    }
}
