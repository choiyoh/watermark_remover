// Thin wrappers around the Tauri backend commands and events.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Status = "waiting" | "done" | "clean" | "error";

export interface Item {
  id: number;
  path: string;
  name: string;
  status: Status;
  variant?: "original" | "preview-copy" | "flow" | "gif" | "video" | null;
  score?: number | null;
  width?: number;
  height?: number;
  thumb?: string | null;
  error?: string | null;
  saved?: string | null;
  saveError?: string | null;
  /** 0..1 while a video is being saved. */
  saveProgress?: number | null;
}

export interface ItemUpdate {
  id: number;
  status: Exclude<Status, "waiting">;
  variant: Item["variant"];
  score: number | null;
  width: number;
  height: number;
  thumb: string | null;
  error: string | null;
}

export interface SaveResult {
  id: number;
  saved: string | null;
  error: string | null;
}

export interface Preview {
  before: string;
  after: string;
  zoom_before: string | null;
  zoom_after: string | null;
}

type Job = { id: number; path: string };

export const expandPaths = (paths: string[]) => invoke<string[]>("expand_paths", { paths });
export const systemLocales = () => invoke<string[]>("system_locales");
export const initialPaths = () => invoke<string[]>("initial_paths");
export const processBatch = (jobs: Job[]) => invoke<void>("process_batch", { jobs });
export const getPreview = (path: string) => invoke<Preview>("get_preview", { path });
export const saveBatch = (jobs: Job[], outDir: string | null) =>
  invoke<void>("save_batch", { jobs, outDir });

export const ffmpegReady = () => invoke<boolean>("ffmpeg_ready");
export const installFfmpeg = () => invoke<void>("install_ffmpeg");

export const onFfmpegProgress = (
  cb: (p: { received: number; total: number }) => void,
): Promise<UnlistenFn> =>
  listen<{ received: number; total: number }>("ffmpeg-progress", (e) => cb(e.payload));
export const onSaveProgress = (
  cb: (p: { id: number; progress: number }) => void,
): Promise<UnlistenFn> =>
  listen<{ id: number; progress: number }>("save-progress", (e) => cb(e.payload));

export const VIDEO_EXTS = ["mp4", "mov", "m4v", "webm", "mkv", "avi"];
export const isVideo = (p: string) =>
  VIDEO_EXTS.includes((p.split(".").pop() ?? "").toLowerCase());

export const onItemUpdate = (cb: (u: ItemUpdate) => void): Promise<UnlistenFn> =>
  listen<ItemUpdate>("item-update", (e) => cb(e.payload));
export const onSaveUpdate = (cb: (r: SaveResult) => void): Promise<UnlistenFn> =>
  listen<SaveResult>("save-update", (e) => cb(e.payload));

export const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;
