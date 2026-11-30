# Motor nativo (esqueleto)

Motor en **Rust** para ejecutar GTA San Andreas (PC) de forma nativa en Android ARM64, con **wgpu**:
Vulkan y, si no hay, OpenGL ES (pensado para gamas bajas).

## Qué hace hoy (y qué NO)

Hace:
- Abre una ventana (NativeActivity) e inicializa la GPU; registra qué backend y adaptador se usó.
- Recibe del launcher la carpeta del juego y la configuración técnica (contrato v1).
- Lee los directorios de `gta3.img`, `gta_int.img`, `player.img` y `anim.img` (formato IMG v2): cuenta modelos, texturas, colisiones…
- Lee una muestra de texturas (TXD) de `gta3.img` y muestra: formatos (DXT1/DXT3/DXT5, 8888…), tamaño máximo, mipmaps y una estimación de memoria. Solo metadatos; aún no decodifica píxeles.
- Detecta copias truncadas (entradas fuera del archivo) o dañadas.
- Escribe un registro en `/storage/emulated/0/GTASA-engine-logs/engine.log`.

**No hace todavía:** no carga ni dibuja ningún modelo, textura ni mapa; no hay jugabilidad, audio ni controles.

## Pantalla de estado

El motor muestra **texto en pantalla** (GPU usada, permiso de archivos, carpeta, nº de entradas de cada `.img`, problemas)
sobre un fondo de color: **verde** = datos base legibles · **rojo** = faltan archivos o están dañados ·
**amarillo** = falta el permiso de archivos · **gris** = no se encontró el juego.

La carpeta del juego se busca por orden: la que pasa el launcher → la última que se leyó bien (recordada) → búsqueda en
`/storage/emulated/0` hasta 2 niveles. Si falta el permiso "acceso a todos los archivos", el propio motor **abre Ajustes**
para concederlo y se actualiza al volver. Así también funciona abriéndolo desde su icono.

## Compilar

El workflow `.github/workflows/engine-build.yml` hace todo en GitHub: tests, `cargo ndk`, APK. El artefacto es
`gtasa-engine-debug-apk`. Las pruebas de lógica pura (IMG, análisis, rutas) también corren en local con `cargo test --lib`.

## Usar con el launcher

1. Instala el APK del motor y ábrelo: si le falta el permiso de archivos, te lleva a Ajustes para concederlo.
2. En el launcher, **Elegir app del motor → (ninguna)** (si no, tiene prioridad la app que elegiste, p. ej. SanAndreasUnity).
3. **Iniciar**. El launcher detecta este motor por su contrato y le pasa carpeta y configuración.

## Estado de verificación

Probado localmente (38 pruebas): lector IMG, lector de TXD (incluye robustez ante archivos corruptos), informe de texturas, análisis y búsqueda de carpeta, conversión de URIs, texto en pantalla y contenido de la pantalla de estado. **El lector de TXD está escrito según mi conocimiento del formato RenderWare y probado solo con archivos sintéticos: lo que muestre con tus archivos reales es su primera verificación.**
La capa Android (`src/android/`) compiló en el CI y arrancó en un Motorola One Fusion; la pantalla de texto y el pedido de permiso (JNI) son nuevos y aún sin probar en el móvil.

## Ruta hacia el juego (resumen)

1. ✅ Ventana + GPU + lectura de la carpeta y los IMG
2. 🔄 Leer TXD (metadatos hechos, verificar con datos reales) → decodificar píxeles; leer DFF (modelos); dibujar un modelo
3. Mapa: IDE/IPL, carga por zonas
4. Memoria para gamas bajas: texturas comprimidas y reducidas, presupuesto de memoria, distancia de dibujado
5. Entrada (hoja de controles), audio, lógica del juego
