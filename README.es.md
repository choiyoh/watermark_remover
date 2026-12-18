# Eliminador de marca de agua de Gemini (Gemini Watermark Cleaner)

[English](README.md) · [한국어](README.ko.md) · [日本語](README.ja.md) · [中文](README.zh-CN.md) · **Español**

Aplicación de escritorio para Windows y macOS que elimina el logotipo de destello visible en las imágenes creadas con la app de Gemini. Añade muchas imágenes a la vez; la app encuentra el logotipo en cada una y lo elimina de forma limpia.

![Captura de la app](docs/m2_app_compare.png)

## Funciones

- **Procesamiento por lotes**: arrastra muchas imágenes o carpetas completas a la vez (PNG, JPEG, WebP, GIF). En los GIF animados se conservan los fotogramas, la velocidad y los colores; solo cambian los píxeles del logotipo.
- **Detección automática**: distingue la descarga original (logotipo de 96 px) de una copia tomada de la vista previa (logotipo de 48 px) y procesa ambas. También funciona con imágenes de Nano Banana guardadas desde Google Flow (un logotipo con otra forma y más alejado de la esquina), y en imágenes redimensionadas busca otros tamaños de logotipo. Si el logotipo quedó estampado varias veces (pasa al regenerar o editar repetidamente en Gemini), aunque estén superpuestos, se quitan capa por capa. Las imágenes sin logotipo no se tocan.
- **Eliminación limpia**: el logotipo es un blanco semitransparente superpuesto, así que la app recalcula los píxeles originales en lugar de pintar encima. El resultado es casi idéntico a la imagen antes del logotipo.
- **Comparación antes/después**: compara con un control deslizante o amplía la zona del logotipo.
- **Vídeos** (MP4, MOV, WebM, MKV): el logotipo se busca en el promedio de fotogramas de todo el vídeo y se quita de cada fotograma; el sonido se conserva. El resultado se guarda como MP4 H.264 (MOV sigue siendo MOV). Los vídeos creados a partir de una imagen que ya tenía marca de agua suelen mostrar también ese logotipo más pequeño, que aparece, desaparece y se desplaza; se busca de nuevo en cada fotograma y se quita donde se ve. Los vídeos necesitan FFmpeg: si no está instalado, la app ofrece descargarlo una vez (unos 20–30 MB, verificado con una suma de comprobación fija).
- **Guardado seguro**: guarda `nombre_clean.ext` junto al original o en la carpeta que elijas. Los originales nunca se modifican ni se sobrescriben.
- **Sin conexión**: todo se procesa en tu ordenador. No se sube nada.
- **Cinco idiomas**: coreano, inglés, japonés, chino y español, según el idioma del sistema. También puedes cambiarlo en el menú de arriba a la derecha.

Solo se elimina el logotipo visible. La marca de agua invisible de Google (SynthID) queda fuera del alcance y permanece en la imagen.

## Descarga

Descarga el instalador más reciente en la **[página de versiones (Releases)](https://github.com/choiyoh/watermark_remover/releases/latest)**.

| Sistema | Archivo |
| --- | --- |
| Windows (64 bits) | `GeminiWatermarkCleaner_<versión>_windows_x64_setup.exe` (o `.msi`) |
| macOS (Apple Silicon e Intel) | `GeminiWatermarkCleaner_<versión>_macos_universal.dmg` |

Las compilaciones de cada cambio también están en **Actions → app → Artifacts**.

## Primer inicio

La app no está firmada con un certificado de pago, así que el sistema muestra una advertencia la primera vez.

- **Windows**: si aparece SmartScreen, haz clic en **Más información** → **Ejecutar de todas formas**.
- **macOS**: mueve la app a Aplicaciones y ábrela. Si dice que no se puede verificar el desarrollador, ve a **Ajustes del Sistema → Privacidad y seguridad** y haz clic en **Abrir igualmente**.
  - Si una versión antigua dice que la app **está dañada**, ejecuta esto en Terminal y vuelve a abrirla:
    ```sh
    xattr -cr "/Applications/Gemini Watermark Cleaner.app"
    ```

## Cómo se usa

1. Arrastra imágenes o carpetas a la ventana, o haz clic en **Añadir archivos**.
2. La lista muestra el estado de cada imagen: **Eliminada**, **Sin marca de agua** o **Error**.
3. Haz clic en una imagen para comparar antes y después. **Ampliar logotipo** muestra la zona del logotipo aumentada.
4. Si quieres, elige la carpeta en **Guardar en** (por defecto, la misma carpeta que el original) y haz clic en **Guardar**.

## Cómo funciona

Gemini mezcla un logotipo blanco en la esquina inferior derecha: `resultado = α × 255 + (1 − α) × original`. La app conoce el mapa de transparencia del logotipo (α), encuentra dónde está y calcula `original = (resultado − α × 255) / (1 − α)`.

| Tipo | Tamaño del logotipo | Margen derecho e inferior | Opacidad |
| --- | --- | --- | --- |
| Descarga original | 96 × 96 px | 64 px | aprox. 50 % |
| Copia de la vista previa | 48 × 48 px | 96 px | aprox. 30 % |
| Google Flow (Nano Banana, 2720 × 1530) | caja de 112 × 112 px, estrella más gruesa | 200 px | aprox. 33 % |
| GIF de Gemini (640 × 360) | 24 × 24 px | 48 px | aprox. 30 % |
| Vídeo de Gemini (1080 × 1920; otros tamaños escalan con el lado corto) | 72 × 72 px | 144 px | aprox. 30 % |

Si ninguno encaja (por ejemplo, una imagen redimensionada), la app busca tamaños de logotipo de 40 a 200 px con el mismo margen derecho e inferior.

El análisis detallado está en [docs/m0-watermark-analysis.md](docs/m0-watermark-analysis.md).

## Compilar desde el código fuente

Requisitos: [Rust](https://rustup.rs) (stable) y Node.js 22. En Linux también `libwebkit2gtk-4.1-dev libsoup-3.0-dev librsvg2-dev`.

```sh
cd app
npm install
npx tauri dev      # ejecutar en modo desarrollo
npx tauri build    # crear un instalador para este sistema
```

También hay una herramienta de línea de comandos que usa el mismo motor:

```sh
cd engine
cargo run --release -- -o out/ image1.png image2.jpg
```

## Estructura del proyecto

| Ruta | Contenido |
| --- | --- |
| `app/` | App de escritorio (Tauri 2 + React). Los textos de la interfaz están en `app/src/i18n.ts` |
| `engine/` | Motor de detección y eliminación (Rust) y la herramienta `gwr` |
| `assets/` | Mapas de transparencia del logotipo |
| `docs/` | Análisis de la marca de agua y capturas |
| `prototype/` | Primer prototipo en Python |

## Notas

- Úsala solo con imágenes que hayas creado tú y respeta las condiciones de servicio de Gemini.
- Si Gemini cambia el aspecto o la posición del logotipo, la detección puede dejar de funcionar hasta que se actualice la app.
