package com.gtasapc.launcher.storage

import com.gtasapc.launcher.core.AppLog
import com.gtasapc.launcher.core.PathManager
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException

data class ImportProgress(
    val copiedBytes: Long,
    val totalBytes: Long,
    val filesDone: Int,
    val filesTotal: Int,
    val currentFile: String
)

data class ImportResult(
    val filesCopied: Int,
    val filesSkippedExisting: Int,
    val bytesCopied: Long,
    val durationMs: Long
)

class ImportException(message: String) : IOException(message)

/**
 * Copia el juego (desde SAF o ruta real) al directorio propio de la app, para que un motor
 * integrado en la app lo lea con rutas normales. Reanudable (omite archivos con igual tamaño),
 * cancelable, y escribe en ".part" + renombrado para no dejar archivos a medias.
 */
class GameImporter {

    data class PlannedFile(val node: GameNode, val relativePath: String)

    data class Plan(
        val files: List<PlannedFile>,
        val totalBytes: Long,
        val skippedNames: List<String>
    )

    /** Recorre el origen y lista todos los archivos a copiar. No escribe nada. */
    suspend fun plan(root: GameNode): Plan = withContext(Dispatchers.IO) {
        val files = ArrayList<PlannedFile>()
        val skipped = ArrayList<String>()
        var total = 0L

        suspend fun walk(dir: GameNode, prefix: String, depth: Int) {
            currentCoroutineContext().ensureActive()
            if (depth > MAX_DEPTH) {
                skipped += "$prefix (profundidad excesiva)"
                return
            }
            for (child in dir.listChildren()) {
                val safeName = PathManager.sanitizeSegment(child.name)
                if (safeName == null) {
                    skipped += "$prefix/${child.name} (nombre no válido)"
                    continue
                }
                val rel = if (prefix.isEmpty()) safeName else "$prefix/$safeName"
                if (child.isDirectory) {
                    walk(child, rel, depth + 1)
                } else {
                    files += PlannedFile(child, rel)
                    total += child.length
                }
            }
        }

        walk(root, "", 0)
        AppLog.i(TAG, "Plan de importación: ${files.size} archivos, $total bytes, ${skipped.size} omitidos")
        Plan(files, total, skipped)
    }

    /** Bytes que realmente faltan por copiar (descontando lo que ya existe con el mismo tamaño). */
    fun bytesNeeded(plan: Plan, destDir: File): Long =
        plan.files.sumOf { pf ->
            val target = PathManager.safeResolve(destDir, pf.relativePath)
            if (target != null && target.isFile && target.length() == pf.node.length) 0L else pf.node.length
        }

    suspend fun import(
        plan: Plan,
        destDir: File,
        onProgress: (ImportProgress) -> Unit
    ): ImportResult = withContext(Dispatchers.IO) {
        val started = System.currentTimeMillis()
        destDir.mkdirs()
        if (!destDir.isDirectory) throw ImportException("No se puede crear el destino ${destDir.absolutePath}")

        val needed = bytesNeeded(plan, destDir)
        val free = destDir.usableSpace
        if (free < needed + SPACE_MARGIN_BYTES) {
            throw ImportException(
                "Espacio insuficiente: se necesitan ${mb(needed + SPACE_MARGIN_BYTES)} MB y hay ${mb(free)} MB libres."
            )
        }

        var copied = 0L
        var done = 0
        var filesCopied = 0
        var skippedExisting = 0
        var lastReport = 0L
        val buffer = ByteArray(BUFFER_SIZE)

        for (pf in plan.files) {
            currentCoroutineContext().ensureActive()
            val target = PathManager.safeResolve(destDir, pf.relativePath)
                ?: throw ImportException("Ruta de destino no segura: ${pf.relativePath}")

            if (target.isFile && target.length() == pf.node.length) {
                skippedExisting++
                copied += pf.node.length
            } else {
                target.parentFile?.mkdirs()
                val part = File(target.parentFile, target.name + ".part")
                try {
                    pf.node.openStream().use { input ->
                        part.outputStream().use { output ->
                            while (true) {
                                val n = input.read(buffer)
                                if (n < 0) break
                                output.write(buffer, 0, n)
                                copied += n
                                currentCoroutineContext().ensureActive()
                                val now = System.currentTimeMillis()
                                if (now - lastReport >= PROGRESS_INTERVAL_MS) {
                                    lastReport = now
                                    onProgress(ImportProgress(copied, plan.totalBytes, done, plan.files.size, pf.relativePath))
                                }
                            }
                        }
                    }
                    target.delete()
                    if (!part.renameTo(target)) throw ImportException("No se pudo finalizar ${pf.relativePath}")
                    filesCopied++
                } catch (e: Exception) {
                    part.delete()
                    AppLog.e(TAG, "Fallo copiando ${pf.relativePath}", e)
                    throw e
                }
            }

            done++
            if (done % 200 == 0) AppLog.i(TAG, "Importados $done/${plan.files.size} archivos")
        }

        onProgress(ImportProgress(copied, plan.totalBytes, done, plan.files.size, ""))
        val result = ImportResult(filesCopied, skippedExisting, copied, System.currentTimeMillis() - started)
        AppLog.i(TAG, "Importación completada: $result")
        result
    }

    private fun mb(bytes: Long): Long = bytes / (1024 * 1024)

    companion object {
        private const val TAG = "GameImporter"
        private const val MAX_DEPTH = 32
        private const val BUFFER_SIZE = 256 * 1024
        private const val SPACE_MARGIN_BYTES = 256L * 1024 * 1024
        private const val PROGRESS_INTERVAL_MS = 250L
    }
}
