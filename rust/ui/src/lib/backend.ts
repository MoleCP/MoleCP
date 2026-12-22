// Transport: Tauri `invoke` / `listen` inside the app, the mock backend in a normal browser (`npm run dev`), so the
// whole UI can be developed and screenshotted without the Rust side.
import type { EngineEvent } from "./api";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
  }
}

export const inTauri = typeof window !== "undefined" && window.__TAURI_INTERNALS__ !== undefined;

type Mock = typeof import("./mock");
let mockModule: Promise<Mock> | null = null;
function mock(): Promise<Mock> {
  mockModule ??= import("./mock");
  return mockModule;
}

export async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (inTauri) {
    const { invoke } = await import("@tauri-apps/api/core");
    return invoke<T>(cmd, args);
  }
  return (await mock()).mockCall<T>(cmd, args ?? {});
}

/** Subscribes to the engine's events; returns an unsubscribe function. */
export async function listenEngine(handler: (event: EngineEvent) => void): Promise<() => void> {
  if (inTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<EngineEvent>("engine", (e) => handler(e.payload));
  }
  return (await mock()).mockListen(handler);
}

/** Settings → General → Appearance changed (sent to every window). The browser mock has one window – the
 *  Settings pane applies the choice itself there. */
export async function listenAppearance(handler: (appearance: string) => void): Promise<() => void> {
  if (inTauri) {
    const { listen } = await import("@tauri-apps/api/event");
    return listen<string>("appearance", (e) => handler(e.payload));
  }
  return () => undefined;
}

/** The menu bar panel was opened and has the keyboard (only sent to it, `tray::note_panel_focused`). */
export async function listenPanelFocused(handler: () => void): Promise<() => void> {
  if (!inTauri) return () => undefined;
  const { listen } = await import("@tauri-apps/api/event");
  return listen("panel-focused", () => handler());
}

/** Files dropped from the OS file manager (Tauri gives real paths; the browser mock only names). */
export type DropHandler = (event: { type: "enter" | "over" | "drop" | "leave"; paths: string[]; x: number; y: number }) => void;

export async function listenFileDrop(handler: DropHandler): Promise<() => void> {
  if (inTauri) {
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    const ratio = window.devicePixelRatio || 1;
    return getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      const paths = "paths" in p ? p.paths : [];
      const pos = "position" in p ? p.position : { x: 0, y: 0 };
      handler({ type: p.type, paths, x: pos.x / ratio, y: pos.y / ratio });
    });
  }
  // Browser: HTML5 drag & drop has no paths – the mock gets the file names so the flow can be tried.
  const over = (e: DragEvent) => {
    if (!e.dataTransfer?.types.includes("Files")) return;
    e.preventDefault();
    handler({ type: "over", paths: [], x: e.clientX, y: e.clientY });
  };
  const drop = (e: DragEvent) => {
    if (!e.dataTransfer?.types.includes("Files")) return;
    e.preventDefault();
    const names = Array.from(e.dataTransfer.files).map((f) => `/Users/demo/Desktop/${f.name}`);
    handler({ type: "drop", paths: names, x: e.clientX, y: e.clientY });
  };
  const leave = (e: DragEvent) => {
    if (e.relatedTarget === null) handler({ type: "leave", paths: [], x: 0, y: 0 });
  };
  window.addEventListener("dragover", over);
  window.addEventListener("drop", drop);
  window.addEventListener("dragleave", leave);
  return () => {
    window.removeEventListener("dragover", over);
    window.removeEventListener("drop", drop);
    window.removeEventListener("dragleave", leave);
  };
}

/** Asks for a new size of the window this view runs in (logical pixels). What the window gets may differ (macOS
 *  applied it to the frame of a dialog, 2026-11-26) – callers check `window.innerHeight` afterwards (DialogView). */
export async function setCurrentWindowSize(width: number, height: number): Promise<void> {
  if (!inTauri) return;
  const { getCurrentWindow, LogicalSize } = await import("@tauri-apps/api/window");
  await getCurrentWindow().setSize(new LogicalSize(width, height));
}

/** What `widenCurrentWindow` changed (logical pixels), to take it back with `restoreCurrentWindow`. */
export interface Widened {
  by: number;
  /** Width it left – a window the user resized since then keeps its size. */
  width: number;
  /** How far the window moved left to stay on the screen, and where it was put. */
  moved: number;
  x: number;
}

/** Makes this window wider by `by`; without room on the right it moves left first. `null` = nothing changed: full
 *  screen, maximized, the screen is too small, or the window manager refused – the caller then works with the width it
 *  has. */
export async function widenCurrentWindow(by: number): Promise<Widened | null> {
  if (!inTauri) return null;
  try {
    const { currentMonitor, getCurrentWindow, LogicalPosition, LogicalSize } = await import("@tauri-apps/api/window");
    const w = getCurrentWindow();
    if ((await w.isMaximized()) || (await w.isFullscreen())) return null;
    const [monitor, pos, inner, outer] = await Promise.all([currentMonitor(), w.outerPosition(), w.innerSize(), w.outerSize()]);
    if (!monitor) return null;
    const f = await w.scaleFactor();
    const area = monitor.workArea;
    if ((area.size.width - outer.width) / f < by) return null;
    const room = (area.position.x + area.size.width - pos.x - outer.width) / f;
    const moved = Math.max(0, Math.ceil(by - room));
    const x = pos.x / f - moved;
    if (moved) await w.setPosition(new LogicalPosition(x, pos.y / f));
    const width = Math.round(inner.width / f) + by;
    await w.setSize(new LogicalSize(width, Math.round(inner.height / f)));
    return { by, width, moved, x };
  } catch (e) {
    console.warn("window not widened", e);
    return null;
  }
}

/** Takes `widenCurrentWindow` back – not when the user changed the width meanwhile. */
export async function restoreCurrentWindow(was: Widened): Promise<void> {
  if (!inTauri) return;
  try {
    const { getCurrentWindow, LogicalPosition, LogicalSize } = await import("@tauri-apps/api/window");
    const w = getCurrentWindow();
    if ((await w.isMaximized()) || (await w.isFullscreen())) return;
    const [f, inner, pos] = await Promise.all([w.scaleFactor(), w.innerSize(), w.outerPosition()]);
    const width = Math.round(inner.width / f);
    if (Math.abs(width - was.width) > 2) return;
    await w.setSize(new LogicalSize(width - was.by, Math.round(inner.height / f)));
    if (was.moved && Math.abs(pos.x / f - was.x) <= 2) await w.setPosition(new LogicalPosition(was.x + was.moved, pos.y / f));
  } catch (e) {
    console.warn("window width not restored", e);
  }
}

/** Closes the window this view runs in (dialogs, settings, browser). */
export async function closeCurrentWindow(): Promise<void> {
  if (inTauri) {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().close();
    return;
  }
  window.close();
}

/** Asks before the window closes (red button, Close, ⌘W): `block()` returning true keeps it open and calls `ask()` –
 *  e.g. unsaved connections in Connections. Returns an unsubscribe function. */
export async function guardWindowClose(block: () => boolean, ask: () => void): Promise<() => void> {
  if (inTauri) {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    return getCurrentWindow().onCloseRequested((e) => {
      if (!block()) return;
      e.preventDefault();
      ask();
    });
  }
  const unload = (e: BeforeUnloadEvent) => {
    if (block()) e.preventDefault();
  };
  window.addEventListener("beforeunload", unload);
  return () => window.removeEventListener("beforeunload", unload);
}

/** Closes the window without asking again (after the user confirmed in the guard's dialog). */
export async function destroyCurrentWindow(): Promise<void> {
  if (inTauri) {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().destroy();
    return;
  }
  window.close();
}
