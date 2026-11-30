package com.gtasapc.launcher.storage

import android.content.Context
import com.gtasapc.launcher.core.AppLog
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.security.MessageDigest

/**
 * Comprueba una carpeta contra el [GameManifest]. No modifica nada y no ejecuta nada del juego.
 * Cancelable (coroutines) y apto para SAF y rutas reales.
 */
class GameVerifier(
    private val manifest: GameManifest,
    private val knownBuilds: KnownBuilds = KnownBuilds.EMPTY
) {

    suspend fun verify(root: GameNode, hashKeyFiles: Boolean = false): VerificationReport =
        withContext(Dispatchers.IO) {
            val started = System.currentTimeMillis()
            val resolver = NodeResolver(root)

            var accessError: String? = null
            try {
                root.listChildren()
            } catch (e: Exception) {
                accessError = "No se puede leer la carpeta raíz: ${e.message}"
                AppLog.e(TAG, accessError, e)
            }

            val results = ArrayList<EntryResult>()
            var exeHash: String? = null
            var buildLabel: String? = null

            if (accessError == null) {
                for (entry in manifest.entries) {
                    currentCoroutineContext().ensureActive()
                    var result = checkEntry(resolver, entry)

                    if (hashKeyFiles && entry.hashContent && result.present && result.foundPath != null) {
                        val node = resolver.find(result.foundPath!!)?.node
                        if (node != null) {
                            try {
                                val hash = sha256(node)
                                result = result.copy(sha256 = hash)
                                exeHash = hash
                                buildLabel = knownBuilds.labelFor(hash)
                            } catch (e: java.io.IOException) {
                                AppLog.w(TAG, "No se pudo calcular el hash de ${entry.id}", e)
                            }
                        }
                    }
                    results += result
                }
            }

            val report = VerificationReport(
                rootDescription = root.name,
                results = results,
                warnings = resolver.errors.toList(),
                buildLabel = buildLabel,
                exeSha256 = exeHash,
                accessError = accessError,
                durationMs = System.currentTimeMillis() - started
            )
            AppLog.i(TAG, report.summaryLine())
            report
        }

    private fun checkEntry(resolver: NodeResolver, entry: ManifestEntry): EntryResult {
        var wrongType: NodeResolver.Resolved? = null

        for (path in entry.paths) {
            val resolved = resolver.find(path) ?: continue
            val node = resolved.node
            val expectDir = entry.kind == EntryKind.DIR
            if (node.isDirectory != expectDir) {
                if (wrongType == null) wrongType = resolved
                continue
            }

            var note: String? = null
            if (!expectDir && entry.minSizeBytes > 0 && node.length < entry.minSizeBytes) {
                note = "tamaño ${node.length} B, se esperaba al menos ${entry.minSizeBytes} B"
            }
            if (expectDir && entry.minChildren > 0) {
                val count = resolver.children(node).size
                if (count < entry.minChildren) {
                    note = "contiene $count elementos, se esperaban al menos ${entry.minChildren}"
                }
            }
            return EntryResult(
                entry = entry,
                status = if (note == null) EntryStatus.FOUND else EntryStatus.SUSPICIOUS,
                foundPath = resolved.actualPath,
                sizeBytes = node.length,
                note = note
            )
        }

        if (wrongType != null) {
            return EntryResult(entry, EntryStatus.WRONG_TYPE, wrongType.actualPath, 0L)
        }
        return EntryResult(entry, EntryStatus.MISSING, null, 0L)
    }

    private suspend fun sha256(node: GameNode): String {
        val digest = MessageDigest.getInstance("SHA-256")
        val buffer = ByteArray(256 * 1024)
        var sinceCheck = 0L
        node.openStream().use { input ->
            while (true) {
                val n = input.read(buffer)
                if (n < 0) break
                digest.update(buffer, 0, n)
                sinceCheck += n
                if (sinceCheck >= 4L * 1024 * 1024) {
                    sinceCheck = 0
                    currentCoroutineContext().ensureActive()
                }
            }
        }
        return digest.digest().joinToString("") { "%02x".format(it) }
    }

    companion object {
        private const val TAG = "GameVerifier"

        fun create(context: Context): GameVerifier =
            GameVerifier(GameManifest.fromAssets(context), KnownBuilds.fromAssets(context))
    }
}
