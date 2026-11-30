# GTA SA PC Android — Launcher

Launcher para Android que permite **seleccionar la carpeta de una copia legal de GTA San Andreas (PC)**,
verificarla, prepararla y entregarla a un **motor compatible con Android que todavía no existe en este proyecto**.

- No incluye ningún archivo original del juego (el `.gitignore` bloquea `*.img`, `*.exe`, etc.).
- No incluye ni simula ningún motor. Si no hay motor conectado, **Iniciar** lo dice y no hace nada más.
- No es un emulador de Windows.
- Interfaz = solo lo mínimo para operar. El diseño visual queda para después.

## Estado de esta primera versión (0.1.0)

| Función | Estado |
|---|---|
| Selección de carpeta (Storage Access Framework, permiso persistente) | Implementado |
| Detección automática de la raíz si eliges una carpeta padre (hasta 2 niveles) | Implementado |
| Verificación: existencia, tipo, tamaño mínimo, cabecera `VER2` de los `.img`, SHA-256 de `gta_sa.exe` | Implementado |
| Acceso por ruta real (permiso "acceso a todos los archivos") o por SAF | Implementado |
| Importación a almacenamiento de la app (reanudable, cancelable, comprueba espacio y tamaños) | Implementado |
| Configuración técnica (API gráfica, escala, FPS, memoria, audio, idioma…) con valores por RAM | Implementado |
| Controles: las 20 acciones de `docs/controles_referencia.png` y mapeo de mando ○ □ ✕ △ por contexto | Implementado |
| Detección de motores externos + contrato de inicio v1 (borrador) | Implementado |
| Registro a archivo con rotación, manejador de fallos, informe de diagnóstico compartible | Implementado |
| Tests unitarios (verificador, importador, config, controles, compatibilidad, rutas) | Escritos |
| **Motor que ejecute el juego** | **No existe** |

**Importante:** este código se escribió sin poder compilarlo en el entorno de desarrollo (sin red ni Android SDK).
La primera compilación en GitHub Actions es la prueba real; si falla, el log dirá la línea exacta.

## Compilar desde Android (sin PC)

1. Crea un repositorio en GitHub y sube el contenido de esta carpeta (desde el móvil: app de GitHub o
   github.com en el navegador → *Add file → Upload files*; también sirve Termux con `git`).
2. En la rama `main`, el workflow `.github/workflows/android-build.yml` se ejecuta solo:
   corre los tests y construye el APK debug.
3. Pestaña **Actions → (última ejecución) → Artifacts → `gta-sa-pc-android-debug-apk`**: descarga el zip,
   extrae `app-debug.apk` e instálalo (permite "instalar apps desconocidas" para tu navegador/gestor de archivos).

No hay `gradlew` en el repositorio (no se pudo generar sin red); el workflow usa Gradle 8.9 directamente.
Para compilar en local o en Termux, instala Gradle ≥ 8.7, JDK 17 y el Android SDK 34 y ejecuta `gradle :app:assembleDebug`.

## Uso en el Motorola One Fusion (Android 11)

1. Copia tu juego a una **carpeta propia** del almacenamiento, p. ej. `/sdcard/GTASA`.
   Android 11 **no permite** elegir la raíz del almacenamiento, `Download` ni `Android/data` en el selector.
2. **Seleccionar carpeta del juego** → se verifica automáticamente.
3. (Opcional) **Permiso de acceso a archivos**: activa "Permitir gestionar todos los archivos" para que el motor pueda
   usar rutas reales. Sin él, el launcher solo ve el juego vía SAF.
4. (Opcional) **Importar**: copia el juego a la carpeta privada de la app (~5 GB; comprueba espacio libre).
   Ojo: en Android 11 una app externa **no puede leer** esa carpeta; sirve solo para un motor integrado en este mismo APK.
5. **Configuración técnica y controles**, **Ver registro**, **Compartir diagnóstico**.
6. **Iniciar**: comprueba dispositivo, carpeta, archivos y motor. Hoy responderá `NO_ENGINE`.

## Estructura

```
app/src/main/java/com/gtasapc/launcher/
  LauncherApp.kt          arranque: logs + manejador de fallos
  storage/                GameFs (SAF / ruta real / subcarpeta), selección persistida, resolución del modo de acceso
  verify/                 manifiesto de archivos, verificador, buscador de raíz
  importer/               copia reanudable al almacenamiento de la app
  config/                 GameConfig (JSON versionado, rangos saneados), JSON atómico
  controls/               ControlAction (hoja de controles), ControlBindings, validación de conflictos
  compat/                 DeviceInfo / reglas de compatibilidad (ARM64, Android 11, RAM, GLES, Vulkan)
  engine/                 GameEngine, EngineRegistry, ExternalIntentEngine, LaunchCoordinator
  diagnostics/            AppLog (rotación), DiagnosticReport
  ui/                     MainActivity, ConfigActivity (mínimas, sin diseño)
docs/                     NOTAS_TECNICAS.md, controles_referencia.png
```

Detalles técnicos, decisiones y límites conocidos: [`docs/NOTAS_TECNICAS.md`](docs/NOTAS_TECNICAS.md).
