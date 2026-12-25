package io.github.bebhuvan.yawp.data

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.file.Files
import java.nio.file.StandardCopyOption

/**
 * Shared atomic write and damaged-file preservation helpers (DECISIONS.md D26).
 */
internal object AtomicFileOps {
    fun replaceAtomically(target: File, bytes: ByteArray) {
        val parent = target.parentFile
        if (parent != null && !parent.exists() && !parent.mkdirs()) {
            throw IOException("Cannot create directory ${parent.absolutePath}")
        }
        val tmp = File(parent, ".${target.name}.tmp.${System.nanoTime()}")
        try {
            FileOutputStream(tmp).use { out ->
                out.write(bytes)
                out.fd.sync()
            }
            moveReplacing(tmp, target)
        } finally {
            if (tmp.exists()) {
                tmp.delete()
            }
        }
    }

    fun appendLine(target: File, line: String) {
        val parent = target.parentFile
        if (parent != null && !parent.exists() && !parent.mkdirs()) {
            throw IOException("Cannot create directory ${parent.absolutePath}")
        }
        val needsNewline = target.exists() && target.length() > 0L && runCatching {
            java.io.RandomAccessFile(target, "r").use { raf ->
                raf.seek(raf.length() - 1L)
                raf.read() != '\n'.code
            }
        }.getOrDefault(false)
        FileOutputStream(target, true).use { out ->
            if (needsNewline) {
                out.write('\n'.code)
            }
            out.write(line.toByteArray(Charsets.UTF_8))
            out.fd.sync()
        }
    }

    /**
     * Copies a corrupt config or history file aside (`NAME.damaged`, `-2`, …)
     * without overwriting any previous damaged backup.
     */
    fun setAsideDamaged(source: File): File {
        val parent = source.parentFile
        var attempt = 1
        while (attempt < 100) {
            val suffix = if (attempt == 1) ".damaged" else ".damaged-$attempt"
            val candidate = File(parent, "${source.name}$suffix")
            if (!candidate.exists()) {
                Files.copy(source.toPath(), candidate.toPath())
                return candidate
            }
            attempt += 1
        }
        throw IOException("Too many damaged backups beside ${source.name}")
    }

    /** Deletes the copies [setAsideDamaged] made of [source], which hold whatever it held. */
    fun deleteDamagedCopies(source: File) {
        val copies = source.parentFile
            ?.listFiles { file -> file.name.startsWith("${source.name}.damaged") }
            .orEmpty()
        for (copy in copies) {
            if (!copy.delete()) throw IOException("Cannot delete ${copy.name}")
        }
    }

    /** Forces every file in [dir] to the disk, so that a power cut after a move cannot leave them empty. */
    fun syncAll(dir: File) {
        for (file in dir.walkTopDown().filter { it.isFile }) {
            FileOutputStream(file, true).use { it.fd.sync() }
        }
    }

    fun moveReplacing(source: File, target: File) {
        try {
            Files.move(
                source.toPath(),
                target.toPath(),
                StandardCopyOption.REPLACE_EXISTING,
                StandardCopyOption.ATOMIC_MOVE,
            )
        } catch (_: IOException) {
            Files.move(
                source.toPath(),
                target.toPath(),
                StandardCopyOption.REPLACE_EXISTING,
            )
        }
    }
}
