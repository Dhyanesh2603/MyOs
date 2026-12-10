import type { WindowConstraints, WindowPosition, WindowSize, WindowState } from '@contracts/window';
import { appRegistry } from '@core/process/registry';
import { useProcessStore } from '@core/process/processStore';
import { useWorkspaceStore } from '@core/workspace/workspaceStore';
import { clampPosition, DEFAULT_INSETS, type ViewportInsets } from './geometry';
import { useWindowStore } from './windowStore';

export const SESSION_STORAGE_KEY = 'onyx_session_v1';
const SAVE_DEBOUNCE_MS = 400;

export interface PersistedWindowSnapshot {
  appId: string;
  title: string;
  position: WindowPosition;
  size: WindowSize;
  workspaceId: number;
  isMinimized: boolean;
  isMaximized: boolean;
  customState?: Record<string, unknown>;
}

export interface PersistedSessionV1 {
  version: 1;
  savedAt: number;
  activeWorkspaceId: number;
  windows: PersistedWindowSnapshot[];
}

let saveTimer: ReturnType<typeof setTimeout> | null = null;
let isRestoring = false;
let hasRestoredOnBoot = false;

function getCurrentViewport(): WindowSize {
  if (typeof window === 'undefined') {
    return { width: 1280, height: 800 };
  }
  return {
    width: Math.max(320, window.innerWidth || 1280),
    height: Math.max(240, window.innerHeight || 800),
  };
}

function sanitizeCustomState(
  customState: Record<string, unknown> | undefined
): Record<string, unknown> | undefined {
  if (!customState || typeof customState !== 'object' || Array.isArray(customState)) {
    return undefined;
  }
  try {
    const serialized = JSON.stringify(customState);
    if (!serialized || serialized === '{}') return undefined;
    return JSON.parse(serialized) as Record<string, unknown>;
  } catch {
    return undefined;
  }
}

function isFiniteNumber(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value);
}

function isValidPersistedWindow(item: unknown): item is PersistedWindowSnapshot {
  if (!item || typeof item !== 'object') return false;
  const candidate = item as Record<string, unknown>;

  if (typeof candidate.appId !== 'string' || !candidate.appId.trim()) return false;
  if (typeof candidate.title !== 'string') return false;

  const pos = candidate.position as Record<string, unknown> | undefined;
  const size = candidate.size as Record<string, unknown> | undefined;
  if (!pos || !isFiniteNumber(pos.x) || !isFiniteNumber(pos.y)) return false;
  if (!size || !isFiniteNumber(size.width) || !isFiniteNumber(size.height)) return false;
  if (!isFiniteNumber(candidate.workspaceId)) return false;
  if (typeof candidate.isMinimized !== 'boolean') return false;
  if (typeof candidate.isMaximized !== 'boolean') return false;

  return true;
}

/**
 * Clamps a restored window's bounds (size and position) so it is always
 * visible and usable within the current viewport.
 */
export function clampRestoredBounds(
  position: WindowPosition,
  size: WindowSize,
  viewport: WindowSize,
  constraints?: Partial<WindowConstraints>,
  insets: ViewportInsets = DEFAULT_INSETS
): { position: WindowPosition; size: WindowSize } {
  const availWidth = Math.max(320, viewport.width - insets.left - insets.right);
  const availHeight = Math.max(240, viewport.height - insets.top - insets.bottom);

  const minWidth = Math.min(constraints?.minWidth ?? 320, availWidth);
  const minHeight = Math.min(constraints?.minHeight ?? 240, availHeight);
  const maxWidth = Math.min(constraints?.maxWidth ?? availWidth, availWidth);
  const maxHeight = Math.min(constraints?.maxHeight ?? availHeight, availHeight);

  const clampedSize: WindowSize = {
    width: Math.round(Math.min(Math.max(size.width, minWidth), Math.max(minWidth, maxWidth))),
    height: Math.round(Math.min(Math.max(size.height, minHeight), Math.max(minHeight, maxHeight))),
  };

  // Start with standard titlebar-safe clamp, then keep the full window inside viewport when possible
  const baseClampedPos = clampPosition(position, clampedSize, viewport, insets);
  const maxX = Math.max(insets.left, viewport.width - insets.right - clampedSize.width);
  const maxY = Math.max(insets.top, viewport.height - insets.bottom - clampedSize.height);

  const clampedPos: WindowPosition = {
    x: Math.round(Math.min(Math.max(baseClampedPos.x, insets.left), maxX)),
    y: Math.round(Math.min(Math.max(baseClampedPos.y, insets.top), maxY)),
  };

  return { position: clampedPos, size: clampedSize };
}

/**
 * Serializes the current open windows (in z-index order) and active workspace
 * to localStorage.
 */
export function saveSessionNow(): void {
  if (isRestoring || typeof window === 'undefined' || !window.localStorage) return;

  try {
    const { windows, focusStack } = useWindowStore.getState();
    const { activeWorkspaceId } = useWorkspaceStore.getState();

    // Preserve bottom-to-top stacking order using focusStack
    const orderedIds: string[] = [];
    const seen = new Set<string>();
    for (const id of focusStack) {
      if (windows[id] && !seen.has(id)) {
        orderedIds.push(id);
        seen.add(id);
      }
    }
    for (const id of Object.keys(windows)) {
      if (!seen.has(id)) {
        orderedIds.push(id);
        seen.add(id);
      }
    }

    const snapshots: PersistedWindowSnapshot[] = [];
    for (const id of orderedIds) {
      const win: WindowState | undefined = windows[id];
      if (!win) continue;

      const snapshot: PersistedWindowSnapshot = {
        appId: win.appId,
        title: win.title,
        position: { x: Math.round(win.position.x), y: Math.round(win.position.y) },
        size: { width: Math.round(win.size.width), height: Math.round(win.size.height) },
        workspaceId: win.workspaceId ?? 1,
        isMinimized: win.isMinimized,
        isMaximized: win.isMaximized,
      };

      const cleanCustomState = sanitizeCustomState(win.customState);
      if (cleanCustomState) {
        snapshot.customState = cleanCustomState;
      }

      snapshots.push(snapshot);
    }

    const payload: PersistedSessionV1 = {
      version: 1,
      savedAt: Date.now(),
      activeWorkspaceId,
      windows: snapshots,
    };

    window.localStorage.setItem(SESSION_STORAGE_KEY, JSON.stringify(payload));
  } catch (err) {
    console.warn('[SessionPersistence] Failed to save session:', err);
  }
}

/**
 * Debounces saving the OS session to localStorage.
 */
export function scheduleSessionSave(delayMs = SAVE_DEBOUNCE_MS): void {
  if (isRestoring) return;
  if (saveTimer !== null) {
    clearTimeout(saveTimer);
  }
  saveTimer = setTimeout(() => {
    saveTimer = null;
    saveSessionNow();
  }, delayMs);
}

/**
 * Safely parses and validates the persisted session from localStorage.
 * Returns null if missing or corrupted.
 */
export function loadSavedSession(): PersistedSessionV1 | null {
  if (typeof window === 'undefined' || !window.localStorage) return null;

  try {
    const raw = window.localStorage.getItem(SESSION_STORAGE_KEY);
    if (!raw) return null;

    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return null;

    const record = parsed as Record<string, unknown>;
    if (!Array.isArray(record.windows)) return null;

    const activeWorkspaceId = isFiniteNumber(record.activeWorkspaceId)
      ? record.activeWorkspaceId
      : 1;

    const validWindows = record.windows.filter(isValidPersistedWindow);

    return {
      version: 1,
      savedAt: isFiniteNumber(record.savedAt) ? record.savedAt : Date.now(),
      activeWorkspaceId,
      windows: validWindows,
    };
  } catch (err) {
    console.warn('[SessionPersistence] Corrupted session data ignored:', err);
    return null;
  }
}

/**
 * Restores a previously saved OS session on boot after apps have been registered.
 * Guards against double-restoration (e.g. React StrictMode) and clamps all windows
 * to the current viewport bounds.
 */
export function restoreSession(): number {
  if (hasRestoredOnBoot) return 0;
  hasRestoredOnBoot = true;

  const saved = loadSavedSession();
  if (!saved) return 0;

  isRestoring = true;
  let restoredCount = 0;

  try {
    const viewport = getCurrentViewport();
    const workspaceStore = useWorkspaceStore.getState();
    const validWorkspaceIds = new Set(workspaceStore.workspaces.map((w) => w.id));

    if (validWorkspaceIds.has(saved.activeWorkspaceId)) {
      useWorkspaceStore.setState({ activeWorkspaceId: saved.activeWorkspaceId });
    }

    const processStore = useProcessStore.getState();
    const windowStore = useWindowStore.getState();
    const restoredSingleInstanceApps = new Set<string>();

    for (const snap of saved.windows) {
      const manifest = appRegistry.get(snap.appId);
      if (!manifest) continue;

      if (!manifest.allowMultipleInstances && restoredSingleInstanceApps.has(snap.appId)) {
        continue;
      }

      const initialData =
        snap.customState && 'initialData' in snap.customState
          ? snap.customState.initialData
          : undefined;

      const processId = processStore.launchApp(snap.appId, initialData, viewport);
      if (!processId) continue;

      if (!manifest.allowMultipleInstances) {
        restoredSingleInstanceApps.add(snap.appId);
      }

      const proc = useProcessStore.getState().getProcess(processId);
      const windowId = proc?.windowIds[proc.windowIds.length - 1];
      if (!windowId) continue;

      const targetWorkspaceId = validWorkspaceIds.has(snap.workspaceId)
        ? snap.workspaceId
        : workspaceStore.activeWorkspaceId;

      const availWidth = Math.max(320, viewport.width - DEFAULT_INSETS.left - DEFAULT_INSETS.right);
      const availHeight = Math.max(240, viewport.height - DEFAULT_INSETS.top - DEFAULT_INSETS.bottom);

      const clampedFloating = clampRestoredBounds(
        snap.position,
        snap.size,
        viewport,
        manifest.constraints,
        DEFAULT_INSETS
      );

      const finalPosition: WindowPosition = snap.isMaximized
        ? { x: DEFAULT_INSETS.left, y: DEFAULT_INSETS.top }
        : clampedFloating.position;

      const finalSize: WindowSize = snap.isMaximized
        ? { width: availWidth, height: availHeight }
        : clampedFloating.size;

      const fallbackPreMax = clampRestoredBounds(
        {
          x: Math.round((availWidth - (manifest.defaultSize?.width ?? 960)) / 2),
          y: Math.round((availHeight - (manifest.defaultSize?.height ?? 640)) / 2),
        },
        manifest.defaultSize ?? { width: 960, height: 640 },
        viewport,
        manifest.constraints,
        DEFAULT_INSETS
      );

      windowStore.hydrateWindowState(windowId, {
        title: snap.title || manifest.name,
        position: finalPosition,
        size: finalSize,
        workspaceId: targetWorkspaceId,
        isMinimized: snap.isMinimized,
        isMaximized: snap.isMaximized,
        preMaximizedState: snap.isMaximized ? fallbackPreMax : undefined,
        customState: snap.customState ?? {},
      });

      restoredCount += 1;
    }
  } catch (err) {
    console.warn('[SessionPersistence] Error while restoring session:', err);
  } finally {
    isRestoring = false;
  }

  return restoredCount;
}

/**
 * Subscribes to WindowStore and WorkspaceStore changes to debounce-save the session,
 * and flushes any pending save on page unload.
 * Returns an unsubscribe cleanup function.
 */
export function initSessionPersistence(): () => void {
  const unsubWindows = useWindowStore.subscribe((state, prevState) => {
    if (isRestoring) return;
    if (state.windows === prevState.windows && state.focusStack === prevState.focusStack) {
      return;
    }
    // Defer persistence while a window is actively being dragged or resized
    const isInteracting = Object.values(state.windows).some(
      (win) => win.isDragging || win.isResizing
    );
    if (isInteracting) return;

    scheduleSessionSave();
  });

  const unsubWorkspaces = useWorkspaceStore.subscribe((state, prevState) => {
    if (isRestoring) return;
    if (state.activeWorkspaceId === prevState.activeWorkspaceId) return;
    scheduleSessionSave();
  });

  const handleBeforeUnload = () => {
    if (saveTimer !== null) {
      clearTimeout(saveTimer);
      saveTimer = null;
      saveSessionNow();
    }
  };

  if (typeof window !== 'undefined') {
    window.addEventListener('beforeunload', handleBeforeUnload);
  }

  return () => {
    unsubWindows();
    unsubWorkspaces();
    if (typeof window !== 'undefined') {
      window.removeEventListener('beforeunload', handleBeforeUnload);
    }
    if (saveTimer !== null) {
      clearTimeout(saveTimer);
      saveTimer = null;
    }
  };
}
