# Gemini 水印去除 (Gemini Watermark Cleaner)

[English](README.md) · [한국어](README.ko.md) · [日本語](README.ja.md) · **中文** · [Español](README.es.md)

一款适用于 Windows 和 macOS 的桌面应用，用于去除 Gemini 应用生成的图片上可见的星光（sparkle）标志。一次放入多张图片，应用会自动找到每张图片上的标志并干净地去除。

![应用截图](docs/m2_app_compare.png)

## 功能

- **批量处理**：可一次拖入多张图片或整个文件夹（PNG、JPEG、WebP、GIF）。动图 GIF 的帧、速度和颜色保持不变，只修改标志处的像素。
- **自动检测**：能区分原图下载（96px 标志）和从预览中复制的图片（48px 标志），两种都能处理。也支持在 Google Flow 中用 Nano Banana 生成并保存的图片（标志形状不同，离角落更远）；缩放过的图片会尝试其他标志尺寸。在 Gemini 中反复重新生成或编辑导致标志叠了好几层时，即使叠在同一位置，也会一层层去除。没有标志的图片保持不变。
- **干净去除**：标志是叠加上去的半透明白色，因此应用不是在上面涂抹，而是通过计算还原原始像素。结果与加标志之前几乎一样。
- **前后对比**：可用滑块对比，或放大查看标志区域。
- **视频**（MP4、MOV、WebM、MKV）：用整段视频中抽取的帧的平均值找到标志，并从每一帧中去除，声音保持不变。结果保存为 H.264 MP4（MOV 仍为 MOV）。用带水印的图片生成的视频里，原图的小标志常会时隐时现并略微移动，应用会在每一帧重新查找并在出现时去除。处理视频需要 FFmpeg，如果尚未安装，应用会询问是否下载一次（约 20–30 MB，用固定校验和核对）。
- **安全保存**：以 `文件名_clean.扩展名` 保存在原图旁边或你选择的文件夹中。原图不会被修改或覆盖。
- **离线运行**：所有处理都在你的电脑上完成，不会上传任何内容。
- **五种语言**：支持韩语、英语、日语、中文和西班牙语，跟随系统语言。也可以在右上角菜单中切换。

只去除可见的标志。Google 的不可见水印（SynthID）不在处理范围内，会保留在图片中。

## 下载

请从 **[发布页面](https://github.com/choiyoh/watermark_remover/releases/latest)** 下载最新安装包。

| 系统 | 文件 |
| --- | --- |
| Windows（64 位） | `GeminiWatermarkCleaner_<版本>_windows_x64_setup.exe`（或 `.msi`） |
| macOS（Apple Silicon 和 Intel） | `GeminiWatermarkCleaner_<版本>_macos_universal.dmg` |

每次修改的构建也可在 **Actions → app → Artifacts** 中获取。

## 首次启动

应用没有使用付费证书签名，因此首次打开时系统会显示警告。

- **Windows**：出现 SmartScreen 时，点击 **更多信息** → **仍要运行**。
- **macOS**：将应用移到“应用程序”文件夹后打开。如果提示“无法验证开发者”，请前往 **系统设置 → 隐私与安全性**，点击 **仍要打开**。
  - 如果旧版本提示应用“**已损坏**”，请在终端中运行以下命令后重新打开：
    ```sh
    xattr -cr "/Applications/Gemini Watermark Cleaner.app"
    ```

## 使用方法

1. 将图片或文件夹拖到窗口中，或点击 **添加文件**。
2. 列表中会显示每张图片的状态：**已去除**、**无水印** 或 **失败**。
3. 点击图片即可对比前后效果。点击 **放大标志** 可放大查看标志区域。
4. 如有需要，在 **保存位置** 中选择文件夹（默认：与原图相同的文件夹），然后点击 **保存**。

## 工作原理

Gemini 在右下角以 `结果 = α × 255 + (1 − α) × 原图` 的方式混合白色标志。应用已知标志的透明度图（α），找到标志位置后，用 `原图 = (结果 − α × 255) / (1 − α)` 还原。

| 类型 | 标志尺寸 | 距右边和下边 | 不透明度 |
| --- | --- | --- | --- |
| 原图下载 | 96 × 96 px | 64 px | 约 50% |
| 从预览复制 | 48 × 48 px | 96 px | 约 30% |
| Google Flow（Nano Banana，2720 × 1530） | 112 × 112 px 框，更饱满的星形 | 200 px | 约 33% |
| Gemini GIF（640 × 360） | 24 × 24 px | 48 px | 约 30% |
| Gemini 视频（1080 × 1920，其他尺寸按短边等比例） | 72 × 72 px | 144 px | 约 30% |

如果都不符合（例如缩放过的图片），应用会假设右边距和下边距相同，搜索 40 到 200 px 的标志尺寸。

详细分析见 [docs/m0-watermark-analysis.md](docs/m0-watermark-analysis.md)。

## 从源码构建

需要：[Rust](https://rustup.rs)（stable）、Node.js 22。Linux 还需要 `libwebkit2gtk-4.1-dev libsoup-3.0-dev librsvg2-dev`。

```sh
cd app
npm install
npx tauri dev      # 以开发模式运行
npx tauri build    # 构建当前系统的安装包
```

还有一个使用同一引擎的命令行工具：

```sh
cd engine
cargo run --release -- -o out/ image1.png image2.jpg
```

## 目录结构

| 路径 | 内容 |
| --- | --- |
| `app/` | 桌面应用（Tauri 2 + React）。界面文字在 `app/src/i18n.ts` |
| `engine/` | 检测与去除引擎（Rust）及 `gwr` 命令行工具 |
| `assets/` | 标志透明度图 |
| `docs/` | 水印分析资料和截图 |
| `prototype/` | 最初的 Python 原型 |

## 注意事项

- 请仅用于你自己生成的图片，并遵守 Gemini 的服务条款。
- 如果 Gemini 更改了标志的外观或位置，在应用更新之前可能无法检测。
