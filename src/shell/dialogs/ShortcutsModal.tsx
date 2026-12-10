import React, { useEffect, useMemo, useRef, useState } from 'react';
import { create } from 'zustand';
import {
  Keyboard,
  Search,
  X,
  Compass,
  AppWindow,
  Layers,
  Wrench,
} from 'lucide-react';
import { soundEngine } from '@core/audio/soundEngine';

export interface ShortcutsModalState {
  isOpen: boolean;
  open: () => void;
  close: () => void;
  toggle: () => void;
}

export const useShortcutsModalStore = create<ShortcutsModalState>((set) => ({
  isOpen: false,
  open: () => set({ isOpen: true }),
  close: () => set({ isOpen: false }),
  toggle: () => set((s) => ({ isOpen: !s.isOpen })),
}));

type ShortcutCategory = 'Navigation' | 'Windows' | 'Workspaces' | 'Tools';

interface ShortcutEntry {
  id: string;
  label: string;
  description: string;
  category: ShortcutCategory;
  keys: string[][];
  keywords?: string[];
}

const SHORTCUTS: ShortcutEntry[] = [
  // Navigation & System
  {
    id: 'spotlight',
    label: 'Spotlight Search',
    description: 'Open global command palette, apps, files & calculator',
    category: 'Navigation',
    keys: [['Ctrl', 'K']],
    keywords: ['command', 'palette', 'search', 'launcher', 'cmd'],
  },
  {
    id: 'copilot',
    label: 'AI Copilot',
    description: 'Toggle the Onyx OS AI Copilot sidecar drawer',
    category: 'Navigation',
    keys: [['Ctrl', 'J']],
    keywords: ['ai', 'assistant', 'chat', 'drawer'],
  },
  {
    id: 'shortcuts-overlay',
    label: 'Keyboard Shortcuts',
    description: 'Open or close this keyboard shortcuts reference',
    category: 'Navigation',
    keys: [['Ctrl', '/'], ['?']],
    keywords: ['help', 'hotkeys', 'cheat', 'sheet', 'keybindings'],
  },
  {
    id: 'app-library',
    label: 'App Library',
    description: 'Toggle the full application drawer',
    category: 'Navigation',
    keys: [['Alt', 'A']],
    keywords: ['apps', 'menu', 'drawer', 'launcher'],
  },
  {
    id: 'control-center',
    label: 'Control Center',
    description: 'Open Quick Hub for display, audio, theme & toggles',
    category: 'Navigation',
    keys: [['Alt', 'C'], ['Ctrl', 'Shift', 'C']],
    keywords: ['quick', 'settings', 'hub', 'wifi', 'theme'],
  },
  {
    id: 'lock-screen',
    label: 'Lock Screen',
    description: 'Lock the current Onyx OS session',
    category: 'Navigation',
    keys: [['Ctrl', 'Alt', 'L']],
    keywords: ['sleep', 'security', 'auth'],
  },
  {
    id: 'close-overlay',
    label: 'Close Active Overlay',
    description: 'Dismiss open modals, Spotlight, or dialogs',
    category: 'Navigation',
    keys: [['Esc']],
    keywords: ['escape', 'cancel', 'dismiss', 'exit'],
  },

  // Window Management
  {
    id: 'snap-left',
    label: 'Snap Window Left',
    description: 'Tile the active window to the left half of the screen',
    category: 'Windows',
    keys: [['Alt', '←'], ['Alt', '[']],
    keywords: ['tile', 'split', 'left', 'position'],
  },
  {
    id: 'snap-right',
    label: 'Snap Window Right',
    description: 'Tile the active window to the right half of the screen',
    category: 'Windows',
    keys: [['Alt', '→'], ['Alt', ']']],
    keywords: ['tile', 'split', 'right', 'position'],
  },
  {
    id: 'maximize-window',
    label: 'Maximize / Restore Window',
    description: 'Toggle full workspace maximize on the active window',
    category: 'Windows',
    keys: [['Alt', 'Enter'], ['Alt', '↑']],
    keywords: ['fullscreen', 'expand', 'zoom', 'resize'],
  },
  {
    id: 'split-screen',
    label: '2-Up Split Screen',
    description: 'Automatically pair the top two windows side-by-side',
    category: 'Windows',
    keys: [['Alt', 'T']],
    keywords: ['tile', 'dual', 'side', 'divider'],
  },
  {
    id: 'stage-manager',
    label: 'Stage Manager',
    description: 'Toggle the left-side window grouping strip',
    category: 'Windows',
    keys: [['Alt', 'S']],
    keywords: ['strip', 'groups', 'focus'],
  },
  {
    id: 'task-switcher',
    label: 'Task Switcher',
    description: 'Cycle quickly through open application windows',
    category: 'Windows',
    keys: [['Alt', 'Tab']],
    keywords: ['switch', 'cycle', 'windows'],
  },

  // Workspaces & Desktop
  {
    id: 'mission-control',
    label: 'Mission Control',
    description: 'View all open windows and virtual spaces overview',
    category: 'Workspaces',
    keys: [['Ctrl', '↑']],
    keywords: ['expose', 'overview', 'spaces', 'desktops'],
  },
  {
    id: 'widgets',
    label: 'Desktop Widgets',
    description: 'Toggle the desktop widgets layer',
    category: 'Workspaces',
    keys: [['Alt', 'W']],
    keywords: ['dashboard', 'clock', 'weather', 'cards'],
  },
  {
    id: 'workspace-jump',
    label: 'Switch Workspace (1–4)',
    description: 'Jump directly to virtual space 1, 2, 3, or 4',
    category: 'Workspaces',
    keys: [['Ctrl', '1–4']],
    keywords: ['space', 'desktop', 'virtual'],
  },
  {
    id: 'workspace-cycle',
    label: 'Cycle Workspaces',
    description: 'Move to the previous or next virtual space',
    category: 'Workspaces',
    keys: [['Ctrl', 'Alt', '←'], ['Ctrl', 'Alt', '→']],
    keywords: ['next', 'previous', 'space', 'desktop'],
  },

  // Tools & Capture
  {
    id: 'scratchpad',
    label: 'Quick Scratchpad',
    description: 'Slide open the floating scratchpad notes drawer',
    category: 'Tools',
    keys: [['Ctrl', '\\']],
    keywords: ['notes', 'jot', 'memo', 'drawer'],
  },
  {
    id: 'clipboard-history',
    label: 'Clipboard History',
    description: 'Browse and paste recent copied items',
    category: 'Tools',
    keys: [['Ctrl', 'Shift', 'V']],
    keywords: ['paste', 'copy', 'history', 'buffer'],
  },
  {
    id: 'screen-capture',
    label: 'OnyxShot Capture',
    description: 'Launch interactive marquee screenshot tool',
    category: 'Tools',
    keys: [['Ctrl', 'Shift', 'S'], ['PrintScreen']],
    keywords: ['screenshot', 'snip', 'capture', 'image'],
  },
];

const CATEGORY_ORDER: ShortcutCategory[] = [
  'Navigation',
  'Windows',
  'Workspaces',
  'Tools',
];

const CATEGORY_META: Record<
  ShortcutCategory,
  { icon: React.ComponentType<{ className?: string }>; label: string }
> = {
  Navigation: { icon: Compass, label: 'Navigation & System' },
  Windows: { icon: AppWindow, label: 'Window Management' },
  Workspaces: { icon: Layers, label: 'Workspaces & Desktop' },
  Tools: { icon: Wrench, label: 'Tools & Capture' },
};

function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true;
  if (target.isContentEditable) return true;
  return Boolean(target.closest('[contenteditable="true"]'));
}

export const ShortcutsModal: React.FC = () => {
  const { isOpen, close, toggle } = useShortcutsModalStore();
  const [query, setQuery] = useState('');
  const [selectedCategory, setSelectedCategory] = useState<ShortcutCategory | 'All'>('All');
  const searchInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      // Escape closes the modal when open
      if (e.key === 'Escape' && isOpen) {
        e.preventDefault();
        e.stopPropagation();
        soundEngine.playClick();
        close();
        return;
      }

      // Ctrl+/ or Cmd+/ toggles the overlay globally
      if ((e.ctrlKey || e.metaKey) && !e.altKey && (e.key === '/' || e.code === 'Slash')) {
        e.preventDefault();
        soundEngine.playClick();
        toggle();
        return;
      }

      // '?' toggles the overlay when not typing inside an input/textarea/contentEditable
      if (
        e.key === '?' &&
        !e.ctrlKey &&
        !e.metaKey &&
        !e.altKey &&
        !isEditableElement(e.target)
      ) {
        e.preventDefault();
        soundEngine.playClick();
        toggle();
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [isOpen, close, toggle]);

  useEffect(() => {
    if (isOpen) {
      const timer = setTimeout(() => {
        searchInputRef.current?.focus();
      }, 30);
      return () => clearTimeout(timer);
    } else {
      setQuery('');
      setSelectedCategory('All');
    }
  }, [isOpen]);

  const filteredByCategory = useMemo(() => {
    const q = query.trim().toLowerCase();
    const grouped = new Map<ShortcutCategory, ShortcutEntry[]>();

    for (const cat of CATEGORY_ORDER) {
      if (selectedCategory !== 'All' && selectedCategory !== cat) continue;
      const items = SHORTCUTS.filter((entry) => {
        if (entry.category !== cat) return false;
        if (!q) return true;
        const keysText = entry.keys.flat().join(' ').toLowerCase();
        const keywordsText = (entry.keywords ?? []).join(' ').toLowerCase();
        return (
          entry.label.toLowerCase().includes(q) ||
          entry.description.toLowerCase().includes(q) ||
          entry.category.toLowerCase().includes(q) ||
          keysText.includes(q) ||
          keywordsText.includes(q)
        );
      });
      if (items.length > 0) {
        grouped.set(cat, items);
      }
    }

    return grouped;
  }, [query, selectedCategory]);

  const totalVisible = useMemo(() => {
    let count = 0;
    filteredByCategory.forEach((items) => {
      count += items.length;
    });
    return count;
  }, [filteredByCategory]);

  if (!isOpen) return null;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Onyx OS Keyboard Shortcuts"
      onClick={() => {
        soundEngine.playClick();
        close();
      }}
      className="fixed inset-0 z-[10050] flex items-center justify-center bg-black/55 p-4 backdrop-blur-md animate-in fade-in duration-150"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="flex max-h-[84vh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl border border-border-strong bg-surface-panel/90 text-content-primary shadow-window backdrop-blur-2xl animate-in zoom-in-95 duration-150"
      >
        {/* Header */}
        <div className="flex items-center justify-between border-b border-border-subtle px-5 py-4">
          <div className="flex items-center gap-3">
            <div className="flex h-9 w-9 items-center justify-center rounded-xl border border-accent-primary/30 bg-accent-primary/15 text-accent-primary">
              <Keyboard className="h-4.5 w-4.5" />
            </div>
            <div>
              <h2 className="text-sm font-semibold tracking-tight text-content-primary">
                Keyboard Shortcuts
              </h2>
              <p className="text-[11px] text-content-secondary">
                Onyx OS global hotkeys & window controls ({totalVisible} shown)
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={() => {
              soundEngine.playClick();
              close();
            }}
            aria-label="Close keyboard shortcuts"
            className="flex h-8 w-8 items-center justify-center rounded-lg border border-transparent text-content-tertiary transition-colors hover:border-border-subtle hover:bg-surface-subtle hover:text-content-primary"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Search & Category Filter Bar */}
        <div className="flex flex-col gap-2.5 border-b border-border-subtle bg-surface-overlay/45 px-5 py-3 sm:flex-row sm:items-center sm:justify-between">
          <div className="relative flex-1">
            <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-content-tertiary" />
            <input
              ref={searchInputRef}
              type="text"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="Search shortcuts, actions, or keys (e.g. Spotlight, Alt, Snap)..."
              className="w-full rounded-xl border border-border-subtle bg-surface-panel/80 py-1.5 pl-9 pr-8 text-xs text-content-primary placeholder:text-content-tertiary outline-none transition-colors focus:border-accent-primary"
            />
            {query && (
              <button
                type="button"
                onClick={() => setQuery('')}
                aria-label="Clear search"
                className="absolute right-2.5 top-1/2 -translate-y-1/2 rounded p-0.5 text-content-tertiary hover:bg-surface-subtle hover:text-content-primary"
              >
                <X className="h-3 w-3" />
              </button>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-1">
            {(['All', ...CATEGORY_ORDER] as const).map((cat) => {
              const active = selectedCategory === cat;
              return (
                <button
                  key={cat}
                  type="button"
                  onClick={() => {
                    soundEngine.playClick();
                    setSelectedCategory(cat);
                  }}
                  className={`rounded-lg border px-2.5 py-1 text-[11px] font-medium transition-colors ${
                    active
                      ? 'border-accent-primary bg-accent-primary text-white shadow-sm'
                      : 'border-border-subtle bg-surface-panel/60 text-content-secondary hover:bg-surface-subtle hover:text-content-primary'
                  }`}
                >
                  {cat}
                </button>
              );
            })}
          </div>
        </div>

        {/* Shortcuts List */}
        <div className="flex-1 overflow-y-auto px-5 py-4">
          {filteredByCategory.size === 0 ? (
            <div className="flex flex-col items-center justify-center py-12 text-center">
              <div className="mb-2 flex h-10 w-10 items-center justify-center rounded-xl border border-border-subtle bg-surface-overlay text-content-tertiary">
                <Search className="h-4 w-4" />
              </div>
              <p className="text-xs font-medium text-content-primary">
                No shortcuts found for &ldquo;{query}&rdquo;
              </p>
              <p className="mt-1 text-[11px] text-content-tertiary">
                Try searching by action name or key like Ctrl, Alt, or Snap.
              </p>
            </div>
          ) : (
            <div className="grid grid-cols-1 gap-5 md:grid-cols-2">
              {Array.from(filteredByCategory.entries()).map(([category, items]) => {
                const { icon: CategoryIcon, label } = CATEGORY_META[category];
                return (
                  <section
                    key={category}
                    className="flex flex-col rounded-xl border border-border-subtle bg-surface-overlay/50 p-3.5"
                  >
                    <div className="mb-2.5 flex items-center gap-2 border-b border-border-subtle pb-2">
                      <CategoryIcon className="h-3.5 w-3.5 text-accent-primary" />
                      <h3 className="text-[11px] font-semibold uppercase tracking-wider text-content-secondary">
                        {label}
                      </h3>
                    </div>

                    <ul className="space-y-1.5">
                      {items.map((item) => (
                        <li
                          key={item.id}
                          className="flex items-center justify-between gap-3 rounded-lg px-2 py-1.5 transition-colors hover:bg-surface-subtle/70"
                        >
                          <div className="min-w-0 flex-1">
                            <div className="truncate text-xs font-medium text-content-primary">
                              {item.label}
                            </div>
                            <div className="truncate text-[10px] text-content-tertiary">
                              {item.description}
                            </div>
                          </div>

                          <div className="flex shrink-0 flex-wrap items-center justify-end gap-1.5">
                            {item.keys.map((combo, comboIdx) => (
                              <React.Fragment key={comboIdx}>
                                {comboIdx > 0 && (
                                  <span className="text-[10px] text-content-tertiary">/</span>
                                )}
                                <span className="inline-flex items-center gap-0.5">
                                  {combo.map((keyLabel, keyIdx) => (
                                    <React.Fragment key={keyIdx}>
                                      {keyIdx > 0 && (
                                        <span className="px-0.5 text-[9px] text-content-tertiary">
                                          +
                                        </span>
                                      )}
                                      <kbd className="inline-flex min-w-[22px] items-center justify-center rounded-md border border-border-strong bg-surface-panel px-1.5 py-0.5 font-mono text-[10px] font-medium text-content-primary shadow-sm">
                                        {keyLabel}
                                      </kbd>
                                    </React.Fragment>
                                  ))}
                                </span>
                              </React.Fragment>
                            ))}
                          </div>
                        </li>
                      ))}
                    </ul>
                  </section>
                );
              })}
            </div>
          )}
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between border-t border-border-subtle bg-surface-overlay/55 px-5 py-2.5 text-[11px] text-content-tertiary">
          <div className="flex items-center gap-2">
            <span>Toggle anytime with</span>
            <kbd className="rounded border border-border-strong bg-surface-panel px-1.5 py-0.5 font-mono text-[10px] text-content-primary">
              Ctrl
            </kbd>
            <span>+</span>
            <kbd className="rounded border border-border-strong bg-surface-panel px-1.5 py-0.5 font-mono text-[10px] text-content-primary">
              /
            </kbd>
            <span>or</span>
            <kbd className="rounded border border-border-strong bg-surface-panel px-1.5 py-0.5 font-mono text-[10px] text-content-primary">
              ?
            </kbd>
          </div>
          <div className="flex items-center gap-1.5">
            <kbd className="rounded border border-border-strong bg-surface-panel px-1.5 py-0.5 font-mono text-[10px] text-content-primary">
              Esc
            </kbd>
            <span>to close</span>
          </div>
        </div>
      </div>
    </div>
  );
};
