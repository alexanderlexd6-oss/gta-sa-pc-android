package com.gtasapc.launcher.verify

enum class Severity { CRITICAL, RECOMMENDED }
enum class Kind { FILE, DIRECTORY }

/**
 * @param minSize tamaño mínimo (bytes) para archivos; detecta copias truncadas.
 * @param magic cabecera ASCII esperada al inicio del archivo (p. ej. "VER2" en los .img de SA).
 */
data class Requirement(
    val path: String,
    val kind: Kind,
    val severity: Severity,
    val minSize: Long = 1,
    val magic: String? = null,
    val note: String = "",
)

/**
 * Lista de archivos esperados en una instalación de GTA San Andreas de PC.
 *
 * IMPORTANTE: esta lista está escrita a partir del conocimiento general de la estructura del juego y
 * NO se ha contrastado contra una instalación real en este entorno. Los elementos CRITICAL son los que
 * cualquier instalación completa debería tener; si alguna versión legítima falla, ajusta aquí (es solo datos).
 */
object GameManifest {
    private const val MB = 1024L * 1024L

    private fun file(path: String, sev: Severity = Severity.CRITICAL, minSize: Long = 1, magic: String? = null, note: String = "") =
        Requirement(path, Kind.FILE, sev, minSize, magic, note)

    private fun dir(path: String, sev: Severity = Severity.RECOMMENDED, note: String = "") =
        Requirement(path, Kind.DIRECTORY, sev, note = note)

    val requirements: List<Requirement> = listOf(
        file("gta_sa.exe", minSize = MB, note = "Ejecutable original; sirve para identificar la versión"),

        // Archivos de recursos (formato IMG versión 2, cabecera "VER2")
        file("models/gta3.img", minSize = 100 * MB, magic = "VER2"),
        file("models/gta_int.img", minSize = MB, magic = "VER2"),
        file("models/player.img", minSize = 1, magic = "VER2"),
        file("anim/anim.img", minSize = 1, magic = "VER2"),
        file("models/cutscene.img", Severity.RECOMMENDED, minSize = 1, magic = "VER2", note = "Escenas de vídeo del motor"),

        // Datos principales
        file("data/gta.dat"),
        file("data/default.dat"),
        file("data/handling.cfg"),
        file("data/vehicles.ide"),
        file("data/peds.ide"),
        file("data/object.dat"),
        file("data/weapon.dat"),
        file("data/timecyc.dat"),
        file("data/popcycle.dat"),
        file("data/carcols.dat"),
        file("data/surfinfo.dat"),
        file("data/ped.dat", Severity.RECOMMENDED),
        file("data/pedstats.dat", Severity.RECOMMENDED),
        file("data/water.dat", Severity.RECOMMENDED),
        file("data/fonts.dat", Severity.RECOMMENDED),
        file("data/animgrp.dat", Severity.RECOMMENDED),
        dir("data/maps"),

        // Texturas y colisiones generales
        file("models/generic.txd", Severity.RECOMMENDED),
        file("models/fonts.txd", Severity.RECOMMENDED),
        file("models/particle.txd", Severity.RECOMMENDED),
        file("models/pedprops.txd", Severity.RECOMMENDED),
        dir("models/coll"),

        // Audio, textos y vídeo
        dir("audio/CONFIG"),
        dir("audio/SFX"),
        dir("audio/streams", note = "Emisoras de radio"),
        dir("text"),
        dir("movies"),
    )
}
