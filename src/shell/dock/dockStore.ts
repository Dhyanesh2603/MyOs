import { create } from 'zustand';

export type DockSize = 'compact' | 'regular' | 'large';
export type DockAutoHideMode = 'always' | 'smart' | 'never';

export interface DockState {
  pinnedAppIds: string[];
  dockSize: DockSize;
  autoHideMode: DockAutoHideMode;
  isDockRevealed: boolean;

  // Actions
  pinApp: (appId: string) => void;
  unpinApp: (appId: string) => void;
  setDockSize: (size: DockSize) => void;
  setAutoHideMode: (mode: DockAutoHideMode) => void;
  setIsDockRevealed: (revealed: boolean) => void;
}

const DOCK_PINNED_KEY = 'onyx_dock_pinned_v1';

const DEFAULT_PINNED_APPS = [
  'personal-os',
  'kernel-vm',
  'browser',
  'file-explorer',
  'code-editor',
  'notes',
  'terminal',
  'music',
  'system-settings',
];

function loadPinnedApps(): string[] {
  try {
    const raw = localStorage.getItem(DOCK_PINNED_KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed) && parsed.every((id) => typeof id === 'string')) {
        return parsed;
      }
    }
  } catch {}
  return DEFAULT_PINNED_APPS;
}

function savePinnedApps(ids: string[]) {
  try {
    localStorage.setItem(DOCK_PINNED_KEY, JSON.stringify(ids));
  } catch {}
}

export const useDockStore = create<DockState>((set) => ({
  pinnedAppIds: loadPinnedApps(),
  dockSize: 'regular',
  autoHideMode: 'always',
  isDockRevealed: false,

  pinApp: (appId) => {
    set((state) => {
      if (state.pinnedAppIds.includes(appId)) return state;
      const next = [...state.pinnedAppIds, appId];
      savePinnedApps(next);
      return { pinnedAppIds: next };
    });
  },

  unpinApp: (appId) => {
    set((state) => {
      const next = state.pinnedAppIds.filter((id) => id !== appId);
      savePinnedApps(next);
      return { pinnedAppIds: next };
    });
  },

  setDockSize: (size) => set({ dockSize: size }),
  setAutoHideMode: (mode) => set({ autoHideMode: mode }),
  setIsDockRevealed: (revealed) => set({ isDockRevealed: revealed }),
}));
