import React, { useState, useRef, useEffect } from 'react';
import { motion, AnimatePresence } from 'motion/react';
import {
  Sparkles,
  X,
  Send,
  Trash2,
  Copy,
  Check,
  Terminal,
  Code2,
  Activity,
  Cpu,
  Settings,
  Eye,
  EyeOff,
  CheckCircle2,
  AlertCircle,
  LayoutGrid,
  KeyRound,
} from 'lucide-react';
import { useCopilotStore, type CopilotProvider } from '@core/copilot/copilotStore';
import { useWindowStore } from '@core/window/windowStore';
import { soundEngine } from '@core/audio/soundEngine';

const PROVIDER_OPTIONS: Array<{ id: CopilotProvider; label: string }> = [
  { id: 'local', label: 'Local Smart' },
  { id: 'openai', label: 'OpenAI-Compat' },
  { id: 'gemini', label: 'Gemini' },
];

export const CopilotDrawer: React.FC = () => {
  const {
    isOpen,
    closeCopilot,
    messages,
    isThinking,
    sendMessage,
    clearHistory,
    apiConfig,
    updateApiConfig,
  } = useCopilotStore();
  const { activeWindowId, windows } = useWindowStore();

  const [inputVal, setInputVal] = useState('');
  const [copiedId, setCopiedId] = useState<string | null>(null);
  const [showSettings, setShowSettings] = useState(false);
  const [showKey, setShowKey] = useState(false);
  const messagesEndRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  const activeWin = activeWindowId ? windows[activeWindowId] : undefined;

  useEffect(() => {
    if (isOpen) {
      const timer = setTimeout(() => inputRef.current?.focus(), 150);
      return () => clearTimeout(timer);
    }
    setShowSettings(false);
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen) return;
    const handleEsc = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        if (showSettings) {
          setShowSettings(false);
        } else {
          closeCopilot();
        }
      }
    };
    window.addEventListener('keydown', handleEsc);
    return () => window.removeEventListener('keydown', handleEsc);
  }, [isOpen, showSettings, closeCopilot]);

  useEffect(() => {
    messagesEndRef.current?.scrollIntoView({ behavior: 'smooth' });
  }, [messages, isThinking]);

  const handleSend = () => {
    if (!inputVal.trim() || isThinking) return;
    soundEngine.playClick();
    const txt = inputVal;
    setInputVal('');
    void sendMessage(txt);
  };

  const handleCopyCode = (id: string, code: string) => {
    navigator.clipboard.writeText(code);
    soundEngine.playClick();
    setCopiedId(id);
    setTimeout(() => setCopiedId(null), 2000);
  };

  const promptChips = [
    { label: 'Explain Active Window', icon: Code2, prompt: 'Explain the active window and context' },
    { label: 'Onyx Terminal Script', icon: Terminal, prompt: 'Generate an Onyx Terminal script' },
    { label: 'Tile Windows', icon: LayoutGrid, prompt: 'Tile windows' },
    { label: 'System Health Check', icon: Activity, prompt: 'Run a system health and process diagnosis' },
  ];

  const isRemoteActive = apiConfig.provider !== 'local' && apiConfig.apiKey.trim().length > 0;
  const providerBadge =
    apiConfig.provider === 'local'
      ? 'Local Smart'
      : apiConfig.provider === 'gemini'
      ? isRemoteActive
        ? `Gemini • ${apiConfig.model.trim() || 'gemini-2.0-flash'}`
        : 'Gemini (Key needed)'
      : isRemoteActive
      ? `OpenAI • ${apiConfig.model.trim() || 'gpt-4o-mini'}`
      : 'OpenAI (Key needed)';

  return (
    <AnimatePresence>
      {isOpen && (
        <>
          {/* Backdrop */}
          <motion.div
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={{ duration: 0.16 }}
            onClick={closeCopilot}
            className="fixed inset-0 z-[9600] bg-black/35 backdrop-blur-[3px]"
          />

          {/* Floating Glass Sidecar Panel */}
          <motion.aside
            initial={{ opacity: 0, x: 36, scale: 0.98 }}
            animate={{ opacity: 1, x: 0, scale: 1 }}
            exit={{ opacity: 0, x: 36, scale: 0.98 }}
            transition={{ type: 'spring', damping: 28, stiffness: 320 }}
            className="fixed top-14 right-4 bottom-4 z-[9650] flex w-[calc(100%-2rem)] max-w-[420px] flex-col overflow-hidden rounded-2xl border border-border-subtle bg-surface-panel/95 text-content-primary shadow-2xl backdrop-blur-2xl"
          >
            {/* Top Bar Header */}
            <div className="flex h-12 shrink-0 items-center justify-between border-b border-border-subtle/80 px-4">
              <div className="flex items-center gap-2 min-w-0">
                <div className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-accent-primary/15 text-accent-primary border border-accent-primary/30">
                  <Sparkles className="h-4 w-4" />
                </div>
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5 font-semibold text-xs text-content-primary">
                    <span>Onyx Copilot</span>
                  </div>
                  <div className="font-mono text-[10px] text-content-tertiary truncate">
                    {providerBadge}
                  </div>
                </div>
              </div>

              <div className="flex items-center gap-1 shrink-0">
                <button
                  onClick={() => {
                    soundEngine.playClick();
                    setShowSettings((prev) => !prev);
                  }}
                  title="API & Provider Settings (BYOK)"
                  className={`rounded-md p-1.5 transition-colors ${
                    showSettings
                      ? 'bg-accent-primary/15 text-accent-primary'
                      : 'text-content-tertiary hover:bg-surface-subtle hover:text-content-primary'
                  }`}
                >
                  <Settings className="h-3.5 w-3.5" />
                </button>
                <button
                  onClick={() => {
                    soundEngine.playClick();
                    clearHistory();
                  }}
                  title="Clear conversation"
                  className="rounded-md p-1.5 text-content-tertiary hover:bg-surface-subtle hover:text-content-primary transition-colors"
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </button>
                <button
                  onClick={() => {
                    soundEngine.playClick();
                    closeCopilot();
                  }}
                  title="Close (Esc)"
                  className="rounded-md p-1.5 text-content-tertiary hover:bg-surface-subtle hover:text-content-primary transition-colors"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>
            </div>

            {/* Collapsible BYOK API Settings Popover */}
            <AnimatePresence initial={false}>
              {showSettings && (
                <motion.div
                  initial={{ height: 0, opacity: 0 }}
                  animate={{ height: 'auto', opacity: 1 }}
                  exit={{ height: 0, opacity: 0 }}
                  transition={{ duration: 0.18 }}
                  className="overflow-hidden border-b border-border-subtle bg-surface-overlay/80"
                >
                  <div className="p-3.5 space-y-3 text-xs">
                    <div className="flex items-center justify-between">
                      <div className="flex items-center gap-1.5 font-medium text-content-primary">
                        <KeyRound className="h-3.5 w-3.5 text-accent-primary" />
                        <span>AI Provider (BYOK)</span>
                      </div>
                      <span className="font-mono text-[9px] text-content-tertiary">
                        Saved locally
                      </span>
                    </div>

                    {/* Provider Selector */}
                    <div className="grid grid-cols-3 gap-1 rounded-lg border border-border-subtle bg-surface-subtle/60 p-1">
                      {PROVIDER_OPTIONS.map((opt) => {
                        const active = apiConfig.provider === opt.id;
                        return (
                          <button
                            key={opt.id}
                            type="button"
                            onClick={() => {
                              soundEngine.playClick();
                              updateApiConfig({ provider: opt.id });
                            }}
                            className={`rounded-md px-2 py-1 text-[10px] font-medium transition-colors ${
                              active
                                ? 'bg-accent-primary text-white shadow-sm'
                                : 'text-content-secondary hover:text-content-primary'
                            }`}
                          >
                            {opt.label}
                          </button>
                        );
                      })}
                    </div>

                    {apiConfig.provider !== 'local' ? (
                      <div className="space-y-2">
                        {/* API Key */}
                        <div>
                          <label className="block font-mono text-[10px] text-content-tertiary mb-1">
                            API Key
                          </label>
                          <div className="flex items-center gap-1.5 rounded-lg border border-border-subtle bg-surface-subtle/60 px-2.5 py-1.5 focus-within:border-accent-primary transition-colors">
                            <input
                              type={showKey ? 'text' : 'password'}
                              value={apiConfig.apiKey}
                              onChange={(e) => updateApiConfig({ apiKey: e.target.value })}
                              placeholder={
                                apiConfig.provider === 'gemini' ? 'AIza...' : 'sk-...'
                              }
                              className="flex-1 bg-transparent font-mono text-[11px] text-content-primary placeholder:text-content-tertiary outline-none"
                            />
                            <button
                              type="button"
                              onClick={() => setShowKey((s) => !s)}
                              className="text-content-tertiary hover:text-content-primary transition-colors"
                              title={showKey ? 'Hide key' : 'Show key'}
                            >
                              {showKey ? (
                                <EyeOff className="h-3.5 w-3.5" />
                              ) : (
                                <Eye className="h-3.5 w-3.5" />
                              )}
                            </button>
                          </div>
                        </div>

                        {/* Model */}
                        <div>
                          <label className="block font-mono text-[10px] text-content-tertiary mb-1">
                            Model
                          </label>
                          <input
                            type="text"
                            value={apiConfig.model}
                            onChange={(e) => updateApiConfig({ model: e.target.value })}
                            placeholder={
                              apiConfig.provider === 'gemini'
                                ? 'gemini-2.0-flash'
                                : 'gpt-4o-mini'
                            }
                            className="w-full rounded-lg border border-border-subtle bg-surface-subtle/60 px-2.5 py-1.5 font-mono text-[11px] text-content-primary placeholder:text-content-tertiary outline-none focus:border-accent-primary transition-colors"
                          />
                        </div>

                        {/* Base URL (OpenAI-compatible) */}
                        {apiConfig.provider === 'openai' && (
                          <div>
                            <label className="block font-mono text-[10px] text-content-tertiary mb-1">
                              Base URL
                            </label>
                            <input
                              type="text"
                              value={apiConfig.baseUrl}
                              onChange={(e) => updateApiConfig({ baseUrl: e.target.value })}
                              placeholder="https://api.openai.com/v1"
                              className="w-full rounded-lg border border-border-subtle bg-surface-subtle/60 px-2.5 py-1.5 font-mono text-[11px] text-content-primary placeholder:text-content-tertiary outline-none focus:border-accent-primary transition-colors"
                            />
                          </div>
                        )}
                      </div>
                    ) : (
                      <p className="text-[11px] leading-relaxed text-content-secondary">
                        Running built-in offline intelligence with direct OS tool execution. Switch to OpenAI-Compatible or Gemini to connect your own key.
                      </p>
                    )}
                  </div>
                </motion.div>
              )}
            </AnimatePresence>

            {/* Context Badge */}
            <div className="flex shrink-0 items-center gap-2 border-b border-border-subtle/50 bg-surface-subtle/40 px-4 py-2 text-[11px] text-content-secondary">
              <Cpu className="h-3.5 w-3.5 shrink-0 text-accent-primary" />
              <span className="truncate">
                Context:{' '}
                <strong className="font-medium text-content-primary">
                  {activeWin ? activeWin.title : 'Desktop Surface'}
                </strong>
              </span>
            </div>

            {/* Messages Scroll Area */}
            <div className="flex-1 overflow-y-auto p-4 space-y-4 font-sans text-xs">
              {messages.map((msg) => (
                <div
                  key={msg.id}
                  className={`flex flex-col ${msg.sender === 'user' ? 'items-end' : 'items-start'}`}
                >
                  <div
                    className={`max-w-[90%] rounded-2xl p-3 leading-relaxed ${
                      msg.sender === 'user'
                        ? 'bg-accent-primary text-white shadow-sm rounded-br-sm'
                        : 'border border-border-subtle/80 bg-surface-overlay/80 text-content-primary rounded-bl-sm shadow-sm'
                    }`}
                  >
                    <div className="whitespace-pre-wrap">{msg.content}</div>

                    {/* OS Tool Execution Feedback Cards */}
                    {msg.toolExecutions && msg.toolExecutions.length > 0 && (
                      <div className="mt-2.5 space-y-1.5">
                        {msg.toolExecutions.map((exec, idx) => (
                          <div
                            key={`${msg.id}-tool-${idx}`}
                            className={`flex items-start gap-2 rounded-xl border px-2.5 py-2 text-[11px] ${
                              exec.status === 'success'
                                ? 'border-emerald-500/30 bg-emerald-500/10 text-content-primary'
                                : 'border-rose-500/30 bg-rose-500/10 text-content-primary'
                            }`}
                          >
                            {exec.status === 'success' ? (
                              <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-400 mt-0.5" />
                            ) : (
                              <AlertCircle className="h-3.5 w-3.5 shrink-0 text-rose-400 mt-0.5" />
                            )}
                            <div className="min-w-0 flex-1">
                              <div className="font-medium leading-tight">{exec.label}</div>
                              <div className="text-[10px] text-content-secondary mt-0.5 truncate">
                                {exec.detail}
                              </div>
                            </div>
                          </div>
                        ))}
                      </div>
                    )}

                    {/* Code Block */}
                    {msg.codeBlock && (
                      <div className="mt-2.5 overflow-hidden rounded-xl border border-border-subtle bg-black/45 text-[11px]">
                        <div className="flex items-center justify-between border-b border-border-subtle/60 bg-white/5 px-2.5 py-1 text-content-tertiary font-mono text-[10px]">
                          <span>{msg.codeLanguage || 'code'}</span>
                          <div className="flex items-center gap-2">
                            <button
                              onClick={() => handleCopyCode(msg.id, msg.codeBlock!)}
                              className="flex items-center gap-1 hover:text-content-primary transition-colors"
                            >
                              {copiedId === msg.id ? (
                                <>
                                  <Check className="h-3 w-3 text-emerald-400" />
                                  <span className="text-emerald-400">Copied</span>
                                </>
                              ) : (
                                <>
                                  <Copy className="h-3 w-3" />
                                  <span>Copy</span>
                                </>
                              )}
                            </button>
                          </div>
                        </div>
                        <pre className="overflow-x-auto p-3 font-mono text-zinc-200">
                          <code>{msg.codeBlock}</code>
                        </pre>
                      </div>
                    )}
                  </div>
                  <span className="mt-1 font-mono text-[9px] text-content-tertiary px-1">
                    {new Date(msg.timestamp).toLocaleTimeString([], {
                      hour: 'numeric',
                      minute: '2-digit',
                    })}
                  </span>
                </div>
              ))}

              {isThinking && (
                <div className="flex items-center gap-2 text-content-tertiary text-xs">
                  <div className="flex h-6 w-6 items-center justify-center rounded-lg bg-surface-subtle border border-border-subtle">
                    <Sparkles className="h-3.5 w-3.5 text-accent-primary animate-spin" />
                  </div>
                  <span className="font-mono text-[11px] animate-pulse">
                    {isRemoteActive ? 'Querying AI provider...' : 'Copilot reasoning...'}
                  </span>
                </div>
              )}
              <div ref={messagesEndRef} />
            </div>

            {/* Quick Action Suggestion Chips */}
            <div className="shrink-0 border-t border-border-subtle/60 px-3 py-2">
              <div className="flex gap-1.5 overflow-x-auto pb-1 scrollbar-none">
                {promptChips.map((chip, idx) => {
                  const Icon = chip.icon;
                  return (
                    <button
                      key={idx}
                      onClick={() => {
                        soundEngine.playClick();
                        void sendMessage(chip.prompt);
                      }}
                      className="flex flex-shrink-0 items-center gap-1.5 rounded-full border border-border-subtle bg-surface-subtle/60 px-2.5 py-1 text-[10px] text-content-secondary hover:border-accent-primary/40 hover:bg-surface-subtle hover:text-content-primary transition-colors"
                    >
                      <Icon className="h-3 w-3 text-accent-primary" />
                      <span>{chip.label}</span>
                    </button>
                  );
                })}
              </div>
            </div>

            {/* Bottom Input Field */}
            <div className="shrink-0 border-t border-border-subtle p-3 bg-surface-panel/90">
              <div className="flex items-center gap-2 rounded-xl border border-border-subtle bg-surface-overlay/80 px-3 py-1.5 focus-within:border-accent-primary transition-colors">
                <input
                  ref={inputRef}
                  type="text"
                  value={inputVal}
                  onChange={(e) => setInputVal(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') handleSend();
                  }}
                  placeholder='Ask Copilot or run "open terminal", "tile windows"...'
                  className="flex-1 bg-transparent text-xs text-content-primary placeholder:text-content-tertiary focus:outline-none"
                />
                <button
                  onClick={handleSend}
                  disabled={!inputVal.trim() || isThinking}
                  className="flex h-6 w-6 items-center justify-center rounded-lg bg-accent-primary text-white disabled:opacity-40 hover:opacity-90 transition-opacity"
                >
                  <Send className="h-3 w-3" />
                </button>
              </div>
              <div className="mt-1 flex items-center justify-between px-1 font-mono text-[9px] text-content-tertiary">
                <span>Press Enter to send • Esc to close</span>
                <span>{isRemoteActive ? 'BYOK Connected' : 'Onyx Enclave Safe'}</span>
              </div>
            </div>
          </motion.aside>
        </>
      )}
    </AnimatePresence>
  );
};
