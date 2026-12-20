import React, { useState, useEffect, useRef, useMemo } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import {
  Wifi,
  WifiOff,
  Battery,
  BatteryCharging,
  Bell,
  Calendar as CalendarIcon,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  ChevronLeft,
  ChevronRight,
  Plus,
  Check,
  Target,
} from 'lucide-react';
import { useNotificationStore } from '@core/notifications/notificationStore';
import { soundEngine } from '@core/audio/soundEngine';
import { useControlCenterStore } from '@core/system/controlCenterStore';
import { useCopilotStore } from '@core/copilot/copilotStore';
import { usePersonalOsStore } from '@core/personal-os/personalOsStore';
import type { Mission, PersonalTask } from '@core/personal-os/types';

export interface SystemTrayProps {
  direction?: 'up' | 'down';
}

function toDateKey(date: Date): string {
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, '0');
  const d = String(date.getDate()).padStart(2, '0');
  return `${y}-${m}-${d}`;
}

function parseDateKeyToDate(key: string): Date {
  const parts = key.split('-').map(Number);
  return new Date(parts[0] || 2026, (parts[1] || 1) - 1, parts[2] || 1);
}

function resolveDueDateKey(raw: string | undefined, referenceNow: Date): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;

  const lower = trimmed.toLowerCase();
  if (lower === 'today') {
    return toDateKey(referenceNow);
  }
  if (lower === 'tomorrow') {
    const tmrw = new Date(referenceNow.getFullYear(), referenceNow.getMonth(), referenceNow.getDate() + 1);
    return toDateKey(tmrw);
  }

  // ISO YYYY-MM-DD or YYYY-MM-DDTHH:mm...
  const isoMatch = trimmed.match(/^(\d{4})-(\d{2})-(\d{2})/);
  if (isoMatch) {
    return `${isoMatch[1]}-${isoMatch[2]}-${isoMatch[3]}`;
  }

  // Short human dates like "Oct 28" or "Nov 02"
  const withYear = new Date(`${trimmed}, ${referenceNow.getFullYear()}`);
  if (!isNaN(withYear.getTime())) {
    return toDateKey(withYear);
  }

  return null;
}

function getLocalUtcOffset(): string {
  const offsetMin = -new Date().getTimezoneOffset();
  const sign = offsetMin >= 0 ? '+' : '-';
  const abs = Math.abs(offsetMin);
  const hours = Math.floor(abs / 60);
  const mins = abs % 60;
  return mins === 0
    ? `UTC${sign}${hours}`
    : `UTC${sign}${hours}:${String(mins).padStart(2, '0')}`;
}

export const SystemTray: React.FC<SystemTrayProps> = ({ direction = 'down' }) => {
  const { toggleCenter, notifications } = useNotificationStore();
  const unreadCount = notifications.filter((n) => !n.read).length;

  const tasks = usePersonalOsStore((s) => s.tasks);
  const missions = usePersonalOsStore((s) => s.missions);
  const addTask = usePersonalOsStore((s) => s.addTask);
  const toggleTask = usePersonalOsStore((s) => s.toggleTask);

  const [timeStr, setTimeStr] = useState('');
  const [dateStr, setDateStr] = useState('');
  const [isOnline, setIsOnline] = useState(navigator.onLine);
  const [batteryLevel, setBatteryLevel] = useState<number | null>(null);
  const [isCharging, setIsCharging] = useState<boolean>(false);
  const [showCalendar, setShowCalendar] = useState(false);

  const [viewMonth, setViewMonth] = useState(() => {
    const d = new Date();
    return new Date(d.getFullYear(), d.getMonth(), 1);
  });
  const [selectedDateKey, setSelectedDateKey] = useState(() => toDateKey(new Date()));
  const [quickTaskTitle, setQuickTaskTitle] = useState('');

  const calendarRef = useRef<HTMLDivElement>(null);

  // Time & Date ticker
  useEffect(() => {
    const updateTime = () => {
      const now = new Date();
      setTimeStr(
        now.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })
      );
      setDateStr(
        now.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric' })
      );
    };
    updateTime();
    const interval = setInterval(updateTime, 1000);
    return () => clearInterval(interval);
  }, []);

  // Online / Offline listener
  useEffect(() => {
    const handleOnline = () => setIsOnline(true);
    const handleOffline = () => setIsOnline(false);
    window.addEventListener('online', handleOnline);
    window.addEventListener('offline', handleOffline);
    return () => {
      window.removeEventListener('online', handleOnline);
      window.removeEventListener('offline', handleOffline);
    };
  }, []);

  // Web Battery API
  useEffect(() => {
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    const nav = navigator as any;
    if (!nav.getBattery) {
      setBatteryLevel(100);
      return;
    }
    let cancelled = false;
    let battery: {
      level: number;
      charging: boolean;
      addEventListener: (type: string, fn: () => void) => void;
      removeEventListener: (type: string, fn: () => void) => void;
    } | null = null;
    const onLevel = () => {
      if (!cancelled && battery) setBatteryLevel(Math.round(battery.level * 100));
    };
    const onCharging = () => {
      if (!cancelled && battery) setIsCharging(battery.charging);
    };
    nav
      .getBattery()
      .then((b: NonNullable<typeof battery>) => {
        if (cancelled) return;
        battery = b;
        setBatteryLevel(Math.round(b.level * 100));
        setIsCharging(b.charging);
        b.addEventListener('levelchange', onLevel);
        b.addEventListener('chargingchange', onCharging);
      })
      .catch(() => {
        if (!cancelled) setBatteryLevel(100);
      });
    return () => {
      cancelled = true;
      if (battery) {
        battery.removeEventListener('levelchange', onLevel);
        battery.removeEventListener('chargingchange', onCharging);
      }
    };
  }, []);

  // Outside click for calendar popover
  useEffect(() => {
    const handleOutside = (e: MouseEvent) => {
      if (calendarRef.current && !calendarRef.current.contains(e.target as Node)) {
        setShowCalendar(false);
      }
    };
    if (showCalendar) window.addEventListener('mousedown', handleOutside);
    return () => window.removeEventListener('mousedown', handleOutside);
  }, [showCalendar]);

  const todayDate = new Date();
  const todayKey = toDateKey(todayDate);
  const utcOffsetLabel = useMemo(() => getLocalUtcOffset(), []);

  // Index Personal OS tasks & missions by YYYY-MM-DD date key
  const agendaByDate = useMemo(() => {
    const map = new Map<string, { tasks: PersonalTask[]; missions: Mission[] }>();
    const refNow = new Date();

    const ensure = (key: string) => {
      let entry = map.get(key);
      if (!entry) {
        entry = { tasks: [], missions: [] };
        map.set(key, entry);
      }
      return entry;
    };

    for (const task of tasks) {
      const key = resolveDueDateKey(task.dueDate, refNow);
      if (key) {
        ensure(key).tasks.push(task);
      }
    }

    for (const mission of missions) {
      const key = resolveDueDateKey(mission.deadline, refNow);
      if (key) {
        ensure(key).missions.push(mission);
      }
    }

    return map;
  }, [tasks, missions]);

  const viewYear = viewMonth.getFullYear();
  const viewMonthIdx = viewMonth.getMonth();
  const monthLabel = viewMonth.toLocaleString('default', { month: 'long', year: 'numeric' });
  const firstDayOfWeek = new Date(viewYear, viewMonthIdx, 1).getDay();
  const daysInMonth = new Date(viewYear, viewMonthIdx + 1, 0).getDate();

  const handlePrevMonth = () => {
    soundEngine.playClick();
    setViewMonth(new Date(viewYear, viewMonthIdx - 1, 1));
  };

  const handleNextMonth = () => {
    soundEngine.playClick();
    setViewMonth(new Date(viewYear, viewMonthIdx + 1, 1));
  };

  const handleJumpToday = () => {
    soundEngine.playClick();
    const now = new Date();
    setViewMonth(new Date(now.getFullYear(), now.getMonth(), 1));
    setSelectedDateKey(toDateKey(now));
  };

  const handleQuickAddTask = (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = quickTaskTitle.trim();
    if (!trimmed) return;

    addTask({
      title: trimmed,
      category: 'personal',
      priority: 'medium',
      completed: false,
      dueDate: selectedDateKey,
      tags: ['Calendar'],
    });
    soundEngine.playClick();
    setQuickTaskTitle('');
  };

  const selectedAgenda = agendaByDate.get(selectedDateKey) || { tasks: [], missions: [] };
  const selectedDateObj = parseDateKeyToDate(selectedDateKey);
  const selectedDateLabel =
    selectedDateKey === todayKey
      ? `Today · ${selectedDateObj.toLocaleDateString([], { month: 'short', day: 'numeric' })}`
      : selectedDateObj.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric' });

  return (
    <div className="flex items-center gap-1.5 select-none">
      {/* Network Indicator (Wi-Fi) */}
      <button
        data-control-center-trigger
        onClick={() => {
          soundEngine.playClick();
          useControlCenterStore.getState().toggleControlCenter();
        }}
        title={isOnline ? 'Wi-Fi: Connected (Click for Control Center)' : 'Wi-Fi: Disconnected (Click for Control Center)'}
        className="flex items-center rounded-md p-1.5 text-content-secondary hover:bg-surface-subtle hover:text-content-primary transition-colors cursor-pointer"
      >
        {isOnline ? (
          <Wifi className="h-3.5 w-3.5 text-content-secondary" />
        ) : (
          <WifiOff className="h-3.5 w-3.5 text-rose-400" />
        )}
      </button>

      {/* Battery Indicator */}
      <button
        data-control-center-trigger
        onClick={() => {
          soundEngine.playClick();
          useControlCenterStore.getState().toggleControlCenter();
        }}
        title={`Battery: ${batteryLevel ?? 100}% ${isCharging ? '(Charging)' : ''} (Click for Control Center)`}
        className="flex items-center gap-1 rounded-md p-1.5 text-content-secondary hover:bg-surface-subtle hover:text-content-primary transition-colors cursor-pointer"
      >
        {isCharging ? (
          <BatteryCharging className="h-3.5 w-3.5 text-emerald-400" />
        ) : (
          <Battery className="h-3.5 w-3.5" />
        )}
        <span className="font-mono text-[10px] hidden sm:inline">
          {batteryLevel ?? 100}%
        </span>
      </button>

      {/* Control Center Quick Hub */}
      <button
        data-control-center-trigger
        onClick={() => {
          soundEngine.playClick();
          useControlCenterStore.getState().toggleControlCenter();
        }}
        title="Control Center (Brightness, Audio, Focus, Theme)"
        className="rounded-md p-1.5 text-content-secondary hover:bg-surface-subtle hover:text-content-primary transition-colors"
      >
        <SlidersHorizontal className="h-3.5 w-3.5" />
      </button>

      {/* Onyx AI Copilot */}
      <button
        onClick={() => {
          soundEngine.playClick();
          useCopilotStore.getState().toggleCopilot();
        }}
        title="Onyx Copilot (Ctrl+J)"
        className="rounded-md p-1.5 text-content-secondary hover:bg-surface-subtle hover:text-accent-primary transition-colors"
      >
        <Sparkles className="h-3.5 w-3.5" />
      </button>

      {/* Notification Center Trigger */}
      <button
        onClick={toggleCenter}
        title="Notifications"
        className="relative rounded-md p-1.5 text-content-secondary hover:bg-surface-subtle hover:text-content-primary transition-colors"
      >
        <Bell className="h-3.5 w-3.5" />
        {unreadCount > 0 && (
          <span className="absolute top-1 right-1 h-1.5 w-1.5 rounded-full bg-accent-primary" />
        )}
      </button>

      {/* Live Date & Clock with Interactive Calendar Agenda Popover */}
      <div ref={calendarRef} className="relative ml-0.5">
        <button
          onClick={() => {
            soundEngine.playClick();
            setShowCalendar((prev) => !prev);
          }}
          className={`flex items-center gap-1.5 rounded-md px-2 py-1 font-mono text-xs transition-colors ${
            showCalendar
              ? 'bg-surface-subtle text-accent-primary font-medium'
              : 'text-content-primary hover:bg-surface-subtle/60'
          }`}
        >
          <span className="hidden md:inline text-content-tertiary">{dateStr}</span>
          <span className="font-medium">{timeStr}</span>
        </button>

        <AnimatePresence>
          {showCalendar && (
            <motion.div
              initial={{ opacity: 0, y: direction === 'up' ? 6 : -6, scale: 0.97 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, y: direction === 'up' ? 6 : -6, scale: 0.97 }}
              transition={{ type: 'spring', stiffness: 420, damping: 30 }}
              className={`absolute right-0 ${
                direction === 'up' ? 'bottom-10' : 'top-9'
              } z-[9500] w-[304px] rounded-2xl border border-border-subtle bg-surface-panel/95 p-3.5 text-xs text-content-primary shadow-2xl backdrop-blur-2xl`}
            >
              {/* Month Navigation Header */}
              <div className="flex items-center justify-between border-b border-border-subtle pb-2.5 mb-2.5">
                <div className="flex items-center gap-1.5">
                  <CalendarIcon className="h-3.5 w-3.5 text-accent-primary" />
                  <span className="font-semibold text-xs text-content-primary">{monthLabel}</span>
                </div>
                <div className="flex items-center gap-1">
                  <button
                    onClick={handleJumpToday}
                    className="rounded-md border border-border-subtle bg-surface-subtle/60 px-1.5 py-0.5 font-mono text-[10px] text-content-secondary hover:bg-surface-subtle hover:text-content-primary transition-colors"
                  >
                    Today
                  </button>
                  <button
                    onClick={handlePrevMonth}
                    title="Previous month"
                    className="rounded-md p-1 text-content-secondary hover:bg-surface-subtle hover:text-content-primary transition-colors"
                  >
                    <ChevronLeft className="h-3.5 w-3.5" />
                  </button>
                  <button
                    onClick={handleNextMonth}
                    title="Next month"
                    className="rounded-md p-1 text-content-secondary hover:bg-surface-subtle hover:text-content-primary transition-colors"
                  >
                    <ChevronRight className="h-3.5 w-3.5" />
                  </button>
                </div>
              </div>

              {/* Days of week header */}
              <div className="grid grid-cols-7 gap-1 text-center font-mono text-[10px] text-content-tertiary mb-1.5">
                {['Su', 'Mo', 'Tu', 'We', 'Th', 'Fr', 'Sa'].map((d) => (
                  <div key={d}>{d}</div>
                ))}
              </div>

              {/* Real Month Grid with First-Day Padding & Personal OS Agenda Dots */}
              <div className="grid grid-cols-7 gap-1 text-center font-mono text-[11px]">
                {Array.from({ length: firstDayOfWeek }).map((_, idx) => (
                  <div key={`pad-${idx}`} className="h-8" />
                ))}

                {Array.from({ length: daysInMonth }).map((_, idx) => {
                  const dayNum = idx + 1;
                  const cellDate = new Date(viewYear, viewMonthIdx, dayNum);
                  const cellKey = toDateKey(cellDate);
                  const isToday = cellKey === todayKey;
                  const isSelected = cellKey === selectedDateKey;
                  const dayItems = agendaByDate.get(cellKey);
                  const hasTasks = (dayItems?.tasks.length ?? 0) > 0;
                  const hasMissions = (dayItems?.missions.length ?? 0) > 0;

                  return (
                    <button
                      key={cellKey}
                      type="button"
                      onClick={() => {
                        soundEngine.playClick();
                        setSelectedDateKey(cellKey);
                      }}
                      className={`relative h-8 w-full flex flex-col items-center justify-center rounded-lg transition-all ${
                        isToday
                          ? 'bg-accent-primary text-white font-bold shadow-sm'
                          : isSelected
                          ? 'bg-surface-subtle text-content-primary font-semibold ring-1 ring-accent-primary/70'
                          : 'text-content-secondary hover:bg-surface-subtle/70 hover:text-content-primary'
                      }`}
                    >
                      <span className="leading-none">{dayNum}</span>
                      {(hasTasks || hasMissions) && (
                        <span className="mt-0.5 flex items-center gap-0.5">
                          {hasTasks && (
                            <span
                              className={`h-1 w-1 rounded-full ${
                                isToday ? 'bg-white' : 'bg-accent-primary'
                              }`}
                            />
                          )}
                          {hasMissions && (
                            <span
                              className={`h-1 w-1 rounded-full ${
                                isToday ? 'bg-emerald-200' : 'bg-emerald-400'
                              }`}
                            />
                          )}
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>

              {/* Selected Date Agenda Drawer */}
              <div className="mt-3 pt-2.5 border-t border-border-subtle/80">
                <div className="flex items-center justify-between mb-2">
                  <span className="font-semibold text-[11px] text-content-primary">
                    {selectedDateLabel}
                  </span>
                  <span className="font-mono text-[10px] text-content-tertiary">
                    {selectedAgenda.tasks.length + selectedAgenda.missions.length} item
                    {selectedAgenda.tasks.length + selectedAgenda.missions.length === 1 ? '' : 's'}
                  </span>
                </div>

                <div className="max-h-32 overflow-y-auto space-y-1.5 pr-0.5">
                  {selectedAgenda.missions.map((mission) => (
                    <div
                      key={mission.id}
                      className="flex items-center justify-between gap-2 rounded-lg border border-border-subtle/70 bg-surface-subtle/40 px-2 py-1.5"
                    >
                      <div className="flex items-center gap-1.5 min-w-0">
                        <Target className="h-3 w-3 shrink-0 text-emerald-400" />
                        <span className="truncate text-[11px] font-medium text-content-primary">
                          {mission.title}
                        </span>
                      </div>
                      <span className="shrink-0 font-mono text-[9px] text-emerald-400">
                        {mission.progress}%
                      </span>
                    </div>
                  ))}

                  {selectedAgenda.tasks.map((task) => (
                    <button
                      key={task.id}
                      type="button"
                      onClick={() => {
                        soundEngine.playClick();
                        toggleTask(task.id);
                      }}
                      className="flex w-full items-center gap-2 rounded-lg border border-border-subtle/60 bg-surface-subtle/30 px-2 py-1.5 text-left hover:bg-surface-subtle/70 transition-colors"
                    >
                      <span
                        className={`flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded border transition-colors ${
                          task.completed
                            ? 'border-accent-primary bg-accent-primary text-white'
                            : 'border-border-strong bg-transparent'
                        }`}
                      >
                        {task.completed && <Check className="h-2.5 w-2.5" />}
                      </span>
                      <span
                        className={`flex-1 truncate text-[11px] ${
                          task.completed
                            ? 'line-through text-content-tertiary'
                            : 'text-content-primary'
                        }`}
                      >
                        {task.title}
                      </span>
                    </button>
                  ))}

                  {selectedAgenda.tasks.length === 0 && selectedAgenda.missions.length === 0 && (
                    <div className="py-2 text-center font-mono text-[10px] text-content-tertiary">
                      No tasks or missions scheduled
                    </div>
                  )}
                </div>

                {/* Quick-add task for selected date */}
                <form onSubmit={handleQuickAddTask} className="mt-2 flex items-center gap-1.5">
                  <input
                    type="text"
                    value={quickTaskTitle}
                    onChange={(e) => setQuickTaskTitle(e.target.value)}
                    placeholder="Quick-add task for this day..."
                    className="flex-1 rounded-lg border border-border-subtle bg-surface-overlay/80 px-2.5 py-1.5 text-[11px] text-content-primary placeholder:text-content-tertiary outline-none focus:border-accent-primary transition-colors"
                  />
                  <button
                    type="submit"
                    disabled={!quickTaskTitle.trim()}
                    title="Add task"
                    className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-accent-primary text-white disabled:opacity-40 hover:opacity-90 transition-opacity"
                  >
                    <Plus className="h-3.5 w-3.5" />
                  </button>
                </form>
              </div>

              {/* Footer */}
              <div className="mt-3 pt-2 border-t border-border-subtle/60 flex items-center justify-between font-mono text-[10px] text-content-tertiary">
                <div className="flex items-center gap-1.5">
                  <ShieldCheck className="h-3.5 w-3.5 text-emerald-400" />
                  <span>Kernel Normal</span>
                </div>
                <span>{utcOffsetLabel}</span>
              </div>
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    </div>
  );
};
