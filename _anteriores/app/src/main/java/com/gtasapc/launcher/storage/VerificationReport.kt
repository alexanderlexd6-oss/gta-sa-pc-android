package com.gtasapc.launcher.storage

enum class EntryStatus {
    FOUND,

    /** Existe pero parece incompleto (tamaño o contenido por debajo del mínimo). No bloquea. */
    SUSPICIOUS,

    MISSING,

    /** Existe, pero es archivo donde se esperaba carpeta o al revés. */
    WRONG_TYPE
}

data class EntryResult(
    val entry: ManifestEntry,
    val status: EntryStatus,
    /** Ruta real encontrada (con las mayúsculas del dispositivo), si existe. */
    val foundPath: String?,
    val sizeBytes: Long,
    val sha256: String? = null,
    val note: String? = null
) {
    val present: Boolean get() = status == EntryStatus.FOUND || status == EntryStatus.SUSPICIOUS
}

data class VerificationReport(
    val rootDescription: String,
    val results: List<EntryResult>,
    val warnings: List<String>,
    /** Si el SHA-256 del ejecutable coincide con known_builds.json. */
    val buildLabel: String?,
    val exeSha256: String?,
    /** No nulo si ni siquiera se pudo leer la carpeta raíz. */
    val accessError: String?,
    val durationMs: Long
) {
    private fun missingOf(level: EntryLevel) =
        results.filter { it.entry.level == level && !it.present }

    val missingRequired: List<EntryResult> get() = missingOf(EntryLevel.REQUIRED)
    val missingRecommended: List<EntryResult> get() = missingOf(EntryLevel.RECOMMENDED)
    val suspicious: List<EntryResult> get() = results.filter { it.status == EntryStatus.SUSPICIOUS }
    val requiredTotal: Int get() = results.count { it.entry.level == EntryLevel.REQUIRED }
    val requiredOk: Int get() = requiredTotal - missingRequired.size

    /** true si no falta nada REQUERIDO y la carpeta se pudo leer. */
    val isComplete: Boolean get() = accessError == null && results.isNotEmpty() && missingRequired.isEmpty()

    fun summaryLine(): String = when {
        accessError != null -> "Verificación: no se pudo leer la carpeta."
        isComplete -> "Verificación: OK ($requiredOk/$requiredTotal requeridos" +
            (if (missingRecommended.isEmpty()) "" else ", faltan ${missingRecommended.size} recomendados") +
            (if (suspicious.isEmpty()) "" else ", ${suspicious.size} sospechosos") + ")"
        else -> "Verificación: INCOMPLETA ($requiredOk/$requiredTotal requeridos; faltan ${missingRequired.size})"
    }

    fun toText(): String = buildString {
        appendLine(summaryLine())
        appendLine("Origen: $rootDescription")
        appendLine("Duración: ${durationMs} ms")
        accessError?.let { appendLine("ERROR DE ACCESO: $it") }
        if (exeSha256 != null) {
            appendLine("gta_sa.exe SHA-256: $exeSha256")
            appendLine("Versión reconocida: ${buildLabel ?: "desconocida (no está en known_builds.json)"}")
        } else {
            appendLine("gta_sa.exe: hash no calculado")
        }
        appendSection("FALTAN (requeridos)", missingRequired)
        appendSection("Faltan (recomendados)", missingRecommended)
        if (suspicious.isNotEmpty()) {
            appendLine()
            appendLine("Sospechosos:")
            suspicious.forEach { appendLine("  - ${it.foundPath}: ${it.note ?: "contenido inesperado"}") }
        }
        if (warnings.isNotEmpty()) {
            appendLine()
            appendLine("Avisos:")
            warnings.forEach { appendLine("  - $it") }
        }
    }.trimEnd()

    private fun StringBuilder.appendSection(title: String, list: List<EntryResult>) {
        if (list.isEmpty()) return
        appendLine()
        appendLine("$title:")
        list.forEach {
            val what = if (it.entry.paths.size > 1) "uno de: " + it.entry.paths.joinToString(", ") else it.entry.paths.first()
            val extra = if (it.status == EntryStatus.WRONG_TYPE) " (existe pero el tipo no coincide)" else ""
            appendLine("  - $what$extra  [${it.entry.description}]")
        }
    }
}
