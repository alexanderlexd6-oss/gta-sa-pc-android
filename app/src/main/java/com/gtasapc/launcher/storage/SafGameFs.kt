package com.gtasapc.launcher.storage

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import com.gtasapc.launcher.diagnostics.AppLog
import java.io.InputStream

/**
 * Acceso mediante Storage Access Framework (URI de árbol con permiso persistente).
 * Consulta directamente con DocumentsContract (mucho más rápido que DocumentFile) y cachea los listados.
 * Llamar siempre desde un hilo de fondo.
 */
class SafGameFs(private val resolver: ContentResolver, private val treeUri: Uri) : GameFs {
    private class Node(val docId: String, val entry: FsEntry)

    private val rootDocId: String = DocumentsContract.getTreeDocumentId(treeUri)
    private val childCache = HashMap<String, List<Node>?>()

    override val description: String get() = treeUri.toString()

    fun clearCache() = synchronized(childCache) { childCache.clear() }

    private fun children(docId: String): List<Node>? {
        synchronized(childCache) {
            if (childCache.containsKey(docId)) return childCache[docId]
        }
        val result = queryChildren(docId)
        synchronized(childCache) { childCache[docId] = result }
        return result
    }

    private fun queryChildren(docId: String): List<Node>? {
        val uri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, docId)
        val projection = arrayOf(
            Document.COLUMN_DOCUMENT_ID,
            Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE,
            Document.COLUMN_SIZE,
        )
        return try {
            resolver.query(uri, projection, null, null, null)?.use { c ->
                val out = ArrayList<Node>(c.count)
                while (c.moveToNext()) {
                    val id = c.getString(0) ?: continue
                    val name = c.getString(1) ?: continue
                    val isDir = c.getString(2) == Document.MIME_TYPE_DIR
                    val size = if (isDir || c.isNull(3)) 0L else c.getLong(3)
                    out += Node(id, FsEntry(name, isDir, size))
                }
                out
            }
        } catch (e: Exception) {
            AppLog.w("SafGameFs", "Fallo listando $docId: ${e.javaClass.simpleName}: ${e.message}")
            null
        }
    }

    private fun resolve(path: String): Node? {
        var cur = Node(rootDocId, FsEntry("", true, 0))
        for (part in GamePaths.split(path)) {
            if (part == ".") continue
            if (part == "..") return null
            if (!cur.entry.isDirectory) return null
            val kids = children(cur.docId) ?: return null
            cur = kids.firstOrNull { it.entry.name == part }
                ?: kids.firstOrNull { it.entry.name.equals(part, ignoreCase = true) }
                ?: return null
        }
        return cur
    }

    override fun stat(path: String): FsEntry? = resolve(path)?.entry

    override fun list(path: String): List<FsEntry>? {
        val node = resolve(path) ?: return null
        if (!node.entry.isDirectory) return null
        return children(node.docId)?.map { it.entry }
    }

    override fun open(path: String): InputStream? {
        val node = resolve(path) ?: return null
        if (node.entry.isDirectory) return null
        return try {
            resolver.openInputStream(DocumentsContract.buildDocumentUriUsingTree(treeUri, node.docId))
        } catch (e: Exception) {
            AppLog.w("SafGameFs", "No se pudo abrir '$path': ${e.javaClass.simpleName}: ${e.message}")
            null
        }
    }
}
