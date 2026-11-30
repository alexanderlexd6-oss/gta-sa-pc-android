package com.gtasapc.launcher.verify

import com.gtasapc.launcher.diagnostics.AppLog
import com.gtasapc.launcher.storage.GameFs
import com.gtasapc.launcher.storage.readHead
import java.security.MessageDigest

enum class CheckStatus { OK, MISSING, WRONG_TYPE, TOO_SMALL, BAD_HEADER, EMPTY_DIR, UNREADABLE }

data class CheckResult(
    val requirement: Requirement,
    val status: CheckStatus,
    val actualSize: Long = 0,
    val detail: String = "",
)

data class VerificationReport(
    val sourceDescription: String,
    val results: List<CheckResult>,
    val durationMillis: Long,
    val exeSizeBytes: Long?,
    val exeSha256: String?,
) {
    val failures: List<CheckResult> get() = results.filter { it.status != CheckStatus.OK }
    val criticalFailures: List<CheckResult> get() = failures.filter { it.requirement.severity == Severity.CRITICAL }
    val recommendedFailures: List<CheckResult> get() = failures.filter { it.requirement.severity == Severity.RECOMMENDED }

    /** Sin fallos críticos. No garantiza que un motor concreto pueda ejecutar el juego. */
    val isComplete: Boolean get() = criticalFailures.isEmpty()

    fun toText(): String = buildString {
        appendLine("Verificación de archivos (${results.size} comprobaciones, ${durationMillis} ms)")
        appendLine("Origen: $sourceDescription")
        appendLine("gta_sa.exe: " + (exeSizeBytes?.let { "$it bytes, SHA-256 ${exeSha256 ?: "?"}" } ?: "no encontrado"))
        appendLine(
            if (isComplete) "Resultado: COMPLETO (sin fallos críticos)"
            else "Resultado: INCOMPLETO (${criticalFailures.size} fallos críticos)"
        )
        for (r in criticalFailures) appendLine("  [CRÍTICO] ${describe(r)}")
        for (r in recommendedFailures) appendLine("  [aviso]   ${describe(r)}")
    }

    private fun describe(r: CheckResult): String =
        "${r.requirement.path}: ${r.status}" + if (r.detail.isNotEmpty()) " (${r.detail})" else ""
}

class GameVerifier(private val requirements: List<Requirement> = GameManifest.requirements) {

    fun verify(fs: GameFs): VerificationReport {
        val start = System.currentTimeMillis()
        AppLog.i("Verifier", "Verificando ${requirements.size} elementos en ${fs.description}")
        val results = requirements.map { check(fs, it) }

        val exe = fs.stat(GameRootFinder.EXE_NAME)?.takeIf { !it.isDirectory }
        val hash = exe?.let { sha256(fs, GameRootFinder.EXE_NAME) }

        val report = VerificationReport(fs.description, results, System.currentTimeMillis() - start, exe?.size, hash)
        AppLog.i("Verifier", report.toText().trimEnd())
        return report
    }

    private fun check(fs: GameFs, req: Requirement): CheckResult {
        val entry = fs.stat(req.path) ?: return CheckResult(req, CheckStatus.MISSING)
        return when (req.kind) {
            Kind.DIRECTORY -> {
                if (!entry.isDirectory) return CheckResult(req, CheckStatus.WRONG_TYPE, detail = "es un archivo")
                val kids = fs.list(req.path)
                when {
                    kids == null -> CheckResult(req, CheckStatus.UNREADABLE)
                    kids.isEmpty() -> CheckResult(req, CheckStatus.EMPTY_DIR)
                    else -> CheckResult(req, CheckStatus.OK)
                }
            }
            Kind.FILE -> {
                if (entry.isDirectory) return CheckResult(req, CheckStatus.WRONG_TYPE, detail = "es una carpeta")
                if (entry.size < req.minSize) {
                    return CheckResult(req, CheckStatus.TOO_SMALL, entry.size, "tamaño ${entry.size}, mínimo ${req.minSize}")
                }
                if (req.magic != null) {
                    val magicBytes = req.magic.toByteArray(Charsets.US_ASCII)
                    val head = fs.readHead(req.path, magicBytes.size)
                        ?: return CheckResult(req, CheckStatus.UNREADABLE, entry.size)
                    if (!head.contentEquals(magicBytes)) {
                        return CheckResult(req, CheckStatus.BAD_HEADER, entry.size, "cabecera esperada '${req.magic}'")
                    }
                }
                CheckResult(req, CheckStatus.OK, entry.size)
            }
        }
    }

    private fun sha256(fs: GameFs, path: String): String? = try {
        fs.open(path)?.use { s ->
            val md = MessageDigest.getInstance("SHA-256")
            val buf = ByteArray(256 * 1024)
            while (true) {
                val n = s.read(buf)
                if (n < 0) break
                md.update(buf, 0, n)
            }
            md.digest().joinToString("") { "%02x".format(it) }
        }
    } catch (e: Exception) {
        AppLog.w("Verifier", "No se pudo calcular el hash de $path: ${e.message}")
        null
    }
}
