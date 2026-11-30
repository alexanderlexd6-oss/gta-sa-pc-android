package com.gtasapc.launcher.importer

import com.gtasapc.launcher.diagnostics.AppLog
import com.gtasapc.launcher.storage.GameFs
import com.gtasapc.launcher.storage.GamePaths
import com.gtasapc.launcher.storage.ImportLocation
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.io.IOException
import kotlin.coroutines.coroutineContext

/**
 * Copia el juego desde cualquier [GameFs] (SAF o ruta) al almacenamiento propio de la app.
 * - Reanudable: omite archivos ya copiados con el mismo tamaño.
 * - Cancelable: cancelar la corrutina limpia el archivo parcial y relanza CancellationException.
 * - Comprueba espacio libre antes de empezar y el tamaño de cada archivo copiado.
 */
class GameImporter(
    private val source: GameFs,
    private val destDir: File,
    private val freeSpace: (File) -> Long,
    private val safetyMarginBytes: Long = 256L * 1024 * 1024,
) {
    data class Progress(
        val copiedBytes: Long,
        val totalBytes: Long,
        val filesDone: Int,
        val filesTotal: Int,
        val currentFile: String,
    )

    sealed class Result {
        data class Success(val files: Int, val bytes: Long, val skipped: Int) : Result()
        data class Failure(val reason: String, val cause: Throwable? = null) : Result()
    }

    private data class Item(val rel: String, val size: Long)

    /** [onProgress] se invoca desde un hilo de fondo. */
    suspend fun run(onProgress: (Progress) -> Unit): Result = withContext(Dispatchers.IO) {
        try {
            doRun(onProgress)
        } catch (e: IOException) {
            AppLog.e("Importer", "Error de E/S durante la importación", e)
            Result.Failure("Error de E/S: ${e.message}", e)
        }
    }

    private suspend fun doRun(onProgress: (Progress) -> Unit): Result {
        if (!destDir.exists() && !destDir.mkdirs()) return Result.Failure("No se pudo crear $destDir")
        File(destDir, ImportLocation.MARKER).delete() // hasta terminar, la copia no es válida

        val items = ArrayList<Item>()
        if (!collect("", items)) return Result.Failure("No se pudo leer la carpeta de origen (¿permiso revocado?)")
        if (items.isEmpty()) return Result.Failure("La carpeta de origen está vacía")

        val destCanonical = destDir.canonicalFile
        val pending = items.filter { !isAlreadyCopied(it) }
        val totalBytes = items.sumOf { it.size }
        val neededBytes = pending.sumOf { it.size }
        val free = freeSpace(destDir)
        AppLog.i("Importer", "Archivos=${items.size} total=$totalBytes pendientes=${pending.size} necesarios=$neededBytes libre=$free")
        if (free < neededBytes + safetyMarginBytes) {
            return Result.Failure("Espacio insuficiente: se necesitan ${mb(neededBytes + safetyMarginBytes)} MB y hay ${mb(free)} MB libres")
        }

        var copied = totalBytes - neededBytes
        var done = items.size - pending.size
        var lastReport = 0L
        val buf = ByteArray(1024 * 1024)

        for (item in pending) {
            coroutineContext.ensureActive()
            val dest = File(destDir, item.rel)
            if (!dest.canonicalPath.startsWith(destCanonical.path + File.separator)) {
                return Result.Failure("Ruta no permitida en el origen: ${item.rel}")
            }
            dest.parentFile?.mkdirs()
            val part = File(dest.parentFile, dest.name + ".part")
            val input = source.open(item.rel) ?: return Result.Failure("No se pudo abrir ${item.rel}")
            var written = 0L
            try {
                input.use { ins ->
                    part.outputStream().use { out ->
                        while (true) {
                            val n = ins.read(buf)
                            if (n < 0) break
                            out.write(buf, 0, n)
                            written += n
                            coroutineContext.ensureActive()
                            val now = System.currentTimeMillis()
                            if (now - lastReport > 250) {
                                lastReport = now
                                onProgress(Progress(copied + written, totalBytes, done, items.size, item.rel))
                            }
                        }
                    }
                }
            } catch (e: Throwable) {
                part.delete() // incluye cancelación
                throw e
            }
            if (item.size > 0 && written != item.size) {
                part.delete()
                return Result.Failure("Tamaño distinto en ${item.rel}: origen ${item.size}, copiado $written")
            }
            if (item.size == 0L && written > 0) {
                AppLog.w("Importer", "El origen no informó tamaño de ${item.rel}; copiados $written bytes")
            }
            if (dest.exists() && !dest.delete()) {
                part.delete()
                return Result.Failure("No se pudo reemplazar ${item.rel}")
            }
            if (!part.renameTo(dest)) {
                part.delete()
                return Result.Failure("No se pudo finalizar ${item.rel}")
            }
            copied += written
            done++
        }
        onProgress(Progress(totalBytes, totalBytes, items.size, items.size, ""))

        File(destDir, ImportLocation.MARKER).writeText(
            JSONObject()
                .put("files", items.size)
                .put("bytes", totalBytes)
                .put("source", source.description)
                .put("completedAt", System.currentTimeMillis())
                .toString()
        )
        AppLog.i("Importer", "Importación completa: ${items.size} archivos, $totalBytes bytes, omitidos=${items.size - pending.size}")
        return Result.Success(items.size, totalBytes, items.size - pending.size)
    }

    private fun isAlreadyCopied(item: Item): Boolean {
        val f = File(destDir, item.rel)
        return f.isFile && f.length() == item.size
    }

    private suspend fun collect(dir: String, out: MutableList<Item>): Boolean {
        coroutineContext.ensureActive()
        val kids = source.list(dir) ?: return false
        for (k in kids) {
            if (k.name == "." || k.name == ".." || k.name.contains('/') || k.name.contains('\\')) {
                AppLog.w("Importer", "Nombre ignorado por seguridad: '${k.name}'")
                continue
            }
            val rel = GamePaths.join(dir, k.name)
            if (k.isDirectory) {
                if (!collect(rel, out)) return false
            } else {
                out += Item(rel, k.size)
            }
        }
        return true
    }

    private fun mb(bytes: Long) = bytes / (1024 * 1024)
}
