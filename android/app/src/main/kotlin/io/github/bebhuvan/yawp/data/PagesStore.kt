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
    fun createOrOpen(folder: String?, title: String): PageEntry

    /** A new, empty page; if [title] is taken it gets a number after it. */
    fun create(folder: String?, title: String): PageEntry

    /** [page] under the name [title], or that with a number after it if another page has it. */
    fun rename(page: PageEntry, title: String): PageEntry
    fun todayJournal(dateIso: String): PageEntry = createOrOpen("Journal", dateIso)
    fun delete(page: PageEntry)
}

/** [text] with [paragraph] as a new Markdown paragraph at its end. */
fun appendParagraph(text: String, paragraph: String): String =
    if (text.isBlank()) "${paragraph.trim()}\n" else "${text.trimEnd()}\n\n${paragraph.trim()}\n"

/** The first words of a page to show under its [title]; a heading that repeats the title is passed over. */
fun previewOf(text: String, title: String): String {
    val body = if (text.startsWith("---\n")) text.substringAfter("\n---\n", text) else text
    return body.lineSequence()
        .map { it.trimStart('#', '>', '-', '*', ' ', '\t').trim() }
        .firstOrNull { it.isNotEmpty() && it != title }
        .orEmpty()
}

/** Names for pages, by the same rules as `linux/src/pages.rs`. */
object PageName {
    const val UNTITLED = "Untitled"

    /** File systems allow 255 bytes, and a number and ".md" may follow. */
    private const val MAX_BYTES = 200

    /** [typed] as a name a file can have; null when nothing is left of it. */
    fun fromTyped(typed: String): String? {
        var name = typed.map { if (it == '/' || it == '\\') '-' else it }
            .filterNot(Char::isISOControl)
            .joinToString("")
        while (name.toByteArray(Charsets.UTF_8).size > MAX_BYTES) {
            // Never half of an emoji.
            name = name.dropLast(if (name.last().isLowSurrogate()) 2 else 1)
        }
        return name.trimStart { it == '.' || it.isWhitespace() }.trimEnd().ifEmpty { null }
    }

    /** Whether yawp gave the name: "Untitled", "Untitled 2" and so on. */
    fun isUntitled(title: String): Boolean = Regex("$UNTITLED( [0-9]+)?").matches(title)

    /** [title], with a number after it if it is among [taken]. Phone storage ignores case. */
    fun free(title: String, taken: Collection<String>): String {
        fun isTaken(name: String) = taken.any { it.equals("$name.md", ignoreCase = true) }
        if (!isTaken(title)) return title
        return generateSequence(2) { it + 1 }.map { "$title $it" }.first { !isTaken(it) }
    }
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
        if (!root.exists()) return emptyList()
        val entries = root.listFiles() ?: throw IOException("Cannot read the folder ${root.name}")
        val pages = ArrayList<PageEntry>()
        for (entry in entries) {
            val name = entry.name
            if (name.startsWith(".")) continue
            when {
                entry.isFile -> pageFromFile(entry, null)?.let(pages::add)
                entry.isDirectory -> {
                    val children = entry.listFiles() ?: throw IOException("Cannot read the folder $name")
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

    override fun read(page: PageEntry): String = File(page.id).readText(Charsets.UTF_8)

    override fun write(page: PageEntry, content: String) {
        val file = File(page.id)
        AtomicFileOps.replaceAtomically(file, content.toByteArray(Charsets.UTF_8))
    }

    override fun create(folder: String?, title: String): PageEntry {
        val dir = if (folder != null) File(root, PageNameValidator.cleanSegment(folder)) else root
        return createOrOpen(folder, PageName.free(title, dir.list().orEmpty().asList()))
    }

    override fun rename(page: PageEntry, title: String): PageEntry {
        val file = File(page.id)
        val dir = file.parentFile ?: throw IOException("${page.title} has no folder")
        val name = PageName.free(PageNameValidator.cleanSegment(title), dir.list().orEmpty().filter { it != file.name })
        val renamed = File(dir, "$name.md")
        if (!file.renameTo(renamed)) throw IOException("Could not rename ${page.title}")
        return page.copy(id = renamed.absolutePath, title = name)
    }

    override fun createOrOpen(folder: String?, title: String): PageEntry {
        val cleanTitle = PageNameValidator.cleanSegment(title)
        val cleanFolder = folder?.trim()?.takeIf { it.isNotEmpty() }?.let(PageNameValidator::cleanSegment)
        val dir = if (cleanFolder != null) File(root, cleanFolder) else root
        val target = File(dir, "$cleanTitle.md")
        if (!target.exists()) {
            AtomicFileOps.replaceAtomically(target, ByteArray(0))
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
        // An empty page here would later be saved over the real one.
        return resolver.openInputStream(docUri)?.use { it.readBytes().toString(Charsets.UTF_8) }
            ?: throw IOException("Cannot read ${page.title}")
    }

    override fun write(page: PageEntry, content: String) {
        val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, page.id)
        resolver.openOutputStream(docUri, "wt")?.use { out ->
            out.write(content.toByteArray(Charsets.UTF_8))
            out.flush()
        } ?: throw IOException("Cannot write to ${page.title}")
    }

    override fun create(folder: String?, title: String): PageEntry {
        val parent = if (folder != null) findOrCreateDir(rootDocId, folder) else rootDocId
        return createOrOpen(folder, PageName.free(title, listChildren(parent).map { it.name }))
    }

    override fun rename(page: PageEntry, title: String): PageEntry {
        val parent = if (page.folder != null) findOrCreateDir(rootDocId, page.folder) else rootDocId
        val others = listChildren(parent).filter { it.docId != page.id }.map { it.name }
        val name = PageName.free(PageNameValidator.cleanSegment(title), others)
        val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, page.id)
        val renamed = DocumentsContract.renameDocument(resolver, docUri, "$name.md")
            ?: throw IOException("Could not rename ${page.title}")
        return page.copy(id = DocumentsContract.getDocumentId(renamed), title = name)
    }

    override fun createOrOpen(folder: String?, title: String): PageEntry {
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
        return PageEntry(
            id = createdId,
            folder = cleanFolder,
            title = cleanTitle,
            modifiedEpochSeconds = System.currentTimeMillis() / 1000L,
        )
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
        val cursor = resolver.query(childrenUri, projection, null, null, null)
            ?: throw IOException("Android would not list the folder")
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
