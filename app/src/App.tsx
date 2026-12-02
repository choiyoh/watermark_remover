import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import {
  type Item,
  type Preview,
  expandPaths,
  fileName,
  getPreview,
  initialPaths,
  onItemUpdate,
  onSaveUpdate,
  processBatch,
  saveBatch,
} from "./api";

const STATUS_LABEL: Record<Item["status"], string> = {
  waiting: "처리 중",
  done: "제거됨",
  clean: "워터마크 없음",
  error: "실패",
};

const VARIANT_LABEL = { original: "원본 다운로드", "preview-copy": "미리보기 복사본" } as const;

export default function App() {
  const [items, setItems] = useState<Item[]>([]);
  const [selected, setSelected] = useState<number | null>(null);
  const [dragging, setDragging] = useState(false);
  const [outDir, setOutDir] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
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
          xs.map((x) => (x.id === r.id ? { ...x, saved: r.saved, saveError: r.error } : x)),
        ),
      ),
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
      filters: [{ name: "이미지", extensions: ["png", "jpg", "jpeg", "webp"] }],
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
    return c;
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

  const current = items.find((x) => x.id === selected) ?? null;
  const unsaved = items.filter((x) => x.status === "done" && !x.saved).length;

  return (
    <div className="app">
      <header className="toolbar">
        <div className="brand">제미나이 워터마크 제거</div>
        <button onClick={pickFiles}>파일 추가</button>
        {items.length > 0 && (
          <button className="ghost" onClick={clearAll}>
            목록 비우기
          </button>
        )}
        <div className="spacer" />
        <div className="save-target">
          <span className="muted">저장 위치</span>
          <button className="link" onClick={pickOutDir} title={outDir ?? ""}>
            {outDir ? fileName(outDir) : "원본과 같은 폴더"}
          </button>
          {outDir && (
            <button className="link muted" onClick={() => setOutDir(null)}>
              기본으로
            </button>
          )}
        </div>
        <button className="primary" disabled={unsaved === 0 || saving} onClick={saveAll}>
          {saving ? "저장 중…" : unsaved > 0 ? `${unsaved}장 저장` : "모두 저장"}
        </button>
      </header>

      {items.length === 0 ? (
        <div className={`dropzone ${dragging ? "over" : ""}`} onClick={pickFiles}>
          <div className="dz-title">이미지나 폴더를 여기에 끌어다 놓으세요</div>
          <div className="muted">PNG, JPEG, WebP · 여러 장 한꺼번에 가능 · 원본은 바뀌지 않아요</div>
          <button className="primary">파일 선택</button>
        </div>
      ) : (
        <main className={`body ${dragging ? "over" : ""}`}>
          <aside className="list">
            <div className="summary">
              {items.length}장 · 제거 {counts.done} · 없음 {counts.clean}
              {counts.error > 0 && ` · 실패 ${counts.error}`}
              {counts.waiting > 0 && ` · 처리 중 ${counts.waiting}`}
              {counts.saved > 0 && ` · 저장 ${counts.saved}`}
            </div>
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
                      {x.saved ? "저장됨" : STATUS_LABEL[x.status]}
                    </div>
                  </div>
                  <button
                    className="x"
                    title="목록에서 빼기"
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
  );
}

function Viewer({ item }: { item: Item }) {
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
            {item.width && `${item.width}×${item.height}`}
            {item.variant && ` · ${VARIANT_LABEL[item.variant]} 워터마크`}
            {item.saved && ` · 저장: ${item.saved}`}
            {item.saveError && ` · ${item.saveError}`}
          </div>
        </div>
        {hasZoom && (
          <div className="seg">
            <button className={mode === "full" ? "on" : ""} onClick={() => setMode("full")}>
              전체
            </button>
            <button className={mode === "zoom" ? "on" : ""} onClick={() => setMode("zoom")}>
              로고 확대
            </button>
          </div>
        )}
      </div>

      {item.status === "error" && <div className="notice error">{item.error}</div>}
      {item.status === "clean" && (
        <div className="notice">이 이미지에서는 제미나이 워터마크를 찾지 못했어요. 저장하지 않아요.</div>
      )}
      {error && <div className="notice error">{error}</div>}
      {!preview && !error && item.status !== "error" && <div className="spinner big" />}

      {preview && (mode === "full" || !hasZoom) && (
        <div className="compare">
          <div className="stack">
            <img src={preview.before} alt="원본" draggable={false} />
            <img
              src={preview.after}
              alt="결과"
              draggable={false}
              style={{ clipPath: `inset(0 0 0 ${split}%)` }}
            />
            <div className="divider" style={{ left: `${split}%` }} />
            <span className="tag left">원본</span>
            <span className="tag right">결과</span>
          </div>
          <input
            type="range"
            min={0}
            max={100}
            value={split}
            onChange={(e) => setSplit(Number(e.target.value))}
            aria-label="원본과 결과 비교"
          />
        </div>
      )}

      {preview && mode === "zoom" && hasZoom && (
        <div className="zoom">
          <figure>
            <img src={preview.zoom_before!} alt="원본 확대" />
            <figcaption>원본</figcaption>
          </figure>
          <figure>
            <img src={preview.zoom_after!} alt="결과 확대" />
            <figcaption>결과</figcaption>
          </figure>
        </div>
      )}
    </div>
  );
}
