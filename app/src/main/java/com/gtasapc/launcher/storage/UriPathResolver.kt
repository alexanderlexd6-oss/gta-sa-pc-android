package com.gtasapc.launcher.storage

import android.net.Uri
import android.os.Environment
import android.provider.DocumentsContract

/** Convierte un URI de árbol del proveedor "externalstorage" en una ruta real (solo útil con acceso a todos los archivos). */
object UriPathResolver {
    private const val EXTERNAL_STORAGE_AUTHORITY = "com.android.externalstorage.documents"

    /** Lógica pura y testeable: "primary:GTASA/x" -> "/storage/emulated/0/GTASA/x"; "1234-ABCD:x" -> "/storage/1234-ABCD/x". */
    fun documentIdToPath(docId: String, primaryRoot: String = "/storage/emulated/0"): String? {
        val idx = docId.indexOf(':')
        if (idx < 0) return null
        val volume = docId.substring(0, idx)
        val rel = docId.substring(idx + 1).trim('/')
        val base = when {
            volume.isBlank() -> return null
            volume.equals("primary", ignoreCase = true) -> primaryRoot
            volume.equals("home", ignoreCase = true) -> "$primaryRoot/Documents"
            volume.equals("raw", ignoreCase = true) -> return null
            else -> "/storage/$volume"
        }
        return if (rel.isEmpty()) base else "$base/$rel"
    }

    fun treeUriToPath(treeUri: Uri): String? {
        if (treeUri.authority != EXTERNAL_STORAGE_AUTHORITY) return null
        return try {
            documentIdToPath(
                DocumentsContract.getTreeDocumentId(treeUri),
                Environment.getExternalStorageDirectory().absolutePath,
            )
        } catch (ignored: IllegalArgumentException) {
            null
        }
    }
}
