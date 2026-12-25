package io.github.bebhuvan.yawp.data

import io.github.bebhuvan.yawp.core.ChunkedAudioBuffer
import io.github.bebhuvan.yawp.core.JoinedPhrases
import io.github.bebhuvan.yawp.core.LivePhrasePlanner
import io.github.bebhuvan.yawp.core.WavCodec
import io.github.bebhuvan.yawp.core.WordReplacement
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException
import kotlin.math.abs

class PersistenceStoresTest {
    @get:Rule
    val temp = TemporaryFolder()

    private fun readAll(wav: File): FloatArray {
        val samples = ArrayList<Float>()
        WavCodec.readWav16kMono(wav, blockSamples = 1_600) { block ->
            assertTrue(block.size <= 1_600)
            block.forEach(samples::add)
        }
        return samples.toFloatArray()
    }

    @Test
    fun missingSettingsAndPartialJsonUseDefaults() {
        val absent = File(temp.root, "absent.json")
        assertEquals(Settings(), SettingsStore(absent).load().settings)

        val partial = File(temp.root, "partial.json")
        partial.writeText("""{"keep": "week", "unknown_future_field": 42}""")
        val loaded = SettingsStore(partial).load()
        assertNull(loaded.warning)
        assertEquals(Keep.WEEK, loaded.settings.keep)
        assertEquals(Settings().model, loaded.settings.model)
    }

    @Test
    fun corruptOrOutOfRangeSettingsAreSetAsideAndReported() {
        val broken = File(temp.root, "settings.json")
        broken.writeText("{not json")
        val r1 = SettingsStore(broken).load()
        assertNotNull(r1.warning)
        assertTrue(File(temp.root, "settings.json.damaged").exists())

        broken.writeText("""{"decoder_threads": 0}""")
        val r2 = SettingsStore(broken).load()
        assertNotNull(r2.warning)
        assertTrue(File(temp.root, "settings.json.damaged-2").exists())
    }

    @Test
    fun theOldDefaultOfFourThreadsIsLeftBehindButAChoiceMadeSinceIsKept() {
        val file = File(temp.root, "settings.json")
        file.writeText("""{"keep": "week", "threads": 4}""")
        val old = SettingsStore(file).load()
        assertNull(old.warning)
        assertEquals(3, old.settings.threads)
        assertEquals(Keep.WEEK, old.settings.keep)

        SettingsStore(file).save(old.settings.copy(threads = 4))
        assertEquals(4, SettingsStore(file).load().settings.threads)
    }

    @Test
    fun settingsRoundTrip() {
        val file = File(temp.root, "settings.json")
        val store = SettingsStore(file)
        val custom = Settings(
            model = "parakeet-v2",
            keep = Keep.FOREVER,
            pauseSeconds = 0.8f,
            threads = 6,
            appearance = Appearance.DARK,
            replacements = listOf(WordReplacement("handy hex", "Handy, Hex")),
            vocabulary = listOf("Bhuvan", "Bengaluru"),
            autoClean = true,
            sounds = false,
            spokenCommands = false,
            dropFillers = true,
            pagesTreeUri = "content://com.android.externalstorage.documents/tree/primary%3AObsidian",
            transform = TransformConfig(
                baseUrl = "http://localhost:11434/v1",
                model = "llama3.2",
                apiKey = "",
            ),
            presets = listOf(TransformPreset("Short", "Shorten this.")),
        )
        store.save(custom)
        assertEquals(custom, store.load().settings)
    }

    @Test
    fun historySurvivesReopenStarsUndoAndDamagedLines() {
        val file = File(temp.root, "history.jsonl")
        val store = HistoryStore(file)
        assertNull(store.open().warning)

        val first = store.add(100, 1.5f, "m", "first words")
        val second = store.add(200, 2.0f, "m", "second words")
        assertTrue(store.setStarred(first.id, true))
        val removed = store.remove(second.id)
        assertEquals(second.id, removed?.id)

        val reopened = HistoryStore(file)
        reopened.open()
        assertEquals(1, reopened.itemsNewestFirst().size)
        assertTrue(reopened.itemsNewestFirst()[0].starred)

        reopened.restore(removed!!)
        val third = reopened.add(300, 1.0f, "m", "third")
        assertTrue(third.id > second.id)

        // Append a crash-cut line and verify quarantine + rewrite preserves valid lines
        file.appendText("""{"id":99,"at":""")
        val recovery = HistoryStore(file).open()
        assertNotNull(recovery.warning)
        assertEquals(3, recovery.itemsNewestFirst.size)
        assertTrue(File(temp.root, "history.jsonl.damaged").exists())
    }

    @Test
    fun aRecordingRecoveredLaterTakesItsPlaceInTime() {
        val store = HistoryStore(File(temp.root, "recovered.jsonl"))
        store.open()
        store.add(300, 1f, "m", "today")
        store.add(100, 1f, "m", "recovered from last week")
        store.add(300, 1f, "m", "same second, later")
        assertEquals(
            listOf("same second, later", "today", "recovered from last week"),
            store.itemsNewestFirst().map { it.text },
        )
    }

    @Test
    fun historyOpensEvenWhenADamagedFileCannotBeRepaired() {
        val file = File(temp.root, "full.jsonl")
        file.writeText("""{"id":1,"at":10,"seconds":1.0,"model":"m","text":"kept"}""" + "\nnot json\n")
        val before = file.readText()
        // Every backup name is taken, which fails the repair just as a full disk does.
        for (attempt in 1 until 100) {
            File(temp.root, "full.jsonl.damaged" + if (attempt == 1) "" else "-$attempt").createNewFile()
        }
        val opened = HistoryStore(file).open()
        assertEquals(listOf("kept"), opened.itemsNewestFirst.map { it.text })
        assertTrue(opened.warning!!.contains("couldn't be repaired"))
        assertEquals(before, file.readText())
    }

    @Test
    fun aHistoryThatCannotBeReadIsNeverWrittenOver() {
        // A folder in its place fails to read just as a bad disk does.
        val unreadable = temp.newFolder("unreadable.jsonl")
        val store = HistoryStore(unreadable)
        assertThrows(IOException::class.java) { store.open() }
        assertThrows(IOException::class.java) { store.add(1, 1f, "m", "new") }
        assertThrows(IOException::class.java) { store.clear() }
        assertTrue(unreadable.isDirectory)
    }

    @Test
    fun deletingEverythingAlsoDeletesTheCopiesOfARepairedHistory() {
        val file = File(temp.root, "wiped.jsonl")
        val good = """{"id":1,"at":10,"seconds":1.0,"model":"m","text":"secret"}""" + "\n"
        val other = File(temp.root, "settings.json.damaged").apply { writeText("not history") }
        repeat(2) {
            file.writeText(good + "not json\n")
            HistoryStore(file).open()
        }
        assertTrue(File(temp.root, "wiped.jsonl.damaged-2").exists())

        val store = HistoryStore(file).also { it.open() }
        store.clear()
        assertEquals("", file.readText())
        assertTrue(temp.root.listFiles()!!.none { it.name.startsWith("wiped.jsonl.damaged") })
        assertTrue(other.exists())
    }

    @Test
    fun anHourOfAudioIsNeverHeldInMemoryAtOnce() {
        val second = LivePhrasePlanner.SAMPLE_RATE
        // Ten minutes with a phrase every 10 s, then silence to the end of the hour.
        val audio = ChunkedAudioBuffer()
        val phrases = JoinedPhrases()
        val block = FloatArray(second)
        var most = 0
        for (now in 1..3_600) {
            audio.append(block)
            if (now <= 600 && now % 10 == 0) {
                phrases.decode(listOf(audio.totalSamples), audio.totalSamples, { _, _ -> false }) { _, _ -> "words" }
            }
            LivePhrasePlanner.freeSettledAudio(audio, phrases) { until ->
                phrases.decodeQuiet(until, { _, _ -> false }) { _, _ -> "" }
            }
            most = maxOf(most, audio.retainedSamples())
        }
        assertEquals(3_600 * second, audio.totalSamples)
        assertTrue("held ${most / second} s", most <= 62 * second)
    }

    @Test
    fun audioIsLetGoOnlyOnceItsWordsAreSaved() {
        val store = UnfinishedStore(temp.newFolder("settle"))
        val saved = store.startSpool(100).also { it.append(FloatArray(32_000)) }
        assertNull(store.discardOnceSaved(saved, 100) {})
        assertTrue(!saved.pcmFile.exists())
        assertTrue(store.list().isEmpty())

        val unsaved = store.startSpool(200).also { it.append(FloatArray(32_000)) }
        val problem = store.discardOnceSaved(unsaved, 200) { throw IOException("No space left") }
        assertTrue(problem!!.contains("No space left") && problem.contains("Unfinished recordings"))
        assertEquals(listOf(200L), store.list().map { it.at })

        assertEquals("No space left", store.discardOnceSaved(null, 300) { throw IOException("No space left") })
    }

    @Test
    fun pruningKeepsStarredAndRecentDictations() {
        val file = File(temp.root, "prune.jsonl")
        val store = HistoryStore(file)
        store.open()
        val day = 24L * 60L * 60L
        val old = store.add(0, 1f, "m", "old")
        val starred = store.add(0, 1f, "m", "old but starred")
        store.add(9 * day, 1f, "m", "recent")
        store.setStarred(starred.id, true)
        // What the user is told before is what then happens.
        fun told(keep: Keep) = expiring(store.itemsNewestFirst(), keep, 10 * day)
        assertEquals(listOf(1, 0, 2), listOf(Keep.WEEK, Keep.FOREVER, Keep.NOTHING).map(::told))
        assertEquals(1, store.prune(Keep.WEEK, 10 * day))
        assertEquals(2, store.itemsNewestFirst().size)
        assertEquals(0, store.prune(Keep.FOREVER, 1000 * day))
        assertEquals(1, store.prune(Keep.NOTHING, 10 * day))
        assertEquals("old but starred", store.itemsNewestFirst()[0].text)
        assertEquals(old.id, 1L)
    }

    @Test
    fun unfinishedAudioRoundTripsAndRefusesTooShortOrWrongRate() {
        val dir = temp.newFolder("unfinished")
        val store = UnfinishedStore(dir)

        assertNull(store.keep(FloatArray(4000), 100))

        val samples = FloatArray(16_000) { i -> ((i % 100).toFloat() / 100f) - 0.5f }
        val older = store.keep(samples, 100)!!
        val newer = store.keep(FloatArray(8_000), 200)!!
        val sameSecond = store.keep(FloatArray(8_000), 200)!!
        assertTrue(newer != sameSecond)

        val listed = store.list()
        assertEquals(3, listed.size)
        assertEquals(older, listed[2].file)

        val back = readAll(older)
        assertEquals(samples.size, back.size)
        for (i in samples.indices) {
            assertTrue(abs(back[i] - samples[i]) < 1e-3f)
        }

        // Refuse non-16 kHz WAV
        val wrongRate = File(temp.root, "44k.wav")
        wrongRate.writeBytes(WavCodec.encodePcm16Mono(FloatArray(1600), sampleRate = 44_100))
        assertThrows(IOException::class.java) { readAll(wrongRate) }

        val cutShort = File(temp.root, "cut.wav")
        cutShort.writeBytes(WavCodec.encodePcm16Mono(FloatArray(1600)).copyOf(1000))
        assertThrows(IOException::class.java) { readAll(cutShort) }
    }

    @Test
    fun aMinuteWithNoPhraseIsDecodedHalfAMinuteAtATime() {
        val second = LivePhrasePlanner.SAMPLE_RATE
        assertNull(LivePhrasePlanner.quietAudioToDecode(retained = 60 * second, total = 90 * second))
        assertEquals(61 * second, LivePhrasePlanner.quietAudioToDecode(retained = 61 * second, total = 91 * second))
    }

    @Test
    fun chunkedAudioBufferSlicesAcrossChunkBoundaries() {
        val buffer = ChunkedAudioBuffer(chunkSize = 100)
        buffer.append(FloatArray(60) { it.toFloat() })
        buffer.append(FloatArray(90) { (60 + it).toFloat() })
        assertEquals(150, buffer.totalSamples)

        val slice = buffer.slice(50, 120)
        assertEquals(70, slice.size)
        for (i in slice.indices) {
            assertEquals((50 + i).toFloat(), slice[i], 0.0001f)
        }
    }

    @Test
    fun audibleEnergyRejectsSilenceAndDetectsQuietSpeech() {
        assertTrue(!LivePhrasePlanner.hasAudibleEnergy(FloatArray(16_000) { 0f }))
        assertTrue(!LivePhrasePlanner.hasAudibleEnergy(FloatArray(16_000) { 0.001f }))
        val quiet = FloatArray(16_000)
        for (i in 4_000 until 6_000) quiet[i] = 0.01f
        assertTrue(LivePhrasePlanner.hasAudibleEnergy(quiet))
    }

    @Test
    fun crashedSpoolRecoversIntoPlayableWav() {
        val dir = temp.newFolder("spool")
        val store = UnfinishedStore(dir)
        val spool = store.startSpool(1_800_000_000L)
        // 2.5 s crosses the 2 s (64 KiB) flush boundary
        val samples = FloatArray(40_000) { 0.25f }
        spool.append(samples)
        spool.closeWithoutDeleting()

        assertEquals(1, store.recoverSpools())
        val listed = store.list()
        assertEquals(1, listed.size)
        assertEquals(1_800_000_000L, listed[0].at)
        val back = readAll(listed[0].file)
        assertEquals(40_000, back.size)
        assertTrue(abs(back[0] - 0.25f) < 1e-3f)
    }

    @Test
    fun corruptSettingsSetAsideOnceWithoutRestartChurn() {
        val file = File(temp.root, "settings-churn.json")
        file.writeText("{not valid json")
        val store = SettingsStore(file)

        val first = store.load()
        assertNotNull(first.warning)
        assertTrue(File(temp.root, "settings-churn.json.damaged").isFile)

        // Second restart must load clean defaults without creating .damaged-2.
        val second = store.load()
        assertNull(second.warning)
        assertTrue(!File(temp.root, "settings-churn.json.damaged-2").exists())
    }

    @Test
    fun historyAppendAfterValidLineWithoutTrailingNewlinePreservesBoth() {
        val file = File(temp.root, "history-no-nl.jsonl")
        file.writeText("""{"id":1,"at":10,"seconds":1.0,"model":"m","text":"first"}""")
        val store = HistoryStore(file)
        val opened = store.open()
        assertNull(opened.warning)

        // Simulate external write lacking trailing newline before append.
        file.writeText("""{"id":1,"at":10,"seconds":1.0,"model":"m","text":"first"}""")
        store.add(at = 11L, seconds = 1.0f, model = "m", text = "second")

        val reopened = store.open()
        assertNull(reopened.warning)
        assertEquals(2, reopened.itemsNewestFirst.size)
        assertEquals("second", reopened.itemsNewestFirst[0].text)
        assertEquals("first", reopened.itemsNewestFirst[1].text)
    }

    @Test
    fun recoverSpoolsKeepsPcmWhenWavWriteFails() {
        val dir = temp.newFolder("spool-fail")
        val store = UnfinishedStore(dir)
        val at = 1_800_000_001L
        val spool = store.startSpool(at)
        spool.append(FloatArray(32_000) { 0.2f })
        spool.closeWithoutDeleting()

        // Exhaust all 99 WAV target slots so writeNewWav fails.
        for (attempt in 1 until 100) {
            val name = if (attempt == 1) "$at.wav" else "$at-$attempt.wav"
            File(dir, name).writeBytes(ByteArray(44))
        }

        assertEquals(0, store.recoverSpools())
        val remainingSpools = dir.listFiles { f -> f.name.endsWith(".pcm") }.orEmpty()
        assertEquals(1, remainingSpools.size)
    }

    @Test
    fun chunkedAudioBufferEvictsDecodedPrefixAndPreservesGlobalOffsets() {
        val buffer = ChunkedAudioBuffer(chunkSize = 100)
        buffer.append(FloatArray(350) { it.toFloat() })
        assertEquals(350, buffer.totalSamples)
        assertEquals(350, buffer.retainedSamples())

        // Discarding before 240 drops the first two full chunks (0..199) and keeps 200..349.
        buffer.discardBefore(240)
        assertEquals(200, buffer.baseSample)
        assertEquals(150, buffer.retainedSamples())

        val slice = buffer.slice(240, 320)
        assertEquals(80, slice.size)
        for (i in slice.indices) {
            assertEquals((240 + i).toFloat(), slice[i], 0.0001f)
        }

        // Appending after eviction continues seamlessly at global index 350.
        buffer.append(FloatArray(50) { (350 + it).toFloat() })
        assertEquals(400, buffer.totalSamples)
        val tail = buffer.slice(340, 400)
        assertEquals(60, tail.size)
        for (i in tail.indices) {
            assertEquals((340 + i).toFloat(), tail[i], 0.0001f)
        }

        // Discarding all chunks resets cleanly when exact multiple.
        buffer.discardBefore(400)
        assertEquals(400, buffer.baseSample)
        assertEquals(0, buffer.retainedSamples())
        buffer.append(FloatArray(10) { (400 + it).toFloat() })
        assertEquals(410, buffer.totalSamples)
        assertEquals(405f, buffer.slice(405, 406)[0], 0.0001f)
    }

    @Test
    fun keepFromSpoolStreamsToWavAndRemovesSpool() {
        val dir = temp.newFolder("spool-keep")
        val store = UnfinishedStore(dir)
        val spool = store.startSpool(1_800_000_002L)
        val samples = FloatArray(40_000) { i -> ((i % 200).toFloat() / 200f) - 0.5f }
        spool.append(samples)

        val saved = store.keepFromSpool(spool, 1_800_000_002L)
        assertNotNull(saved)
        assertTrue(!spool.pcmFile.exists())
        val back = readAll(saved!!)
        assertEquals(samples.size, back.size)
        for (i in samples.indices) {
            assertTrue(abs(back[i] - samples[i]) < 1e-3f)
        }
    }
}
