import React, { useState, useEffect, useRef, useCallback } from 'react';
import {
  Cpu,
  Play,
  Square,
  RotateCcw,
  Monitor,
  Terminal as TerminalIcon,
  Network,
  HardDrive,
  ShieldCheck,
  Trash2,
  Send,
  PanelRightClose,
  PanelRightOpen,
  Layers,
} from 'lucide-react';
import type { AppManifest, AppProps } from '@contracts/app';

type VmMode = 'bios' | 'uefi' | 'gui-bios' | 'gui-uefi';

interface KernelStatus {
  running: boolean;
  mode: VmMode;
  pid: number | null;
  startedAt: number | null;
  uptimeSec: number;
  images: {
    bios: boolean;
    uefi: boolean;
    data: boolean;
  };
}

interface QuickActionGroup {
  title: string;
  icon: React.FC<{ className?: string }>;
  commands: Array<{ label: string; cmd: string; hint: string }>;
}

const QUICK_GROUPS: QuickActionGroup[] = [
  {
    title: 'Kernel & Hardware',
    icon: ShieldCheck,
    commands: [
      { label: 'Run 20/20 ktest', cmd: 'ktest\n', hint: 'Full Ring-0/3 + HW suite' },
      { label: 'neofetch', cmd: 'neofetch\n', hint: 'System telemetry card' },
      { label: 'top -n 1', cmd: 'top -n 1\n', hint: 'Live resource snapshot' },
      { label: 'lspci', cmd: 'lspci\n', hint: 'PCI bus enumeration' },
      { label: 'meminfo', cmd: 'meminfo\n', hint: 'RAM + 16 MiB heap' },
      { label: 'mouse', cmd: 'mouse\n', hint: 'PS/2 IRQ12 status' },
    ],
  },
  {
    title: 'E1000 TCP/IP Stack',
    icon: Network,
    commands: [
      { label: 'netinfo', cmd: 'netinfo\n', hint: 'E1000 RX/TX DMA stats' },
      { label: 'ping 10.0.2.2', cmd: 'ping 10.0.2.2 3\n', hint: 'Real IPv4 ICMP Echo' },
      { label: 'arp', cmd: 'arp\n', hint: 'Kernel ARP table' },
      { label: 'dns example.com', cmd: 'dns example.com\n', hint: 'UDP RFC1035 lookup' },
    ],
  },
  {
    title: 'Ring-3 & Scheduler',
    icon: Layers,
    commands: [
      { label: 'schedtest', cmd: 'schedtest\n', hint: '3-thread x86_64 ctx-sw' },
      { label: 'sched', cmd: 'sched\n', hint: 'Thread table + RSP' },
      { label: 'netping.elf', cmd: 'exec /bin/netping.elf\n', hint: 'Ring-3 ICMP syscall' },
      { label: 'sysprobe.elf', cmd: 'exec /bin/sysprobe.elf\n', hint: 'Ring-3 v2.0 syscalls' },
      { label: 'bench.elf', cmd: 'exec /bin/bench.elf\n', hint: '100 Ring-3 int 0x80s' },
      { label: 'fault.elf', cmd: 'exec /bin/fault.elf\n', hint: 'Isolated #GP (-13)' },
    ],
  },
  {
    title: 'OnyxFS & Desktop',
    icon: HardDrive,
    commands: [
      { label: 'df', cmd: 'df\n', hint: 'VFS & OnyxFS usage' },
      { label: 'ls /disk', cmd: 'ls /disk\n', hint: 'Persistent ATA files' },
      { label: 'cat /proc/sched', cmd: 'cat /proc/sched\n', hint: 'ProcFS live threads' },
      { label: 'Launch GUI (gui)', cmd: 'gui\n', hint: 'Start bare-metal WM' },
      { label: 'ACPI Shutdown', cmd: 'shutdown\n', hint: 'Clean QEMU poweroff' },
    ],
  },
];

function classifyLine(line: string): string {
  if (line.includes('[PASS]') || line.includes('[ OK ]') || line.includes('KTEST SUMMARY: 20/20')) {
    return 'text-emerald-400';
  }
  if (line.includes('[FAIL]') || line.includes('[KERNEL PANIC]') || line.includes('[USER FAULT]')) {
    return 'text-rose-400';
  }
  if (line.includes('bytes from') || line.includes('ICMP Echo Reply')) {
    return 'text-cyan-300';
  }
  if (line.startsWith('[hypervisor]') || line.includes('=== Onyx') || line.includes('=== ONYX')) {
    return 'text-indigo-300 font-semibold';
  }
  if (line.includes('onyx@kernel:')) {
    return 'text-amber-300';
  }
  return 'text-neutral-200';
}

const KernelVmApp: React.FC<AppProps> = () => {
  const [status, setStatus] = useState<KernelStatus>({
    running: false,
    mode: 'bios',
    pid: null,
    startedAt: null,
    uptimeSec: 0,
    images: { bios: true, uefi: true, data: true },
  });
  const [selectedMode, setSelectedMode] = useState<VmMode>('bios');
  const [output, setOutput] = useState<string>(
    '[hypervisor] Onyx Kernel v2.0.0 Live QEMU Hypervisor ready.\n' +
      '[hypervisor] Click "Boot Kernel" to start bare-metal x86_64 Rust OS (BIOS, UEFI/OVMF, or Native GUI Window).\n'
  );
  const [cmdInput, setCmdInput] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [showSidebar, setShowSidebar] = useState(true);
  const [uptimeDisplay, setUptimeDisplay] = useState(0);

  const consoleRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  // Connect to live SSE stream from Vite QEMU hypervisor bridge
  useEffect(() => {
    let es: EventSource | null = null;
    try {
      es = new EventSource('/api/kernel/stream');
      es.onmessage = (evt) => {
        try {
          const msg = JSON.parse(evt.data);
          if (msg.type === 'init') {
            if (msg.status) {
              setStatus(msg.status);
              setSelectedMode(msg.status.mode || 'bios');
            }
            if (typeof msg.history === 'string' && msg.history.length > 0) {
              setOutput(msg.history);
            }
          } else if (msg.type === 'reset') {
            setOutput('');
            if (msg.status) setStatus(msg.status);
          } else if (msg.type === 'chunk' && typeof msg.text === 'string') {
            setOutput((prev) => {
              const next = prev + msg.text;
              return next.length > 80000 ? next.slice(next.length - 80000) : next;
            });
          } else if (msg.type === 'status' && msg.status) {
            setStatus(msg.status);
          }
        } catch {}
      };
      es.onerror = () => {
        // Keep UI usable even if dev server restarts
      };
    } catch {}

    return () => {
      es?.close();
    };
  }, []);

  // Live uptime ticker while running
  useEffect(() => {
    if (!status.running || !status.startedAt) {
      setUptimeDisplay(0);
      return;
    }
    const update = () => {
      setUptimeDisplay(Math.max(0, Math.floor((Date.now() - (status.startedAt || Date.now())) / 1000)));
    };
    update();
    const timer = window.setInterval(update, 1000);
    return () => window.clearInterval(timer);
  }, [status.running, status.startedAt]);

  // Auto-scroll console to bottom on new kernel output
  useEffect(() => {
    if (consoleRef.current) {
      consoleRef.current.scrollTop = consoleRef.current.scrollHeight;
    }
  }, [output]);

  const sendRawInput = useCallback(async (data: string) => {
    try {
      const resp = await fetch('/api/kernel/input', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ data }),
      });
      if (!resp.ok) {
        const json = await resp.json().catch(() => ({}));
        setError(json.error || 'Failed to send input to QEMU');
      } else {
        setError(null);
      }
    } catch {
      setError('Cannot reach Vite Kernel VM bridge (/api/kernel/input). Run via `npm run dev`.');
    }
  }, []);

  const handleStart = async (modeOverride?: VmMode) => {
    const mode = modeOverride ?? selectedMode;
    setSelectedMode(mode);
    setBusy(true);
    setError(null);
    try {
      const resp = await fetch('/api/kernel/start', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ mode }),
      });
      const json = await resp.json();
      if (!resp.ok || !json.ok) {
        setError(json.error || 'Failed to boot QEMU');
      } else if (json.status) {
        setStatus(json.status);
        setTimeout(() => inputRef.current?.focus(), 100);
      }
    } catch {
      setError('Kernel VM bridge unavailable (requires local Vite dev server with WSL QEMU).');
    } finally {
      setBusy(false);
    }
  };

  const handleStop = async () => {
    setBusy(true);
    setError(null);
    try {
      const resp = await fetch('/api/kernel/stop', { method: 'POST' });
      const json = await resp.json();
      if (json.status) setStatus(json.status);
    } catch {
      setError('Failed to stop QEMU VM');
    } finally {
      setBusy(false);
    }
  };

  const handleSendLine = async (e?: React.FormEvent) => {
    if (e) e.preventDefault();
    if (!status.running) return;
    const payload = `${cmdInput}\n`;
    setCmdInput('');
    await sendRawInput(payload);
  };

  const handleConsoleKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (!status.running) return;
    if (e.ctrlKey && e.key.toLowerCase() === 'c') {
      e.preventDefault();
      void sendRawInput('\x03');
      return;
    }
    if (e.ctrlKey && e.key.toLowerCase() === 'l') {
      e.preventDefault();
      void sendRawInput('\x0c');
      return;
    }
    if (e.key === 'Enter') {
      e.preventDefault();
      void sendRawInput('\n');
    } else if (e.key === 'Backspace') {
      e.preventDefault();
      void sendRawInput('\x08');
    } else if (e.key === 'Tab') {
      e.preventDefault();
      void sendRawInput('\t');
    } else if (e.key === 'Escape') {
      e.preventDefault();
      void sendRawInput('\x1b\x1b');
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      void sendRawInput('\x1b[A');
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      void sendRawInput('\x1b[B');
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      void sendRawInput(e.key);
    }
  };

  const normalizedLines = output.replace(/\r/g, '').split('\n');

  return (
    <div className="flex h-full w-full flex-col bg-[#08090d] text-neutral-100 select-none">
      {/* Hardware Control Toolbar */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-white/[0.08] bg-[#0e1017] px-3 py-2">
        <div className="flex items-center gap-2.5">
          <div className="flex items-center gap-1.5 rounded-lg border border-white/10 bg-[#151824] px-2.5 py-1">
            <span
              className={`h-2 w-2 rounded-full ${
                status.running ? 'bg-emerald-400 shadow-[0_0_8px_#34d399]' : 'bg-neutral-500'
              }`}
            />
            <span className="font-mono text-[11px] font-semibold tracking-wide text-neutral-200">
              {status.running ? `LIVE · ${status.mode.toUpperCase()}` : 'POWERED OFF'}
            </span>
            {status.running && (
              <span className="font-mono text-[10px] text-neutral-400">
                {Math.floor(uptimeDisplay / 60)}m {uptimeDisplay % 60}s
              </span>
            )}
          </div>

          <select
            value={selectedMode}
            onChange={(e) => setSelectedMode(e.target.value as VmMode)}
            className="rounded-lg border border-white/10 bg-[#141722] px-2 py-1 font-mono text-[11px] text-neutral-200 outline-none focus:border-indigo-400"
            title="Select QEMU boot mode"
          >
            <option value="bios">BIOS (Serial Console)</option>
            <option value="uefi">UEFI / OVMF (Serial Console)</option>
            <option value="gui-bios">BIOS + Native GUI Window (GTK)</option>
            <option value="gui-uefi">UEFI + Native GUI Window (GTK)</option>
          </select>
        </div>

        <div className="flex items-center gap-1.5">
          <button
            onClick={() => handleStart()}
            disabled={busy}
            className="flex items-center gap-1.5 rounded-lg bg-emerald-600/90 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-emerald-500 disabled:opacity-50 transition-colors"
            title="Boot or Cold Reboot Onyx Kernel in QEMU"
          >
            {status.running ? <RotateCcw className="h-3.5 w-3.5" /> : <Play className="h-3.5 w-3.5" />}
            {status.running ? 'Reboot' : 'Boot Kernel'}
          </button>

          <button
            onClick={() => handleStart('gui-bios')}
            disabled={busy}
            className="flex items-center gap-1.5 rounded-lg border border-indigo-400/30 bg-indigo-500/20 px-2.5 py-1 text-[11px] font-medium text-indigo-200 hover:bg-indigo-500/30 disabled:opacity-50 transition-colors"
            title="Launch Native WSLg QEMU Graphical Window with PS/2 Mouse Desktop"
          >
            <Monitor className="h-3.5 w-3.5" />
            GUI Window
          </button>

          <button
            onClick={handleStop}
            disabled={busy || !status.running}
            className="flex items-center gap-1 rounded-lg border border-rose-500/30 bg-rose-500/15 px-2.5 py-1 text-[11px] font-medium text-rose-300 hover:bg-rose-500/25 disabled:opacity-40 transition-colors"
            title="Power Off QEMU VM"
          >
            <Square className="h-3 w-3" />
            Stop
          </button>

          <button
            onClick={() => setOutput('')}
            className="rounded-lg border border-white/10 bg-white/[0.04] p-1.5 text-neutral-400 hover:bg-white/10 hover:text-white transition-colors"
            title="Clear Console Buffer"
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>

          <button
            onClick={() => setShowSidebar((s) => !s)}
            className="rounded-lg border border-white/10 bg-white/[0.04] p-1.5 text-neutral-400 hover:bg-white/10 hover:text-white transition-colors"
            title="Toggle Quick-Test Deck"
          >
            {showSidebar ? <PanelRightClose className="h-3.5 w-3.5" /> : <PanelRightOpen className="h-3.5 w-3.5" />}
          </button>
        </div>
      </div>

      {error && (
        <div className="border-b border-rose-500/30 bg-rose-950/50 px-3 py-1.5 font-mono text-[11px] text-rose-200">
          {error}
        </div>
      )}

      {/* Main Split Workspace */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {/* Live COM1 Serial Console */}
        <div className="flex min-w-0 flex-1 flex-col">
          <div
            ref={consoleRef}
            tabIndex={0}
            onKeyDown={handleConsoleKeyDown}
            className="flex-1 overflow-y-auto bg-[#06070b] p-3 font-mono text-[12px] leading-[1.45] outline-none select-text cursor-text"
          >
            {normalizedLines.map((line, idx) => (
              <div key={idx} className={`whitespace-pre-wrap break-all ${classifyLine(line)}`}>
                {line || '\u00A0'}
              </div>
            ))}
          </div>

          {/* Direct Serial Command Bar */}
          <form
            onSubmit={handleSendLine}
            className="flex items-center gap-2 border-t border-white/[0.08] bg-[#0e1017] px-3 py-2"
          >
            <TerminalIcon className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
            <input
              ref={inputRef}
              type="text"
              value={cmdInput}
              onChange={(e) => setCmdInput(e.target.value)}
              disabled={!status.running}
              placeholder={
                status.running
                  ? "Send command to COM1 serial (or click console above for live keystrokes / Tab / Ctrl+C)..."
                  : 'Boot Kernel VM above to interact with Onyx Kernel v2.0.0...'
              }
              className="flex-1 bg-transparent font-mono text-xs text-white placeholder:text-neutral-500 outline-none disabled:opacity-50"
            />
            <button
              type="button"
              disabled={!status.running}
              onClick={() => void sendRawInput('\x03')}
              className="rounded-md border border-white/10 bg-white/[0.05] px-2 py-1 font-mono text-[10px] text-neutral-300 hover:bg-white/10 disabled:opacity-40"
              title="Send Ctrl+C"
            >
              ^C
            </button>
            <button
              type="submit"
              disabled={!status.running}
              className="flex items-center gap-1 rounded-md bg-indigo-600 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-indigo-500 disabled:opacity-40"
            >
              <Send className="h-3 w-3" />
              Send
            </button>
          </form>
        </div>

        {/* Right Quick-Test Deck */}
        {showSidebar && (
          <div className="w-60 shrink-0 overflow-y-auto border-l border-white/[0.08] bg-[#0c0e15] p-2.5 space-y-3">
            <div className="rounded-lg border border-white/[0.08] bg-[#121520] p-2 font-mono text-[10px] text-neutral-400 space-y-1">
              <div className="flex items-center justify-between text-neutral-200 font-semibold">
                <span>Onyx Kernel v2.0.0</span>
                <span className="text-indigo-400">x86_64</span>
              </div>
              <div>BIOS: {status.images.bios ? 'Ready' : 'Missing'} · UEFI: {status.images.uefi ? 'Ready' : 'Missing'}</div>
              <div>NIC: Intel E1000 (10.0.2.15)</div>
              <div>Disk: ATA Slave OnyxFS 16M</div>
            </div>

            {QUICK_GROUPS.map((group) => {
              const Icon = group.icon;
              return (
                <div key={group.title} className="space-y-1">
                  <div className="flex items-center gap-1.5 px-1 text-[10px] font-semibold uppercase tracking-wider text-neutral-400">
                    <Icon className="h-3 w-3 text-indigo-400" />
                    <span>{group.title}</span>
                  </div>
                  <div className="grid grid-cols-1 gap-1">
                    {group.commands.map((item) => (
                      <button
                        key={item.label}
                        disabled={!status.running}
                        onClick={() => void sendRawInput(item.cmd)}
                        className="flex flex-col items-start rounded-lg border border-white/[0.06] bg-[#131622] px-2 py-1.5 text-left hover:border-indigo-400/40 hover:bg-[#191d2d] disabled:opacity-40 transition-colors"
                      >
                        <span className="font-mono text-[11px] font-medium text-neutral-100">
                          {item.label}
                        </span>
                        <span className="text-[10px] text-neutral-400">{item.hint}</span>
                      </button>
                    ))}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
};

export const kernelVmManifest: AppManifest = {
  id: 'kernel-vm',
  name: 'Kernel VM',
  description: 'Live bare-metal Onyx Kernel v2.0.0 x86_64 QEMU hypervisor console & hardware deck.',
  category: 'development',
  icon: Cpu,
  defaultSize: { width: 920, height: 580 },
  constraints: { minWidth: 640, minHeight: 400, maxWidth: 1500, maxHeight: 1000 },
  allowMultipleInstances: false,
  permissions: [],
  component: KernelVmApp,
};
