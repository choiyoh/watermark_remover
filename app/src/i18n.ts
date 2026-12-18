// UI strings in five languages. The language follows the device (OS) setting
// and can be changed in the toolbar; the choice is remembered on this device.
import { createContext, useContext } from "react";

export const LANGS = ["ko", "en", "ja", "zh", "es"] as const;
export type Lang = (typeof LANGS)[number];

export const LANG_NAMES: Record<Lang, string> = {
  ko: "한국어",
  en: "English",
  ja: "日本語",
  zh: "中文",
  es: "Español",
};

const ko = {
  appTitle: "제미나이 워터마크 제거",
  addFiles: "파일 추가",
  clearList: "목록 비우기",
  saveTo: "저장 위치",
  sameFolder: "원본과 같은 폴더",
  resetFolder: "기본으로",
  saving: "저장 중…",
  saveN: (n: number) => `${n}개 저장`,
  saveAll: "모두 저장",
  dropTitle: "이미지·영상이나 폴더를 여기에 끌어다 놓으세요",
  dropHint: "PNG, JPEG, WebP, GIF, MP4, MOV · 여러 개 한꺼번에 가능 · 원본은 바뀌지 않아요",
  chooseFiles: "파일 선택",
  imagesFilter: "이미지·영상",
  summary: (c: Counts) =>
    [
      `${c.total}개`,
      `제거 ${c.done}`,
      `없음 ${c.clean}`,
      c.error && `실패 ${c.error}`,
      c.waiting && `처리 중 ${c.waiting}`,
      c.saved && `저장 ${c.saved}`,
    ],
  status: { waiting: "처리 중", done: "제거됨", clean: "워터마크 없음", error: "실패" },
  saved: "저장됨",
  removeFromList: "목록에서 빼기",
  variant: { original: "원본 다운로드 워터마크", "preview-copy": "미리보기 복사본 워터마크", flow: "Google Flow 워터마크", gif: "GIF 워터마크", video: "영상 워터마크" },
  savedAt: (p: string) => `저장: ${p}`,
  full: "전체",
  zoom: "로고 확대",
  noWatermark: "이 파일에서는 제미나이 워터마크를 찾지 못했어요. 저장하지 않아요.",
  videoNote: "영상 가운데 장면으로 미리 보여 드려요. 저장하면 영상 전체에서 지워요.",
  ffmpegNeeded: "영상을 처리하려면 영상 도구(FFmpeg, 약 20–30MB)를 한 번 내려받아야 해요.",
  ffmpegInstall: "내려받기",
  ffmpegInstalling: (pct: number) => `내려받는 중… ${pct}%`,
  ffmpegFailed: "영상 도구를 내려받지 못했어요",
  errFfmpegMissing: "영상 도구(FFmpeg)가 필요해요",
  before: "원본",
  after: "결과",
  beforeZoom: "원본 확대",
  afterZoom: "결과 확대",
  compareLabel: "원본과 결과 비교",
  errOpen: "파일을 열 수 없어요",
  errNoWatermark: "워터마크가 없어서 저장하지 않았어요",
  errSave: "저장하지 못했어요",
  language: "언어",
};

type Counts = { total: number; done: number; clean: number; error: number; waiting: number; saved: number };
export type Strings = typeof ko;

const en: Strings = {
  appTitle: "Gemini Watermark Cleaner",
  addFiles: "Add files",
  clearList: "Clear list",
  saveTo: "Save to",
  sameFolder: "Same folder as original",
  resetFolder: "Reset",
  saving: "Saving…",
  saveN: (n) => `Save ${n} ${n === 1 ? "file" : "files"}`,
  saveAll: "Save all",
  dropTitle: "Drop images, videos or folders here",
  dropHint: "PNG, JPEG, WebP, GIF, MP4, MOV · Many at once · Originals are never changed",
  chooseFiles: "Choose files",
  imagesFilter: "Images and videos",
  summary: (c) => [
    `${c.total} ${c.total === 1 ? "file" : "files"}`,
    `${c.done} removed`,
    `${c.clean} none`,
    c.error && `${c.error} failed`,
    c.waiting && `${c.waiting} processing`,
    c.saved && `${c.saved} saved`,
  ],
  status: { waiting: "Processing", done: "Removed", clean: "No watermark", error: "Failed" },
  saved: "Saved",
  removeFromList: "Remove from list",
  variant: { original: "Original download watermark", "preview-copy": "Preview copy watermark", flow: "Google Flow watermark", gif: "GIF watermark", video: "Video watermark" },
  savedAt: (p) => `Saved: ${p}`,
  full: "Full",
  zoom: "Logo close-up",
  noWatermark: "No Gemini watermark was found in this file. It will not be saved.",
  videoNote: "Previewing a frame from the middle of the video. Saving cleans the whole video.",
  ffmpegNeeded: "Videos need a video tool (FFmpeg, about 20–30 MB), downloaded once.",
  ffmpegInstall: "Download",
  ffmpegInstalling: (pct) => `Downloading… ${pct}%`,
  ffmpegFailed: "Could not download the video tool",
  errFfmpegMissing: "The video tool (FFmpeg) is needed",
  before: "Before",
  after: "After",
  beforeZoom: "Before, close-up",
  afterZoom: "After, close-up",
  compareLabel: "Compare before and after",
  errOpen: "Could not open the file",
  errNoWatermark: "Not saved because there is no watermark",
  errSave: "Could not save",
  language: "Language",
};

const ja: Strings = {
  appTitle: "Gemini 透かし除去",
  addFiles: "ファイルを追加",
  clearList: "リストを空にする",
  saveTo: "保存先",
  sameFolder: "元の画像と同じフォルダ",
  resetFolder: "元に戻す",
  saving: "保存中…",
  saveN: (n) => `${n}件を保存`,
  saveAll: "すべて保存",
  dropTitle: "画像・動画やフォルダをここにドロップしてください",
  dropHint: "PNG、JPEG、WebP、GIF、MP4、MOV · 複数まとめて可能 · 元のファイルは変更されません",
  chooseFiles: "ファイルを選択",
  imagesFilter: "画像・動画",
  summary: (c) => [
    `${c.total}件`,
    `除去 ${c.done}`,
    `なし ${c.clean}`,
    c.error && `失敗 ${c.error}`,
    c.waiting && `処理中 ${c.waiting}`,
    c.saved && `保存 ${c.saved}`,
  ],
  status: { waiting: "処理中", done: "除去済み", clean: "透かしなし", error: "失敗" },
  saved: "保存済み",
  removeFromList: "リストから外す",
  variant: { original: "オリジナルダウンロードの透かし", "preview-copy": "プレビューコピーの透かし", flow: "Google Flow の透かし", gif: "GIF の透かし", video: "動画の透かし" },
  savedAt: (p) => `保存先: ${p}`,
  full: "全体",
  zoom: "ロゴを拡大",
  noWatermark: "このファイルには Gemini の透かしが見つかりませんでした。保存しません。",
  videoNote: "動画の中ほどの場面でプレビューしています。保存すると動画全体から除去します。",
  ffmpegNeeded: "動画の処理には動画ツール（FFmpeg、約 20〜30MB）を一度ダウンロードする必要があります。",
  ffmpegInstall: "ダウンロード",
  ffmpegInstalling: (pct) => `ダウンロード中… ${pct}%`,
  ffmpegFailed: "動画ツールをダウンロードできませんでした",
  errFfmpegMissing: "動画ツール（FFmpeg）が必要です",
  before: "元の画像",
  after: "結果",
  beforeZoom: "元の画像（拡大）",
  afterZoom: "結果（拡大）",
  compareLabel: "元の画像と結果を比較",
  errOpen: "ファイルを開けませんでした",
  errNoWatermark: "透かしがないため保存しませんでした",
  errSave: "保存できませんでした",
  language: "言語",
};

const zh: Strings = {
  appTitle: "Gemini 水印去除",
  addFiles: "添加文件",
  clearList: "清空列表",
  saveTo: "保存位置",
  sameFolder: "与原图相同的文件夹",
  resetFolder: "恢复默认",
  saving: "正在保存…",
  saveN: (n) => `保存 ${n} 个`,
  saveAll: "全部保存",
  dropTitle: "将图片、视频或文件夹拖到这里",
  dropHint: "PNG、JPEG、WebP、GIF、MP4、MOV · 可一次添加多个 · 不会修改原文件",
  chooseFiles: "选择文件",
  imagesFilter: "图片和视频",
  summary: (c) => [
    `${c.total} 个`,
    `已去除 ${c.done}`,
    `无水印 ${c.clean}`,
    c.error && `失败 ${c.error}`,
    c.waiting && `处理中 ${c.waiting}`,
    c.saved && `已保存 ${c.saved}`,
  ],
  status: { waiting: "处理中", done: "已去除", clean: "无水印", error: "失败" },
  saved: "已保存",
  removeFromList: "从列表中移除",
  variant: { original: "原图下载水印", "preview-copy": "预览复制水印", flow: "Google Flow 水印", gif: "GIF 水印", video: "视频水印" },
  savedAt: (p) => `已保存：${p}`,
  full: "全图",
  zoom: "放大标志",
  noWatermark: "未在此文件中找到 Gemini 水印，不会保存。",
  videoNote: "预览的是视频中间的画面。保存时会去除整个视频中的水印。",
  ffmpegNeeded: "处理视频需要先下载一次视频工具（FFmpeg，约 20–30 MB）。",
  ffmpegInstall: "下载",
  ffmpegInstalling: (pct) => `正在下载… ${pct}%`,
  ffmpegFailed: "无法下载视频工具",
  errFfmpegMissing: "需要视频工具（FFmpeg）",
  before: "原图",
  after: "结果",
  beforeZoom: "原图（放大）",
  afterZoom: "结果（放大）",
  compareLabel: "对比原图和结果",
  errOpen: "无法打开文件",
  errNoWatermark: "没有水印，因此未保存",
  errSave: "无法保存",
  language: "语言",
};

const es: Strings = {
  appTitle: "Eliminador de marca de agua de Gemini",
  addFiles: "Añadir archivos",
  clearList: "Vaciar lista",
  saveTo: "Guardar en",
  sameFolder: "La misma carpeta que el original",
  resetFolder: "Restablecer",
  saving: "Guardando…",
  saveN: (n) => `Guardar ${n} ${n === 1 ? "archivo" : "archivos"}`,
  saveAll: "Guardar todo",
  dropTitle: "Arrastra imágenes, vídeos o carpetas aquí",
  dropHint: "PNG, JPEG, WebP, GIF, MP4, MOV · Varios a la vez · Los originales no se modifican",
  chooseFiles: "Elegir archivos",
  imagesFilter: "Imágenes y vídeos",
  summary: (c) => [
    `${c.total} ${c.total === 1 ? "archivo" : "archivos"}`,
    `${c.done} eliminadas`,
    `${c.clean} sin marca`,
    c.error && `${c.error} con error`,
    c.waiting && `${c.waiting} en proceso`,
    c.saved && `${c.saved} guardadas`,
  ],
  status: { waiting: "Procesando", done: "Eliminada", clean: "Sin marca de agua", error: "Error" },
  saved: "Guardada",
  removeFromList: "Quitar de la lista",
  variant: {
    original: "Marca de agua de descarga original",
    "preview-copy": "Marca de agua de copia de vista previa",
    flow: "Marca de agua de Google Flow",
    gif: "Marca de agua de GIF",
    video: "Marca de agua de vídeo",
  },
  savedAt: (p) => `Guardado en: ${p}`,
  full: "Completa",
  zoom: "Ampliar logotipo",
  noWatermark: "No se encontró la marca de agua de Gemini en este archivo. No se guardará.",
  videoNote: "Vista previa de un fotograma del medio del vídeo. Al guardar se limpia el vídeo completo.",
  ffmpegNeeded: "Para los vídeos hace falta una herramienta de vídeo (FFmpeg, unos 20–30 MB) que se descarga una vez.",
  ffmpegInstall: "Descargar",
  ffmpegInstalling: (pct) => `Descargando… ${pct}%`,
  ffmpegFailed: "No se pudo descargar la herramienta de vídeo",
  errFfmpegMissing: "Hace falta la herramienta de vídeo (FFmpeg)",
  before: "Original",
  after: "Resultado",
  beforeZoom: "Original, ampliado",
  afterZoom: "Resultado, ampliado",
  compareLabel: "Comparar original y resultado",
  errOpen: "No se pudo abrir el archivo",
  errNoWatermark: "No se guardó porque no hay marca de agua",
  errSave: "No se pudo guardar",
  language: "Idioma",
};

export const STRINGS: Record<Lang, Strings> = { ko, en, ja, zh, es };

const STORAGE_KEY = "lang";

/** First supported language in the device's preference list, else English. */
export function detectLang(prefs: readonly string[] = navigator.languages ?? [navigator.language]): Lang {
  for (const p of prefs) {
    const base = p.toLowerCase().split(/[-_]/)[0];
    if ((LANGS as readonly string[]).includes(base)) return base as Lang;
  }
  return "en";
}

/** A language the user picked earlier on this device, if any. */
export function savedLang(): Lang | null {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    if (saved && (LANGS as readonly string[]).includes(saved)) return saved as Lang;
  } catch {
    // storage unavailable
  }
  return null;
}

export function rememberLang(l: Lang) {
  try {
    localStorage.setItem(STORAGE_KEY, l);
  } catch {
    // ignore
  }
}

/** Backend errors arrive as `code` or `code: detail`. */
export function errorText(t: Strings, raw: string | null | undefined): string {
  if (!raw) return "";
  const [code, ...rest] = raw.split(": ");
  const detail = rest.join(": ");
  const base =
    code === "open_failed"
      ? t.errOpen
      : code === "no_watermark"
        ? t.errNoWatermark
        : code === "save_failed"
          ? t.errSave
          : code === "ffmpeg_missing"
            ? t.errFfmpegMissing
            : code.startsWith("ffmpeg_")
              ? t.ffmpegFailed
              : null;
  if (base === null) return raw;
  return detail ? `${base} (${detail})` : base;
}

export const I18n = createContext<Strings>(en);
export const useT = () => useContext(I18n);
