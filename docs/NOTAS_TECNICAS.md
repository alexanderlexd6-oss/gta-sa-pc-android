# Notas técnicas

## Compatibilidad Android 11 / ARM64

- `minSdk 30` (Android 11), `targetSdk 34`, `compileSdk 34`. Solo `arm64-v8a` en `abiFilters`.
- La app no tiene código nativo todavía; en ejecución, `DeviceCompat` comprueba ARM64, proceso de 64 bits,
  RAM, OpenGL ES y Vulkan y bloquea el inicio si falta ARM64.
- Valores esperados en el dispositivo de pruebas (Snapdragon 710 / Adreno 616 / 4 GB): ARM64 sí, GLES 3.2,
  Vulkan 1.1 — la prueba unitaria `DeviceCompatTest` usa ese perfil. **Los valores reales los dará el diagnóstico del móvil**
  (botón *Compartir diagnóstico*); no se han medido en un dispositivo.
- Almacenamiento en Android 11 (scoped storage):
  - SAF: `ACTION_OPEN_DOCUMENT_TREE` no deja elegir la raíz del almacenamiento, la carpeta `Download` en sí ni `Android/data`; las subcarpetas (p. ej. `Download/MiJuego`) sí.
  - `MANAGE_EXTERNAL_STORAGE` es opcional y solo habilita rutas reales. Es un permiso que Google Play restringe; para
    uso personal/sideload no hay problema.
  - `Android/data/<paquete>/files` (donde importa el launcher) no es legible por otras apps en Android 11.
- `<queries>` en el manifiesto es necesario para que Android 11 deje ver los motores instalados (visibilidad de paquetes).

## Modos de acceso a los archivos

| Modo | Cuándo | Para quién sirve |
|---|---|---|
| `DIRECT_PATH` | Hay "acceso a todos los archivos" y la ruta del árbol SAF se puede convertir (`primary:`/volumen SD) | Motor que use `fopen`/rutas |
| `SAF` | Siempre | Verificación; motor que sepa usar URIs/descriptores |
| `IMPORTED` | Tras importar | Solo motor dentro de este APK |

El verificador y el importador trabajan sobre la interfaz `GameFs`, así que funcionan igual con cualquiera.
Los nombres se resuelven **sin distinguir mayúsculas** (los archivos vienen de Windows). La copia importada conserva
los nombres originales; si el motor exigiera minúsculas, habrá que normalizar (pendiente, depende del motor).

## Verificación (`verify/GameManifest.kt`)

La lista de archivos esperados está escrita desde el conocimiento general de la estructura de GTA SA PC y **no se ha
contrastado con una instalación real**. Los elementos `CRITICAL` son los que cualquier instalación completa debería
tener (ejecutable, los `.img` con cabecera `VER2`, `data/*.dat|ide|cfg` principales). Si una versión legítima falla,
se corrige en esa lista: es solo datos. El informe incluye tamaño y SHA-256 de `gta_sa.exe`; **no hay tabla de versiones
conocidas** (no se inventan hashes): con el diagnóstico de varias copias reales se puede construir.
"COMPLETO" significa "sin fallos críticos", no "garantizado para un motor concreto".

## Contrato con el motor (v1, borrador)

No hay motor. Para cuando exista, el launcher define dos vías:

1. **App externa**: una `Activity` con
   `action=com.gtasapc.engine.LAUNCH`, `category=com.gtasapc.engine.ENGINE` y
   `<meta-data com.gtasapc.engine.API_VERSION=1>`. El launcher la lanza con:
   - `data` = URI del árbol SAF + permiso de lectura (`FLAG_GRANT_READ_URI_PERMISSION|PREFIX`)
   - extras: `ROOT_SUBPATH`, `ACCESS_MODE`, `GAME_DIR` (si hay ruta real), `CONFIG_JSON`, `CONTROLS_JSON`
     (nombres completos en `ExternalIntentEngine`).
2. **En proceso**: implementar `GameEngine` y llamar a `EngineRegistry.register(...)` (p. ej. un módulo con
   librería nativa arm64). Podrá usar también la copia `IMPORTED`.

Resultado `HandedOff` = "se entregó el control", **no** "el juego se está ejecutando".
Este contrato es una propuesta mía; cuando se elija un motor real, se adaptará a lo que ese motor necesite.

## Controles (`controls/`)

Las 20 acciones y las insignias salen de `docs/controles_referencia.png`: ○ Disparar, □ Saltar, ✕ Correr, △ Entrar,
✕ Acelerar, □ Frenar, △ Salir. Como ✕/□/△ se repiten, cada acción tiene un `InputContext` (a pie / vehículo / cualquiera):
esa asignación de contexto es mi interpretación y es editable. Los botones usan el mapeo estándar de Android
(A=✕, B=○, X=□, Y=△). La posición y el aspecto de los iconos táctiles es diseño visual y no está incluido.

## Configuración (`config/GameConfig.kt`)

JSON versionado en `files/config/`, escritura atómica, archivos corruptos apartados como `*.corrupt-<fecha>`.
Los valores por defecto según RAM (≤4,6 GB: escala 70 %, 30 FPS, distancia 50 %, presupuesto ≈30 % de la RAM) son
**heurísticas sin medir**; hay que ajustarlas con un motor real.

## Límites conocidos

- Sin compilar en este entorno (ver README). Esperar posibles errores de compilación menores en la primera ejecución del CI.
- La importación corre en la corrutina de la Activity: si Android mata el proceso en segundo plano se interrumpe
  (es reanudable: se omiten los archivos ya copiados). Un servicio en primer plano sería la mejora natural.
- `Iniciar` verifica de nuevo todo el árbol por SAF (unos segundos).
- Sin firma de release: solo APK debug.

## Copias verificadas en dispositivo real

- Motorola One Fusion, Android 11: copia limpia con `gta_sa.exe` de 14 383 616 bytes,
  SHA-256 `a559aa772fd136379155efa71f00c47aad34bbfeae6196b0fe1047d0645cbd26`. Pasa la verificación sin fallos críticos.
  (Se retiraron del manifiesto `models/generic.txd` y `models/pedprops.txd`: no existen en esa copia, eran suposiciones mías.)
- Dispositivo: RAM 3708 MB, OpenGL ES 3.2, Vulkan 1.1, ARM64, acceso directo por ruta disponible.
