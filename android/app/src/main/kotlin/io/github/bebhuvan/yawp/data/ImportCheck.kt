package io.github.bebhuvan.yawp.data

import io.github.bebhuvan.yawp.core.ModelCatalog
import io.github.bebhuvan.yawp.core.ModelResolveException
import java.io.File
import java.io.IOException

/** One file of a folder the user picked; [path] is relative to it, [bytes] as its app reports it. */
internal data class ListedFile(val path: String, val bytes: Long)

/**
 * Decides whether a picked folder is a model yawp can load, from its file names alone, so a wrong
 * folder is refused before gigabytes are copied.
 */
internal object ImportCheck {
    const val MAX_FILES = 500
    const val MAX_BYTES = 4L * 1024L * 1024L * 1024L

    /** The longest a `kind` file can sensibly be. */
    const val MAX_KIND_CHARS = 64

    /**
     * Lays [files] out as empty files in [staging], ready to be filled, and asks the engine's own
     * rules whether anything is missing. Throws an [IOException] that says what is.
     */
    fun layOut(staging: File, kind: String?, files: List<ListedFile>, freeBytes: Long, threads: Int) {
        if (kind == null) {
            throw IOException("this folder has no file named \"kind\" saying which sort of model it is")
        }
        val total = files.sumOf { it.bytes.coerceAtLeast(0L) }
        if (total > MAX_BYTES) throw IOException("it is over 4 GB, too large for a phone")
        if (total > freeBytes) {
            throw IOException("it needs ${total / MEGABYTE} MB and ${freeBytes / MEGABYTE} MB is free")
        }
        for (file in files) {
            val target = File(staging, file.path)
            target.parentFile?.mkdirs()
            target.createNewFile()
        }
        File(staging, "kind").writeText(kind)
        try {
            ModelCatalog.resolveSpec(staging, threads)
        } catch (e: ModelResolveException) {
            throw IOException(e.message, e)
        }
    }

    private const val MEGABYTE = 1024L * 1024L
}
