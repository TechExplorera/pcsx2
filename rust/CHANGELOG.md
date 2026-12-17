# Registro de cambios: migración a Rust (Linux)

Bitácora del fork independiente: qué se cambió, qué falló por el camino y
cómo se corrigió. Rama de trabajo: `claude/happy-pasteur-1i2a60`. El detalle
técnico de cada módulo está en [README.md](README.md).

Estados usados:

- **Implementado**: el código está escrito.
- **Compilado**: compila (localmente y/o en CI).
- **Probado**: tienen tests automáticos que pasan.
- **Verificado**: hay evidencia del comportamiento con el código real de
  PCSX2.
- **Verificado en dispositivo**: probado jugando en hardware real.
- **Pendiente**: falta trabajo o comprobación.

## Resumen

| Commit | Cambio | Estado |
| ------ | ------ | ------ |
| `aca778f` | Audio PipeWire nativo en Rust | Probado (daemon PipeWire sin cabeza) |
| `45c8bde` | Entrada evdev (mandos) en Rust | Probado; pendiente con mandos reales |
| `c6055cd` | GameMode + timer slack del hilo GS | Verificado con gamemoded real; pendiente medir en juegos |
| `abd7fac` | Lector CSO/ZSO en Rust | Verificado contra el lector C++; pendiente con dumps reales |
| `88ef15e` | CI: Linux en Ubuntu 24.04, Windows/macOS manuales | Compilado en CI |
| `06f7d75` | Arreglos para clippy 1.100, toolchain fijado | Compilado en CI |
| `65e5d74` | Include que faltaba en EvdevInputSource | Compilado en CI (run 50022165477 en verde) |
| `bdc7f00` | Lector CHD en Rust | Verificado contra libchdr; CI en verde (run 50037330621); pendiente con dumps reales |
| `9d559cc` | Lector ISO/BIN en Rust (`pread`) | Verificado en dispositivo por el usuario con `.iso`; CI en verde (run 50043315311) |
| `b8e4887` | Este registro de cambios | Documentación |
| `51f958c` | Lector gzip (`.gz`) en Rust | Verificado contra el lector C++; CI en verde (run 50056418510); pendiente con dumps reales |

Verificado en dispositivo por el usuario:

- el AppImage de `65e5d74` ejecuta Resident Evil 4 (ISO) a 60 FPS con Vulkan
  a 3x. Ese build ya llevaba PipeWire, GameMode y timer slack, pero no los
  lectores CHD/ISO en Rust;
- con el lector ISO en Rust (`9d559cc`), el usuario confirmó que sus juegos
  `.iso` funcionan («ok funcionando»).

## Variables para volver al código C++

Si un lector en Rust falla con un juego, se puede volver al original sin
recompilar:

| Variable | Efecto |
| -------- | ------ |
| `PCSX2_RUST_ISO=0` | `.iso`/`.bin`/`.img` con `FlatFileReader` (C++) |
| `PCSX2_RUST_CHD=0` | `.chd` con `ChdFileReader` (libchdr) |
| `PCSX2_RUST_GZ=0` | `.gz` con `GzippedFileReader` (C++) |

GameMode se desactiva en Ajustes > Interfaz (`EnableGameMode`). El backend de
audio y la fuente de entrada evdev se eligen en los ajustes de audio y de
mandos. Para compilar sin nada de Rust: `-DUSE_RUST=OFF`.

## Detalle por commit

### `aca778f` — Audio PipeWire

- **Implementado:** crate `rust/pcsx2-rs` (biblioteca estática con interfaz C
  `pcsx2_rs.h`), `cmake/Pcsx2Rust.cmake` (`cargo build --locked`, opción
  `USE_RUST`, activa por defecto en Linux) y backend `AudioBackend::PipeWire`.
  Soporta de 2.0 a 7.1 canales, `node.latency` y la elección de dispositivo
  de salida.
- **Probado:** 11 tests unitarios y 4 tests contra un daemon PipeWire sin
  cabeza. Además, un harness del `AudioStream` C++ real grabó la salida: el
  tono de 440 Hz llega intacto en todos los modos de expansión.
- **Requisito:** libpipewire 0.3.49 o más nueva.

### `45c8bde` — Mandos por evdev

- **Implementado:** lectura directa de `/dev/input/event*`. Incluye:
  - conexión en caliente con inotify (hasta 32 mandos);
  - ejes normalizados, gatillos, crucetas y vibración (FF_RUMBLE);
  - recuperación tras `SYN_DROPPED`;
  - mapeo automático para mandos que siguen la API de gamepad del kernel.
- Viene desactivado por defecto; se activa en los ajustes de mandos (Qt y
  Big Picture).
- **Probado:** tests unitarios y de decodificación de eventos por pipe.
- **Pendiente:** probar con mandos reales.

### `c6055cd` — Rendimiento: GameMode y timer slack

- **Implementado:**
  - cliente de Feral GameMode cargado con `dlopen` en un hilo aparte;
  - PCSX2 entra en GameMode al iniciar o reanudar y sale al pausar o cerrar;
  - timer slack de 1 ns en el hilo GS, para despertares más precisos del
    limitador de frames.
- **Fallo encontrado:** libgamemode 1.8.1 aborta el proceso entero (aserción
  de libdbus en `dbus_connection_unref(NULL)`) cuando no hay bus de sesión
  D-Bus o su dirección está caducada.
- **Corrección:** antes de cada llamada se comprueba que el bus responde,
  siguiendo la misma búsqueda de dirección que libdbus
  (`DBUS_SESSION_BUS_ADDRESS` o `$XDG_RUNTIME_DIR/bus`). Sin bus, ahora se
  registra un aviso en vez de cerrarse.
- **Verificado:** con un gamemoded real, el estado pasa a 2 al entrar y a 0
  al salir.
- **Pendiente:** medir el efecto dentro de juegos. Cambiar el governor falla
  en el contenedor de pruebas por falta de polkit, lo cual es lo esperado.

### `abd7fac` — Lector CSO/ZSO

- **Implementado:**
  - lectura de CSO v1 y v2, y de ZSO;
  - validación del índice completo al abrir;
  - deflate con `miniz_oxide` y un decodificador LZ4 propio.
- **Fallo encontrado en el C++ original:** con un CSO manipulado,
  `CsoFileReader.cpp:276` escribe 264192 bytes en un buffer de 262144
  (desbordamiento de heap confirmado con AddressSanitizer). El lector Rust
  rechaza ese archivo al abrirlo.
- **Fallos durante el desarrollo:**
  - el C++ devolvía el tamaño de frame completo y el lector Rust no. Se
    corrigió rellenando con ceros y devolviendo el frame entero, que es lo
    que espera `ThreadedFileReader`;
  - errores de compilación en los tests (`unwrap_err` sin `Debug`) y un lint
    de clippy (`manual_is_multiple_of`). Ambos corregidos.
- **Verificado:**
  - salida idéntica byte a byte al lector C++ en imágenes v1 y ZSO generadas;
  - el `ThreadedFileReader` real funciona bajo ASan/UBSan.
- **Nota:** el benchmark de LZ4 salió muy alto (26 GB/s) porque los datos de
  prueba son muy repetitivos. La salida es correcta, pero esa cifra no
  representa juegos reales.

### `88ef15e` — CI: solo Linux

- **Fallo en CI:**
  - Ubuntu 22.04 trae libpipewire 0.3.48 y el crate `pipewire` 0.10 no
    compila con esos headers;
  - fallaron los runs de `c6055cd` y `abd7fac`.
- **Corrección:**
  - AppImage y Debug pasan a `ubuntu-24.04` (PipeWire 1.0.5);
  - clang/lld/llvm 17 se toman de Ubuntu en lugar de apt.llvm.org;
  - `libfuse2` se cambia por `libfuse2t64` y se añade `libclang-dev`;
  - antes de cambiarlo, se comprobó con `apt-get install -s` que todos los
    paquetes existen en 24.04.
- **Cambio pedido:** Windows y macOS ya no se compilan en cada push, solo a
  mano (`workflow_dispatch`).
- **Consecuencia:** el AppImage exige glibc 2.39 o superior (Ubuntu 24.04+,
  Fedora 40+). No arranca en Ubuntu 22.04 ni en Debian 12.
- El Flatpak sigue en 22.04 y sin Rust (`USE_RUST=OFF`).

### `06f7d75` — clippy 1.100

- **Fallo en CI:** todos los tests Rust pasaron, pero clippy 1.100 añadió el
  lint `chunks_exact_to_as_chunks`, que salta en `pipewire.rs:98` y
  `cso.rs:219`.
- **Corrección:**
  - se usa `as_chunks`/`as_chunks_mut`;
  - el CI queda fijado a Rust 1.100.1, para que una versión estable nueva no
    rompa el build sin aviso.
- Se verificó localmente con 1.97 y 1.100.1.

### `65e5d74` — include de fmt

- **Fallo en CI:** `EvdevInputSource.cpp:30: no member named 'format' in
  namespace 'fmt'`. El CI compila sin headers precompilados, y ahí el header
  solo llegaba de forma indirecta.
- **Corrección:** se añade `#include "fmt/format.h"`. Se reprodujo el fallo
  localmente con los flags del CI y se comprobó que el arreglo lo resuelve.
- **Resultado:** el run 50022165477 pasa completo (AppImage, Debug, Flatpak,
  y 2/2 tests C++).
- **Verificación del artefacto:**
  - el AppImage descargado arranca bajo Xvfb y responde a `-help` y
    `-testconfig`;
  - el glibc máximo requerido es 2.39 y no faltan bibliotecas.

### `bdc7f00` — Lector CHD

- **Implementado:**
  - `RustChdFileReader`, sobre el crate `chd` 0.4 (Rust puro, BSD-3);
  - busca el CHD padre en la misma carpeta;
  - toma el tamaño de la TOC (solo pista 1);
  - permite precargar el archivo y sus padres en memoria.
- **Fallos encontrados con los tests:**
  1. **Pánico del crate `chd` con CD corruptos** (`compression/cdrom.rs:203`,
     índice fuera de rango). Con `panic = "abort"` eso habría cerrado PCSX2.
     - Corrección: las llamadas al crate se envuelven en `catch_unwind` y el
       pánico se convierte en error de lectura.
     - Por eso la biblioteca pasa a `panic = "unwind"`. Las funciones
       `extern "C"` siguen abortando en vez de propagar el pánico a C++
       (garantizado desde Rust 1.81).
  2. **Padre con distinto tamaño de hunk:**
     - varios CHD con los mismos datos comparten SHA-1, así que uno con
       hunks de 8 KiB pasaba por padre válido y las lecturas fallaban;
     - tanto libchdr como el crate indexan los hunks del padre con el tamaño
       del hijo;
     - corrección: se descartan los padres con otro tamaño de hunk, y si un
       candidato falla se sigue buscando.
  3. **Errores en mis propios tests:**
     - se suponía un padre concreto cuando cualquiera con el mismo SHA-1
       vale;
     - un benchmark leyó la cabecera de libchdr después de `chd_close`, lo
       que daba cifras basura.
     Ambos corregidos antes de reportar.
- **Hallazgos en código C++ existente (no tocados):**
  - `ThreadedFileReader::CopyBlocks` desborda memoria si se usa un offset de
    datos distinto de 0 con bloques internos de 2448 bytes. Afecta igual a
    libchdr y a Rust. PCSX2 no usa esa combinación con CHD, porque
    `InputIsoFile::Detect` prueba con offset 0.
  - UBSan avisa de un desplazamiento con signo en
    `libchdr_bitstream.c:55`, dentro de libchdr.
- **Verificado:**
  - fixtures de `chdman` 0.264:
    - DVD con lzma/zlib/huff/flac, zlib, zstd, sin compresión, hunks de
      8 KiB y un CHD hijo con su padre;
    - CD con cdlz/cdzl/cdfl y cdzs, de 1 y 2 pistas;
  - miles de imágenes corrompidas o truncadas, sin que ningún pánico escape;
  - 36 de 36 casos de punta a punta, Rust y libchdr bajo ASan/UBSan, con
    bytes idénticos a la imagen original y el mismo número de bloques.
- **Velocidad** (datos sintéticos, en el contenedor): entre 1,9 y 9 veces la
  de libchdr según el códec.
- **Otros cambios:** Rust mínimo 1.89 (lo pide el decodificador zstd del
  crate). ABI 5.

### `9d559cc` — Lector ISO/BIN

- **Implementado:** `RustFlatFileReader` para `.iso`, `.bin`, `.img` y demás
  formatos sin compresión. Lee los mismos trozos de 128 KiB que
  `FlatFileReader`, pero con `pread()` en lugar de `fseek()` + `fread()`.
  ABI 6.
- **Probado:** tests unitarios:
  - trozos completos y último trozo corto;
  - archivo vacío;
  - cancelación de la precarga;
  - archivo que encoge mientras está abierto (da error, no datos viejos).
- **Verificado:** de punta a punta con el `ThreadedFileReader` real bajo
  ASan/UBSan, con bytes idénticos al archivo en las 3 imágenes de prueba.
- **Velocidad:** igual que el C++ dentro del ruido. Sobre un ISO de 1 GiB
  en caché de páginas, ambos dan 680–770 MB/s. No se midió leyendo de un
  disco real en frío.
- **Compilado en CI:** run 50043315311 en verde (AppImage, Debug y Flatpak).
- **Verificado en dispositivo:** el usuario lo usa a diario con sus `.iso` y
  confirmó que funciona.

### `51f958c` — Lector gzip (`.gz`)

- **Implementado:** `RustGzFileReader` y `disc/gz.rs`.
  - Índice de puntos de acceso cada 4 MiB (método zran de Mark Adler), con el
    mismo formato de archivo que `GzippedFileReader`
    (`PCSX2.index.gzip.v1|`, `Access` y `Point` empaquetados).
  - Misma ruta del índice: ajuste `EmuCore/GzipIsoIndexTemplate`.
  - Para eso, la función estática `iso2indexname` de `GzippedFileReader.cpp`
    pasó a ser pública: `GzippedFileReader::GetIndexFileName`. Es el único
    cambio en código C++ existente.
  - El índice se valida antes de usarlo y se reconstruye si falla una
    comprobación o es más viejo que la imagen. Se escribe en un archivo
    temporal que luego se renombra.
  - Las lecturas secuenciales siguen con el stream abierto.
  - zlib en Rust puro con `libz-rs-sys`, sin exportar símbolos C (no choca
    con la zlib de PCSX2).
  - ABI 7.
- **Fallos y correcciones:**
  - Error de préstamo (E0502) en `build_index`: la comprobación de progreso
    se movió antes de rellenar el búfer de entrada.
  - clippy 1.100 (el de CI) pide `as_chunks` en lugar de `chunks_exact`; el
    1.97 local no lo detecta. Corregido antes del commit.
  - Hallazgo en el código C++ existente (no se tocó): `GzippedFileReader`
    guarda en el índice la ventana del primer punto de acceso sin
    inicializar (bytes de memoria del heap). Esa ventana nunca se usa al
    descomprimir, así que no afecta a los datos; el lector Rust escribe
    ceros.
- **Probado:** tests unitarios contra el `gzip` del sistema:
  - lecturas aleatorias y secuenciales;
  - índice guardado y vuelto a cargar;
  - índices corruptos rechazados;
  - errores de apertura y lectura.
- **Verificado:** con el `ThreadedFileReader` real, los dos lectores bajo
  ASan/UBSan, en 4 imágenes generadas (48 MiB con `-1` y `-6`, un tamaño
  impar y una de 5000 bytes), con sectores de 2048 y 2352 bytes:
  - datos idénticos al original en ambos lectores;
  - el lector Rust carga el índice creado por el C++ y viceversa, sin
    reconstruirlo;
  - los índices de ambos son idénticos salvo la ventana del primer punto
    (ver arriba).
- **Velocidad** (imagen de 48 MiB, `-O2`, datos sintéticos): lecturas
  aleatorias de un sector 1.8x el C++; secuenciales 1.5x.
- **Compilado en CI:** run 50056418510 en verde (AppImage, Debug y Flatpak).
- **Pendiente:** prueba con dumps `.gz` reales.

## Cosas que no se hicieron (bloqueadas o descartadas)

- No se compiló `maxcso` (herramienta de terceros clonada para generar
  CSO v2 reales) y no se ejecutó un script de dependencias que saltaba la
  verificación SHA256. El entorno lo bloqueó por seguridad y no se buscó
  otra vía.
- No se abren PRs, issues ni comentarios automáticos contra PCSX2 upstream
  (lo prohíbe `AGENTS.md`). Este fork es independiente.

## Pendiente

- Probar con juegos reales: dumps `.chd`, `.cso`, `.zso` y `.gz`.
- Probar mandos reales con evdev.
- Medir GameMode y el timer slack dentro de juegos.
- Siguientes pasos del roadmap: utilidades de `common/`, SPU2.
