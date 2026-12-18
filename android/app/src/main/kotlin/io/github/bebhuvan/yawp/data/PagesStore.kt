package io.github.bebhuvan.yawp.data

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import java.io.File
import java.io.IOException

/**
 * A plain Markdown page in either the default app folder or a user-chosen SAF folder
 * (e.g. an Obsidian vault or Syncthing directory), matching `linux/src/pages.rs` (D36).
 */
data class PageEntry(
    val id: String,
    val folder: String?,
    val title: String,
    val modifiedEpochSeconds: Long,
)

interface PagesRepository {
    fun displayLocation(): String
    fun list(): List<PageEntry>
    fun read(page: PageEntry): String
    fun write(page: PageEntry, content: String)
    fun createOrOpen(folder: String?, title: String, initialContent: String? = null): PageEntry
    fun todayJournal(dateIso: String): PageEntry = createOrOpen("Journal", dateIso)
    fun appendParagraph(page: PageEntry, paragraph: String): String {
        val addition = paragraph.trim()
        val existing = read(page)
        if (addition.isEmpty()) return existing
        val updated = if (existing.trim().isEmpty()) {
            "$addition\n"
        } else {
            "${existing.trimEnd()}\n\n$addition\n"
        }
        write(page, updated)
        return updated
    }

    fun delete(page: PageEntry)
}

object PageNameValidator {
    fun cleanSegment(raw: String): String {
        val s = raw.trim()
        if (s.isEmpty() ||
            s == "." ||
            s == ".." ||
            s.startsWith(".") ||
            s.contains('/') ||
            s.contains('\\') ||
            s.contains('\u0000')
        ) {
            throw IOException("Invalid page or folder name: '$raw'")
        }
        return s
    }
}

/**
 * File-backed Pages repository (`filesDir/yawp/pages/` by default).
 * Pure JVM-testable and directly mirrors `linux/src/pages.rs`.
 */
class FilePagesRepository(private val root: File) : PagesRepository {
    override fun displayLocation(): String = "On this device (yawp/pages)"

    override fun list(): List<PageEntry> {
        if (!root.isDirectory) return emptyList()
        val entries = root.listFiles() ?: return emptyList()
        val pages = ArrayList<PageEntry>()
        for (entry in entries) {
            val name = entry.name
            if (name.startsWith(".")) continue
            when {
                entry.isFile -> pageFromFile(entry, null)?.let(pages::add)
                entry.isDirectory -> {
                    val children = entry.listFiles() ?: continue
                    for (child in children) {
                        if (child.name.startsWith(".") || !child.isFile) continue
                        pageFromFile(child, name)?.let(pages::add)
                    }
                }
            }
        }
        return pages.sortedWith(
            compareByDescending<PageEntry> { it.modifiedEpochSeconds }
                .thenBy { it.id },
        )
    }

    override fun read(page: PageEntry): String {
        val file = File(page.id)
        return if (file.isFile) file.readText(Charsets.UTF_8) else ""
    }

    override fun write(page: PageEntry, content: String) {
        val file = File(page.id)
        AtomicFileOps.replaceAtomically(file, content.toByteArray(Charsets.UTF_8))
    }

    override fun createOrOpen(folder: String?, title: String, initialContent: String?): PageEntry {
        val cleanTitle = PageNameValidator.cleanSegment(title)
        val cleanFolder = folder?.trim()?.takeIf { it.isNotEmpty() }?.let(PageNameValidator::cleanSegment)
        val dir = if (cleanFolder != null) File(root, cleanFolder) else root
        val target = File(dir, "$cleanTitle.md")
        if (!target.exists()) {
            val seed = initialContent ?: ""
            AtomicFileOps.replaceAtomically(target, seed.toByteArray(Charsets.UTF_8))
        }
        return PageEntry(
            id = target.absolutePath,
            folder = cleanFolder,
            title = cleanTitle,
            modifiedEpochSeconds = target.lastModified() / 1000L,
        )
    }

    override fun delete(page: PageEntry) {
        val file = File(page.id)
        if (file.exists() && !file.delete()) {
            throw IOException("Could not delete ${page.title}")
        }
    }

    fun pagePath(folder: String?, title: String): File {
        val cleanTitle = PageNameValidator.cleanSegment(title)
        val cleanFolder = folder?.trim()?.takeIf { it.isNotEmpty() }?.let(PageNameValidator::cleanSegment)
        val dir = if (cleanFolder != null) File(root, cleanFolder) else root
        return File(dir, "$cleanTitle.md")
    }

    private fun pageFromFile(file: File, folder: String?): PageEntry? {
        if (!file.extension.equals("md", ignoreCase = true)) return null
        return PageEntry(
            id = file.absolutePath,
            folder = folder,
            title = file.nameWithoutExtension,
            modifiedEpochSeconds = file.lastModified() / 1000L,
        )
    }
}

/**
 * Storage Access Framework (SAF) Pages repository for pointing yawp directly at an
 * Obsidian vault or Syncthing folder on Android shared storage.
 */
class SafPagesRepository(
    private val context: Context,
    private val treeUri: Uri,
) : PagesRepository {
    private val resolver = context.contentResolver
    private val rootDocId: String = DocumentsContract.getTreeDocumentId(treeUri)

    override fun displayLocation(): String {
        val label = rootDocId.substringAfterLast(':').ifEmpty { rootDocId }
        return "External folder: $label"
    }

    override fun list(): List<PageEntry> {
        val pages = ArrayList<PageEntry>()
        for (child in listChildren(rootDocId)) {
            if (child.name.startsWith(".")) continue
            if (child.isDirectory) {
                for (nested in listChildren(child.docId)) {
                    if (nested.name.startsWith(".") || nested.isDirectory) continue
                    if (nested.name.endsWith(".md", ignoreCase = true)) {
                        pages.add(
                            PageEntry(
                                id = nested.docId,
                                folder = child.name,
                                title = nested.name.dropLast(3),
                                modifiedEpochSeconds = nested.lastModifiedMs / 1000L,
                            ),
                        )
                    }
                }
            } else if (child.name.endsWith(".md", ignoreCase = true)) {
                pages.add(
                    PageEntry(
                        id = child.docId,
                        folder = null,
                        title = child.name.dropLast(3),
                        modifiedEpochSeconds = child.lastModifiedMs / 1000L,
                    ),
                )
            }
        }
        return pages.sortedWith(
            compareByDescending<PageEntry> { it.modifiedEpochSeconds }
                .thenBy { it.title },
        )
    }

    override fun read(page: PageEntry): String {
        val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, page.id)
        return resolver.openInputStream(docUri)?.use { it.readBytes().toString(Charsets.UTF_8) } ?: ""
    }

    override fun write(page: PageEntry, content: String) {
        val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, page.id)
        resolver.openOutputStream(docUri, "wt")?.use { out ->
            out.write(content.toByteArray(Charsets.UTF_8))
            out.flush()
        } ?: throw IOException("Cannot write to ${page.title}")
    }

    override fun createOrOpen(folder: String?, title: String, initialContent: String?): PageEntry {
        val cleanTitle = PageNameValidator.cleanSegment(title)
        val cleanFolder = folder?.trim()?.takeIf { it.isNotEmpty() }?.let(PageNameValidator::cleanSegment)
        val fileName = "$cleanTitle.md"

        val parentDocId = if (cleanFolder != null) {
            findOrCreateDir(rootDocId, cleanFolder)
        } else {
            rootDocId
        }

        val existing = listChildren(parentDocId).firstOrNull {
            !it.isDirectory && it.name.equals(fileName, ignoreCase = true)
        }
        if (existing != null) {
            return PageEntry(
                id = existing.docId,
                folder = cleanFolder,
                title = existing.name.dropLast(3),
                modifiedEpochSeconds = existing.lastModifiedMs / 1000L,
            )
        }

        val parentUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, parentDocId)
        val createdUri = DocumentsContract.createDocument(resolver, parentUri, "text/markdown", fileName)
            ?: throw IOException("Could not create $fileName")
        val createdId = DocumentsContract.getDocumentId(createdUri)
        val entry = PageEntry(
            id = createdId,
            folder = cleanFolder,
            title = cleanTitle,
            modifiedEpochSeconds = System.currentTimeMillis() / 1000L,
        )
        if (!initialContent.isNullOrEmpty()) {
            write(entry, initialContent)
        }
        return entry
    }

    override fun delete(page: PageEntry) {
        val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, page.id)
        if (!DocumentsContract.deleteDocument(resolver, docUri)) {
            throw IOException("Could not delete ${page.title}")
        }
    }

    private fun findOrCreateDir(parentDocId: String, name: String): String {
        val existing = listChildren(parentDocId).firstOrNull {
            it.isDirectory && it.name == name
        }
        if (existing != null) return existing.docId
        val parentUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, parentDocId)
        val created = DocumentsContract.createDocument(
            resolver,
            parentUri,
            DocumentsContract.Document.MIME_TYPE_DIR,
            name,
        ) ?: throw IOException("Could not create folder $name")
        return DocumentsContract.getDocumentId(created)
    }

    private data class DocNode(
        val docId: String,
        val name: String,
        val isDirectory: Boolean,
        val lastModifiedMs: Long,
    )

    private fun listChildren(parentDocId: String): List<DocNode> {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_LAST_MODIFIED,
        )
        val cursor = resolver.query(childrenUri, projection, null, null, null) ?: return emptyList()
        val result = ArrayList<DocNode>()
        try {
            val idIdx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
            val nameIdx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
            val mimeIdx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_MIME_TYPE)
            val modIdx = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_LAST_MODIFIED)
            while (cursor.moveToNext()) {
                val id = cursor.getString(idIdx) ?: continue
                val name = cursor.getString(nameIdx) ?: continue
                val mime = cursor.getString(mimeIdx)
                val mod = if (cursor.isNull(modIdx)) 0L else cursor.getLong(modIdx)
                result.add(
                    DocNode(
                        docId = id,
                        name = name,
                        isDirectory = mime == DocumentsContract.Document.MIME_TYPE_DIR,
                        lastModifiedMs = mod,
                    ),
                )
            }
        } finally {
            cursor.close()
        }
        return result
    }
}
