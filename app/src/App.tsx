import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  I18n,
  LANGS,
  LANG_NAMES,
  type Lang,
  STRINGS,
  errorText,
  detectLang,
  savedLang,
  rememberLang,
  useT,
} from "./i18n";
import {
  type Item,
  type Preview,
  expandPaths,
  fileName,
  getPreview,
  initialPaths,
  systemLocales,
  onItemUpdate,
  onSaveUpdate,
  onSaveProgress,
  onFfmpegProgress,
  installFfmpeg,
  isVideo,
  processBatch,
  saveBatch,
  VIDEO_EXTS,
} from "./api";

export default function App() {
  const [lang, setLang] = useState<Lang>(() => savedLang() ?? detectLang());
  const t = STRINGS[lang];

  // Follow the OS language unless the user picked one.
  useEffect(() => {
    if (savedLang()) return;
    systemLocales()
      .then((ls) => ls.length > 0 && setLang(detectLang(ls)))
      .catch(() => {});
  }, []);

  useEffect(() => {
    document.documentElement.lang = lang;
    document.title = t.appTitle;
    getCurrentWindow().setTitle(t.appTitle).catch(() => {});
  }, [lang, t]);

  const changeLang = (l: Lang) => {
    setLang(l);
    rememberLang(l);
  };

  const [items, setItems] = useState<Item[]>([]);
  const [selected, setSelected] = useState<number | null>(null);
  const [dragging, setDragging] = useState(false);
  const [outDir, setOutDir] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  // Downloading the video tool: null = idle, else 0..1.
  const [ffProgress, setFfProgress] = useState<number | null>(null);
  const [ffError, setFfError] = useState<string | null>(null);
  const nextId = useRef(1);
  const pathsSeen = useRef(new Set<string>());

  // Backend events.
  useEffect(() => {
    const subs = [
      onItemUpdate((u) =>
        setItems((xs) => xs.map((x) => (x.id === u.id ? { ...x, ...u } : x))),
      ),
      onSaveUpdate((r) =>
        setItems((xs) =>
          xs.map((x) =>
            x.id === r.id ? { ...x, saved: r.saved, saveError: r.error, saveProgress: null } : x,
          ),
        ),
      ),
      onSaveProgress((p) =>
        setItems((xs) => xs.map((x) => (x.id === p.id ? { ...x, saveProgress: p.progress } : x))),
      ),
      onFfmpegProgress((p) => setFfProgress(p.total > 0 ? p.received / p.total : 0)),
    ];
    return () => subs.forEach((p) => p.then((un) => un()));
  }, []);

  const addPaths = useCallback(async (raw: string[]) => {
    const paths = (await expandPaths(raw)).filter((p) => !pathsSeen.current.has(p));
    if (paths.length === 0) return;
    paths.forEach((p) => pathsSeen.current.add(p));
    const fresh: Item[] = paths.map((path) => ({
      id: nextId.current++,
      path,
      name: fileName(path),
      status: "waiting",
    }));
    setItems((xs) => [...xs, ...fresh]);
    setSelected((s) => s ?? fresh[0].id);
    await processBatch(fresh.map(({ id, path }) => ({ id, path })));
  }, []);

  // Files passed on the command line ("Open with").
  const startupDone = useRef(false);
  useEffect(() => {
    if (startupDone.current) return;
    startupDone.current = true;
    initialPaths().then((ps) => {
      if (ps.length > 0) addPaths(ps);
    });
  }, [addPaths]);

  // Drag and drop of files and folders onto the window.
  useEffect(() => {
    const un = getCurrentWebview().onDragDropEvent((e) => {
      const t = e.payload.type;
      if (t === "enter" || t === "over") setDragging(true);
      else if (t === "leave") setDragging(false);
      else if (t === "drop") {
        setDragging(false);
        addPaths(e.payload.paths);
      }
    });
    return () => {
      un.then((f) => f());
    };
  }, [addPaths]);

  const pickFiles = async () => {
    const r = await open({
      multiple: true,
      filters: [
        {
          name: t.imagesFilter,
          extensions: ["png", "jpg", "jpeg", "webp", "gif", ...VIDEO_EXTS],
        },
      ],
    });
    if (r) addPaths(Array.isArray(r) ? r : [r]);
  };

  const pickOutDir = async () => {
    const r = await open({ directory: true });
    if (typeof r === "string") setOutDir(r);
  };

  const counts = useMemo(() => {
    const c = { waiting: 0, done: 0, clean: 0, error: 0, saved: 0 };
    items.forEach((x) => {
      c[x.status]++;
      if (x.saved) c.saved++;
    });
    return { ...c, total: items.length };
  }, [items]);

  const saveAll = async () => {
    const jobs = items
      .filter((x) => x.status === "done" && !x.saved)
      .map(({ id, path }) => ({ id, path }));
    if (jobs.length === 0) return;
    setSaving(true);
    try {
      await saveBatch(jobs, outDir);
    } finally {
      setSaving(false);
    }
  };

  const removeItem = (id: number) => {
    const gone = items.find((x) => x.id === id);
    if (gone) pathsSeen.current.delete(gone.path);
    const rest = items.filter((x) => x.id !== id);
    setItems(rest);
    if (selected === id) setSelected(rest[0]?.id ?? null);
  };

  const clearAll = () => {
    setItems([]);
    setSelected(null);
    pathsSeen.current.clear();
  };

  // Videos waiting for the video tool.
  const needFfmpeg = items.filter((x) => x.status === "error" && x.error === "ffmpeg_missing");

  const getFfmpeg = async () => {
    setFfError(null);
    setFfProgress(0);
    try {
      await installFfmpeg();
      const ids = new Set(needFfmpeg.map((x) => x.id));
      setItems((xs) =>
        xs.map((x) => (ids.has(x.id) ? { ...x, status: "waiting", error: null } : x)),
      );
      await processBatch(needFfmpeg.map(({ id, path }) => ({ id, path })));
    } catch (e) {
      setFfError(String(e));
    } finally {
      setFfProgress(null);
    }
  };

  const current = items.find((x) => x.id === selected) ?? null;
  const unsaved = items.filter((x) => x.status === "done" && !x.saved).length;

  return (
    <I18n.Provider value={t}>
    <div className="app">
      <header className="toolbar">
        <div className="brand">{t.appTitle}</div>
        <button onClick={pickFiles}>{t.addFiles}</button>
        {items.length > 0 && (
          <button className="ghost" onClick={clearAll}>
            {t.clearList}
          </button>
        )}
        <div className="spacer" />
        <div className="save-target">
          <span className="muted">{t.saveTo}</span>
          <button className="link" onClick={pickOutDir} title={outDir ?? ""}>
            {outDir ? fileName(outDir) : t.sameFolder}
          </button>
          {outDir && (
            <button className="link muted" onClick={() => setOutDir(null)}>
              {t.resetFolder}
            </button>
          )}
        </div>
        <button className="primary" disabled={unsaved === 0 || saving} onClick={saveAll}>
          {saving ? t.saving : unsaved > 0 ? t.saveN(unsaved) : t.saveAll}
        </button>
        <select
          className="lang"
          value={lang}
          onChange={(e) => changeLang(e.target.value as Lang)}
          aria-label={t.language}
          title={t.language}
        >
          {LANGS.map((l) => (
            <option key={l} value={l}>
              {LANG_NAMES[l]}
            </option>
          ))}
        </select>
      </header>

      {items.length === 0 ? (
        <div className={`dropzone ${dragging ? "over" : ""}`} onClick={pickFiles}>
          <div className="dz-title">{t.dropTitle}</div>
          <div className="muted">{t.dropHint}</div>
          <button className="primary">{t.chooseFiles}</button>
        </div>
      ) : (
        <main className={`body ${dragging ? "over" : ""}`}>
          <aside className="list">
            <div className="summary">
              {t.summary(counts).filter(Boolean).join(" · ")}
            </div>
            {needFfmpeg.length > 0 && (
              <div className="notice ffmpeg">
                <div>{t.ffmpegNeeded}</div>
                {ffError && <div className="error small">{errorText(t, ffError)}</div>}
                <button
                  className="primary"
                  disabled={ffProgress !== null}
                  onClick={getFfmpeg}
                >
                  {ffProgress !== null
                    ? t.ffmpegInstalling(Math.round(ffProgress * 100))
                    : t.ffmpegInstall}
                </button>
              </div>
            )}
            <ul>
              {items.map((x) => (
                <li
                  key={x.id}
                  className={x.id === selected ? "sel" : ""}
                  onClick={() => setSelected(x.id)}
                >
                  <div className="thumb">
                    {x.thumb ? (
                      <img src={x.thumb} alt="" />
                    ) : x.status === "error" ? (
                      <span className="thumb-err">!</span>
                    ) : (
                      <div className="spinner" />
                    )}
                  </div>
                  <div className="meta">
                    <div className="name" title={x.path}>
                      {x.name}
                    </div>
                    <div className={`badge ${x.status}`}>
                      {x.saved
                        ? t.saved
                        : x.saveProgress != null
                          ? `${t.saving} ${Math.round(x.saveProgress * 100)}%`
                          : t.status[x.status]}
                    </div>
                  </div>
                  <button
                    className="x"
                    title={t.removeFromList}
                    onClick={(e) => {
                      e.stopPropagation();
                      removeItem(x.id);
                    }}
                  >
                    ×
                  </button>
                </li>
              ))}
            </ul>
          </aside>
          <section className="viewer">{current && <Viewer item={current} />}</section>
        </main>
      )}
    </div>
    </I18n.Provider>
  );
}

function Viewer({ item }: { item: Item }) {
  const t = useT();
  const [preview, setPreview] = useState<Preview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [split, setSplit] = useState(50);
  const [mode, setMode] = useState<"full" | "zoom">("full");

  useEffect(() => {
    if (item.status === "waiting" || item.status === "error") {
      setPreview(null);
      return;
    }
    let live = true;
    setPreview(null);
    setError(null);
    getPreview(item.path)
      .then((p) => live && setPreview(p))
      .catch((e) => live && setError(String(e)));
    return () => {
      live = false;
    };
  }, [item.path, item.status]);

  const hasZoom = !!preview?.zoom_before;

  return (
    <div className="viewer-inner">
      <div className="viewer-head">
        <div>
          <div className="title" title={item.path}>
            {item.name}
          </div>
          <div className="muted small">
            {item.width ? `${item.width}×${item.height}` : null}
            {item.variant && ` · ${t.variant[item.variant]}`}
            {item.saved && ` · ${t.savedAt(item.saved)}`}
            {item.saveError && ` · ${errorText(t, item.saveError)}`}
          </div>
        </div>
        {hasZoom && (
          <div className="seg">
            <button className={mode === "full" ? "on" : ""} onClick={() => setMode("full")}>
              {t.full}
            </button>
            <button className={mode === "zoom" ? "on" : ""} onClick={() => setMode("zoom")}>
              {t.zoom}
            </button>
          </div>
        )}
      </div>

      {item.status === "error" && <div className="notice error">{errorText(t, item.error)}</div>}
      {item.status === "done" && isVideo(item.path) && <div className="notice">{t.videoNote}</div>}
      {item.status === "clean" && (
        <div className="notice">{t.noWatermark}</div>
      )}
      {error && <div className="notice error">{errorText(t, error)}</div>}
      {!preview && !error && item.status !== "error" && <div className="spinner big" />}

      {preview && (mode === "full" || !hasZoom) && (
        <div className="compare">
          <div className="stack">
            <img src={preview.before} alt={t.before} draggable={false} />
            <img
              src={preview.after}
              alt={t.after}
              draggable={false}
              style={{ clipPath: `inset(0 0 0 ${split}%)` }}
            />
            <div className="divider" style={{ left: `${split}%` }} />
            <span className="tag left">{t.before}</span>
            <span className="tag right">{t.after}</span>
          </div>
          <input
            type="range"
            min={0}
            max={100}
            value={split}
            onChange={(e) => setSplit(Number(e.target.value))}
            aria-label={t.compareLabel}
          />
        </div>
      )}

      {preview && mode === "zoom" && hasZoom && (
        <div className="zoom">
          <figure>
            <img src={preview.zoom_before!} alt={t.beforeZoom} />
            <figcaption>{t.before}</figcaption>
          </figure>
          <figure>
            <img src={preview.zoom_after!} alt={t.afterZoom} />
            <figcaption>{t.after}</figcaption>
          </figure>
        </div>
      )}
    </div>
  );
}
