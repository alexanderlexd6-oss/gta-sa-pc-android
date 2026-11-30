# Motor nativo (esqueleto)

Motor en **Rust** para ejecutar GTA San Andreas (PC) de forma nativa en Android ARM64, con **wgpu**:
Vulkan y, si no hay, OpenGL ES (pensado para gamas bajas).

## Qué hace hoy (y qué NO)

Hace:
- Abre una ventana (NativeActivity) e inicializa la GPU; registra qué backend y adaptador se usó.
- Recibe del launcher la carpeta del juego y la configuración técnica (contrato v1).
- Lee los directorios de `gta3.img`, `gta_int.img`, `player.img` y `anim.img` (formato IMG v2): cuenta modelos, texturas, colisiones…
- Detecta copias truncadas (entradas fuera del archivo) o dañadas.
- Escribe un registro en `/storage/emulated/0/GTASA-engine-logs/engine.log`.

**No hace todavía:** no carga ni dibuja ningún modelo, textura ni mapa; no hay jugabilidad, audio ni controles.
La pantalla es solo un color de estado: **gris** = no vino ruta del launcher · **amarillo** = falta el permiso de
"acceso a todos los archivos" para esta app · **rojo** = faltan archivos o están dañados · **verde** = datos base legibles.

## Compilar

El workflow `.github/workflows/engine-build.yml` hace todo en GitHub: tests, `cargo ndk`, APK. El artefacto es
`gtasa-engine-debug-apk`. Las pruebas de lógica pura (IMG, análisis, rutas) también corren en local con `cargo test --lib`.

## Usar con el launcher

1. Instala el APK del motor y concédele **Ajustes → Apps → GTA SA Engine → Acceso a todos los archivos**.
2. En el launcher, **Elegir app del motor → (ninguna)** (si no, tiene prioridad la app que elegiste, p. ej. SanAndreasUnity).
3. **Iniciar**. El launcher detecta este motor por su contrato y le pasa carpeta y configuración.

## Estado de verificación

Probado localmente: lector IMG, análisis de carpeta, conversión de URIs (16 pruebas).
**Sin compilar aún:** la capa Android (`src/android/`, winit + wgpu + JNI); la primera ejecución del CI dirá si compila.

## Ruta hacia el juego (resumen)

1. ✅ Ventana + GPU + lectura de la carpeta y los IMG
2. Leer TXD (texturas) y DFF (modelos); dibujar un modelo
3. Mapa: IDE/IPL, carga por zonas
4. Memoria para gamas bajas: texturas comprimidas y reducidas, presupuesto de memoria, distancia de dibujado
5. Entrada (hoja de controles), audio, lógica del juego
