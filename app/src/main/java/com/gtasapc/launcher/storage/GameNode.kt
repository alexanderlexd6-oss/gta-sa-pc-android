package com.gtasapc.launcher.storage

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import java.io.File
import java.io.FileInputStream
import java.io.IOException
import java.io.InputStream

/**
 * Abstracción de "un archivo o carpeta del juego", independiente de cómo se acceda a él
 * (ruta real o Storage Access Framework). Toda la lógica de verificación e importación
 * trabaja contra esta interfaz.
 */
interface GameNode {
    val name: String
    val isDirectory: Boolean

    /** Tamaño en bytes (0 para carpetas o si el proveedor no lo informa). */
    val length: Long

    /** Identificador único, solo para claves de caché y diagnóstico. */
    val path: String

    /** @throws IOException si no se puede listar. */
    fun listChildren(): List<GameNode>

    /** @throws IOException si no se puede abrir. */
    fun openStream(): InputStream
}

/** Acceso por ruta real (java.io.File). También es la implementación usada en los tests. */
class JavaFileNode(val file: File) : GameNode {
    override val name: String get() = file.name
    override val isDirectory: Boolean get() = file.isDirectory
    override val length: Long get() = if (file.isFile) file.length() else 0L
    override val path: String get() = file.absolutePath

    override fun listChildren(): List<GameNode> {
        val children = file.listFiles() ?: throw IOException("No se puede listar $path")
        return children.map { JavaFileNode(it) }
    }

    override fun openStream(): InputStream = FileInputStream(file)
}

/** Acceso mediante Storage Access Framework, a partir de un URI de árbol (ACTION_OPEN_DOCUMENT_TREE). */
class SafNode private constructor(
    private val resolver: ContentResolver,
    private val treeUri: Uri,
    private val documentId: String,
    override val name: String,
    private val mimeType: String?,
    override val length: Long
) : GameNode {

    private val documentUri: Uri
        get() = DocumentsContract.buildDocumentUriUsingTree(treeUri, documentId)

    override val isDirectory: Boolean get() = mimeType == DocumentsContract.Document.MIME_TYPE_DIR
    override val path: String get() = documentUri.toString()

    override fun listChildren(): List<GameNode> {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, documentId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
            DocumentsContract.Document.COLUMN_SIZE
        )
        val cursor = resolver.query(childrenUri, projection, null, null, null)
            ?: throw IOException("El proveedor no devolvió resultados para $name")
        val result = ArrayList<GameNode>()
        cursor.use { c ->
            while (c.moveToNext()) {
                val id = c.getString(0) ?: continue
                val childName = c.getString(1) ?: continue
                val mime = c.getString(2)
                val size = if (c.isNull(3)) 0L else c.getLong(3)
                result += SafNode(resolver, treeUri, id, childName, mime, size)
            }
        }
        return result
    }

    override fun openStream(): InputStream =
        resolver.openInputStream(documentUri) ?: throw IOException("No se puede abrir $name")

    companion object {
        fun root(context: Context, treeUri: Uri): SafNode {
            val rootId = DocumentsContract.getTreeDocumentId(treeUri)
            var displayName = rootId.substringAfterLast(':').substringAfterLast('/')
            try {
                val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootId)
                context.contentResolver.query(
                    docUri,
                    arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME),
                    null, null, null
                )?.use { c ->
                    if (c.moveToFirst()) c.getString(0)?.let { displayName = it }
                }
            } catch (ignored: Exception) {
                // El nombre solo es informativo
            }
            return SafNode(
                context.contentResolver, treeUri, rootId, displayName,
                DocumentsContract.Document.MIME_TYPE_DIR, 0L
            )
        }
    }
}
