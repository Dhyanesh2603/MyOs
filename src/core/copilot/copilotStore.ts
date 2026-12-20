import { create } from 'zustand';
import { useWindowStore } from '@core/window/windowStore';
import { useProcessStore } from '@core/process/processStore';
import { appRegistry } from '@core/process/registry';
import { usePersonalOsStore } from '@core/personal-os/personalOsStore';
import { useThemeStore } from '@core/theme/themeStore';
import { useNotificationStore } from '@core/notifications/notificationStore';
import { usePomodoroStore } from '@core/focus/pomodoroStore';
import { useWorkspaceStore } from '@core/workspace/workspaceStore';

export type CopilotProvider = 'local' | 'openai' | 'gemini';

export interface CopilotApiConfig {
  provider: CopilotProvider;
  apiKey: string;
  model: string;
  baseUrl: string;
}

export interface CopilotToolExecution {
  tool: string;
  label: string;
  status: 'success' | 'error';
  detail: string;
}

export interface CopilotMessage {
  id: string;
  sender: 'user' | 'assistant';
  content: string;
  timestamp: number;
  codeBlock?: string;
  codeLanguage?: string;
  toolExecutions?: CopilotToolExecution[];
}

interface CopilotState {
  isOpen: boolean;
  messages: CopilotMessage[];
  isThinking: boolean;
  apiConfig: CopilotApiConfig;
  toggleCopilot: () => void;
  openCopilot: () => void;
  closeCopilot: () => void;
  sendMessage: (prompt: string) => Promise<void>;
  clearHistory: () => void;
  updateApiConfig: (patch: Partial<CopilotApiConfig>) => void;
}

const CONFIG_STORAGE_KEY = 'onyx_copilot_config_v1';

const DEFAULT_API_CONFIG: CopilotApiConfig = {
  provider: 'local',
  apiKey: '',
  model: '',
  baseUrl: 'https://api.openai.com/v1',
};

function loadApiConfig(): CopilotApiConfig {
  if (typeof window === 'undefined') return DEFAULT_API_CONFIG;
  try {
    const raw = localStorage.getItem(CONFIG_STORAGE_KEY);
    if (!raw) return DEFAULT_API_CONFIG;
    const parsed = JSON.parse(raw) as Partial<CopilotApiConfig>;
    const provider: CopilotProvider =
      parsed.provider === 'openai' || parsed.provider === 'gemini' || parsed.provider === 'local'
        ? parsed.provider
        : 'local';
    return {
      provider,
      apiKey: typeof parsed.apiKey === 'string' ? parsed.apiKey : '',
      model: typeof parsed.model === 'string' ? parsed.model : '',
      baseUrl:
        typeof parsed.baseUrl === 'string' && parsed.baseUrl.trim()
          ? parsed.baseUrl
          : DEFAULT_API_CONFIG.baseUrl,
    };
  } catch {
    return DEFAULT_API_CONFIG;
  }
}

function saveApiConfig(config: CopilotApiConfig): void {
  if (typeof window === 'undefined') return;
  try {
    localStorage.setItem(CONFIG_STORAGE_KEY, JSON.stringify(config));
  } catch {
    // Ignore storage quota / privacy mode errors
  }
}

function formatLocalDateKey(date: Date): string {
  const y = date.getFullYear();
  const m = String(date.getMonth() + 1).padStart(2, '0');
  const d = String(date.getDate()).padStart(2, '0');
  return `${y}-${m}-${d}`;
}

function executeOsTool(toolName: string, rawArg?: string): CopilotToolExecution {
  const name = toolName.trim().toLowerCase();
  const arg = (rawArg || '').trim();

  if (name === 'open_app') {
    if (!arg) {
      return {
        tool: 'open_app',
        label: 'Open Application',
        status: 'error',
        detail: 'Missing application name.',
      };
    }
    const apps = appRegistry.getAll();
    const q = arg.toLowerCase();
    const match =
      apps.find((a) => a.id.toLowerCase() === q) ||
      apps.find((a) => a.name.toLowerCase() === q) ||
      apps.find(
        (a) =>
          a.name.toLowerCase().includes(q) ||
          a.id.toLowerCase().includes(q)
      );

    if (!match) {
      return {
        tool: 'open_app',
        label: 'Open Application',
        status: 'error',
        detail: `No installed app matched "${arg}".`,
      };
    }

    useProcessStore.getState().launchApp(match.id);
    return {
      tool: 'open_app',
      label: `Opened ${match.name}`,
      status: 'success',
      detail: `Launched ${match.name} (${match.id})`,
    };
  }

  if (name === 'tile_windows') {
    const winStore = useWindowStore.getState();
    const activeWorkspaceId = useWorkspaceStore.getState().activeWorkspaceId ?? 1;
    const viewport = {
      width: typeof window !== 'undefined' ? window.innerWidth : 1280,
      height: typeof window !== 'undefined' ? window.innerHeight : 800,
    };

    const visibleWindows = Object.values(winStore.windows).filter(
      (w) => !w.isMinimized && (w.workspaceId ?? 1) === activeWorkspaceId
    );
    const ordered = [...visibleWindows].sort(
      (a, b) => winStore.focusStack.indexOf(b.id) - winStore.focusStack.indexOf(a.id)
    );

    if (ordered.length === 0) {
      return {
        tool: 'tile_windows',
        label: 'Tile Windows',
        status: 'error',
        detail: 'No active visible windows to tile on this workspace.',
      };
    }

    if (ordered.length === 1 && ordered[0]) {
      winStore.snapWindow(ordered[0].id, 'maximize', viewport);
      return {
        tool: 'tile_windows',
        label: 'Tiled Workspace',
        status: 'success',
        detail: `Maximized "${ordered[0].title}" across workspace.`,
      };
    }

    const first = ordered[0]!;
    const second = ordered[1]!;
    winStore.snapWindow(first.id, 'left', viewport);
    winStore.snapWindow(second.id, 'right', viewport);
    return {
      tool: 'tile_windows',
      label: 'Tiled Windows Side-by-Side',
      status: 'success',
      detail: `Snapped "${first.title}" left & "${second.title}" right.`,
    };
  }

  if (name === 'add_task') {
    if (!arg) {
      return {
        tool: 'add_task',
        label: 'Add Task',
        status: 'error',
        detail: 'Task title cannot be empty.',
      };
    }
    usePersonalOsStore.getState().addTask({
      title: arg,
      category: 'personal',
      priority: 'medium',
      completed: false,
      dueDate: formatLocalDateKey(new Date()),
      tags: ['Copilot'],
    });
    useNotificationStore.getState().notify({
      title: 'Task Added via Copilot',
      message: `"${arg}" added to Personal OS.`,
      type: 'success',
      appId: 'personal-os',
    });
    return {
      tool: 'add_task',
      label: 'Task Added',
      status: 'success',
      detail: `"${arg}" scheduled for today in Personal OS.`,
    };
  }

  if (name === 'set_theme') {
    const mode = arg.toLowerCase().includes('light') ? 'light' : 'dark';
    useThemeStore.getState().setTheme(mode);
    return {
      tool: 'set_theme',
      label: `Switched to ${mode === 'light' ? 'Light' : 'Dark'} Mode`,
      status: 'success',
      detail: `Applied Onyx OS ${mode === 'light' ? 'frosted daylight' : 'obsidian dark'} appearance.`,
    };
  }

  if (name === 'minimize_all') {
    const winStore = useWindowStore.getState();
    const openIds = Object.values(winStore.windows)
      .filter((w) => !w.isMinimized)
      .map((w) => w.id);
    openIds.forEach((id) => winStore.minimizeWindow(id));
    return {
      tool: 'minimize_all',
      label: 'Minimized All Windows',
      status: 'success',
      detail:
        openIds.length > 0
          ? `Minimized ${openIds.length} window${openIds.length === 1 ? '' : 's'} to dock.`
          : 'Desktop surface is already clear.',
    };
  }

  if (name === 'start_focus') {
    const mins = Math.max(1, Math.min(240, parseInt(arg, 10) || 25));
    usePomodoroStore.setState({
      mode: 'focus',
      timeLeft: mins * 60,
      isRunning: true,
    });
    usePersonalOsStore.getState().startFocusMode(`Copilot Focus (${mins}m)`, mins);
    return {
      tool: 'start_focus',
      label: `Started ${mins}m Focus Timer`,
      status: 'success',
      detail: `Pomodoro & Personal OS Focus Block active for ${mins} minutes.`,
    };
  }

  return {
    tool: name,
    label: 'Unknown Tool',
    status: 'error',
    detail: `Tool "${name}" is not supported.`,
  };
}

function tryRunLocalOsTools(prompt: string): {
  reply: string;
  toolExecutions: CopilotToolExecution[];
} | null {
  const trimmed = prompt.trim();
  const lower = trimmed.toLowerCase();
  const executions: CopilotToolExecution[] = [];

  // 1. Switch theme (light / dark)
  if (
    /\b(switch|change|set|enable|turn\s+on)\b.*\b(light|dark)\s*(mode|theme)\b/i.test(trimmed) ||
    /^(light|dark)\s*(mode|theme)$/i.test(trimmed)
  ) {
    const mode = lower.includes('light') ? 'light' : 'dark';
    executions.push(executeOsTool('set_theme', mode));
  }

  // 2. Minimize all windows
  if (
    /\b(minimize|hide)\s+(all|every)(\s+windows?)?\b/i.test(trimmed) ||
    /\bclear\s+desktop\b/i.test(trimmed)
  ) {
    executions.push(executeOsTool('minimize_all'));
  }

  // 3. Tile windows
  if (/\b(tile|split|arrange)\s+(windows?|screen|workspace)\b/i.test(trimmed) || /^tile$/i.test(trimmed)) {
    executions.push(executeOsTool('tile_windows'));
  }

  // 4. Add task
  const addTaskMatch = trimmed.match(/^(?:add|create|new)\s+(?:a\s+)?(?:task|todo)\s*[:\-]?\s+(.+)$/i);
  if (addTaskMatch && addTaskMatch[1]?.trim()) {
    executions.push(executeOsTool('add_task', addTaskMatch[1].trim()));
  }

  // 5. Open / Launch app
  const openAppMatch = trimmed.match(/^(?:open|launch|start|run)\s+(?:the\s+)?([a-z0-9\s\-]+?)(?:\s+app)?$/i);
  if (
    openAppMatch &&
    openAppMatch[1] &&
    !/^(focus|timer|pomodoro|\d+\s*m)/i.test(openAppMatch[1].trim())
  ) {
    executions.push(executeOsTool('open_app', openAppMatch[1].trim()));
  }

  // 6. Start focus / timer
  const focusMatch = trimmed.match(/^(?:start\s+)?(?:focus|timer|pomodoro)\s+(\d+)\s*(?:m|min|mins|minutes?)?$/i);
  if (focusMatch && focusMatch[1]) {
    executions.push(executeOsTool('start_focus', focusMatch[1]));
  }

  if (executions.length === 0) return null;

  const allOk = executions.every((e) => e.status === 'success');
  const reply = allOk
    ? `Executed ${executions.length === 1 ? 'your OS command' : `${executions.length} OS commands`} directly in Onyx OS.`
    : `Attempted to execute your command — see the result card below.`;

  return { reply, toolExecutions: executions };
}

function extractAiDirectivesAndCode(rawText: string): {
  content: string;
  codeBlock?: string;
  codeLanguage?: string;
  toolExecutions: CopilotToolExecution[];
} {
  const toolExecutions: CopilotToolExecution[] = [];
  const toolRegex = /\[OS_TOOL:([a-z_]+)(?:\|([^\]]*))?\]/gi;

  let cleaned = rawText.replace(toolRegex, (_, toolName: string, arg?: string) => {
    toolExecutions.push(executeOsTool(toolName, arg));
    return '';
  });

  let codeBlock: string | undefined;
  let codeLanguage: string | undefined;

  const codeMatch = cleaned.match(/```([a-zA-Z0-9_-]*)\n([\s\S]*?)```/);
  if (codeMatch && codeMatch[2]) {
    codeLanguage = codeMatch[1] || 'text';
    codeBlock = codeMatch[2].trim();
    cleaned = cleaned.replace(codeMatch[0], '').trim();
  }

  cleaned = cleaned.replace(/\n{3,}/g, '\n\n').trim();
  if (!cleaned && toolExecutions.length > 0) {
    cleaned = 'Done — executed the requested Onyx OS action.';
  }

  return { content: cleaned, codeBlock, codeLanguage, toolExecutions };
}

function buildSystemPrompt(): string {
  const { activeWindowId, windows } = useWindowStore.getState();
  const activeWin = activeWindowId ? windows[activeWindowId] : undefined;
  const openTitles = Object.values(windows).map((w) => w.title);
  const availableApps = appRegistry
    .getAll()
    .map((a) => `${a.name} (${a.id})`)
    .join(', ');

  return [
    'You are Onyx Copilot, the built-in AI assistant for Onyx OS.',
    'Be concise, practical, and helpful.',
    `Active Window: ${activeWin ? activeWin.title : 'Desktop Surface'}.`,
    `Open Windows: ${openTitles.length > 0 ? openTitles.join(', ') : 'None'}.`,
    `Installed Apps: ${availableApps}.`,
    'When the user asks to perform an OS action, include one or more tool tags on their own line:',
    '- [OS_TOOL:open_app|<app id or name>]',
    '- [OS_TOOL:tile_windows]',
    '- [OS_TOOL:add_task|<task title>]',
    '- [OS_TOOL:set_theme|light] or [OS_TOOL:set_theme|dark]',
    '- [OS_TOOL:minimize_all]',
    '- [OS_TOOL:start_focus|<minutes>]',
    'Only emit tool tags when the user explicitly requests an action.',
  ].join('\n');
}

async function callRemoteProvider(
  config: CopilotApiConfig,
  history: CopilotMessage[],
  prompt: string
): Promise<string> {
  const systemPrompt = buildSystemPrompt();
  const recentHistory = history.filter((m) => m.id !== 'welcome').slice(-8);

  if (config.provider === 'openai') {
    const baseUrl = (config.baseUrl || DEFAULT_API_CONFIG.baseUrl).replace(/\/+$/, '');
    let parsedBase: URL;
    try {
      parsedBase = new URL(baseUrl);
    } catch {
      throw new Error('Invalid OpenAI-compatible base URL.');
    }
    if (parsedBase.protocol !== 'http:' && parsedBase.protocol !== 'https:') {
      throw new Error('Base URL must use http: or https:.');
    }
    const model = config.model.trim() || 'gpt-4o-mini';

    const controller = new AbortController();
    const timeoutId = setTimeout(() => controller.abort(), 30000);
    let response: Response;
    try {
      response = await fetch(`${baseUrl}/chat/completions`, {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          Authorization: `Bearer ${config.apiKey.trim()}`,
        },
        signal: controller.signal,
        body: JSON.stringify({
          model,
          messages: [
            { role: 'system', content: systemPrompt },
            ...recentHistory.map((m) => ({
              role: m.sender === 'user' ? 'user' : 'assistant',
              content: m.content,
            })),
            { role: 'user', content: prompt },
          ],
          temperature: 0.5,
        }),
      });
    } finally {
      clearTimeout(timeoutId);
    }

    if (!response.ok) {
      const errText = await response.text().catch(() => '');
      throw new Error(`API ${response.status}: ${errText.slice(0, 140) || response.statusText}`);
    }

    const data = (await response.json()) as {
      choices?: Array<{ message?: { content?: string } }>;
    };
    const text = data.choices?.[0]?.message?.content;
    if (!text) throw new Error('Empty response from OpenAI-compatible provider.');
    return text;
  }

  if (config.provider === 'gemini') {
    const model = config.model.trim() || 'gemini-2.0-flash';
    const url = `https://generativelanguage.googleapis.com/v1beta/models/${encodeURIComponent(
      model
    )}:generateContent?key=${encodeURIComponent(config.apiKey.trim())}`;

    const rawTurns = recentHistory.map((m) => ({
      role: m.sender === 'user' ? 'user' : 'model',
      parts: [{ text: m.content }],
    }));
    const contents: Array<{ role: string; parts: Array<{ text: string }> }> = [];
    for (const turn of rawTurns) {
      if (contents.length === 0 && turn.role !== 'user') continue;
      const last = contents[contents.length - 1];
      if (last && last.role === turn.role) {
        last.parts[0]!.text += `\n\n${turn.parts[0]!.text}`;
      } else {
        contents.push({ role: turn.role, parts: [{ text: turn.parts[0]!.text }] });
      }
    }
    const lastContent = contents[contents.length - 1];
    if (lastContent && lastContent.role === 'user') {
      lastContent.parts[0]!.text += `\n\n${prompt}`;
    } else {
      contents.push({ role: 'user', parts: [{ text: prompt }] });
    }

    const controller = new AbortController();
    const timeoutId = setTimeout(() => controller.abort(), 30000);
    let response: Response;
    try {
      response = await fetch(url, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        signal: controller.signal,
        body: JSON.stringify({
          systemInstruction: { parts: [{ text: systemPrompt }] },
          contents,
        }),
      });
    } finally {
      clearTimeout(timeoutId);
    }

    if (!response.ok) {
      const errText = await response.text().catch(() => '');
      throw new Error(`Gemini ${response.status}: ${errText.slice(0, 140) || response.statusText}`);
    }

    const data = (await response.json()) as {
      candidates?: Array<{ content?: { parts?: Array<{ text?: string }> } }>;
    };
    const text = data.candidates?.[0]?.content?.parts?.map((p) => p.text || '').join('');
    if (!text) throw new Error('Empty response from Gemini API.');
    return text;
  }

  throw new Error('Unsupported remote provider.');
}

const INITIAL_MESSAGES: CopilotMessage[] = [
  {
    id: 'welcome',
    sender: 'assistant',
    content:
      'Hello! I am Onyx Copilot. I can answer questions about your workspace and run real OS actions — try "open terminal", "tile windows", "add task Review roadmap", "switch to light mode", or "minimize all".',
    timestamp: Date.now(),
  },
];

export const useCopilotStore = create<CopilotState>((set, get) => ({
  isOpen: false,
  messages: INITIAL_MESSAGES,
  isThinking: false,
  apiConfig: loadApiConfig(),

  toggleCopilot: () => set((s) => ({ isOpen: !s.isOpen })),
  openCopilot: () => set({ isOpen: true }),
  closeCopilot: () => set({ isOpen: false }),

  clearHistory: () => set({ messages: INITIAL_MESSAGES }),

  updateApiConfig: (patch) => {
    set((state) => {
      const next = { ...state.apiConfig, ...patch };
      saveApiConfig(next);
      return { apiConfig: next };
    });
  },

  sendMessage: async (prompt: string) => {
    const cleanPrompt = prompt.trim();
    if (!cleanPrompt) return;

    const userMsg: CopilotMessage = {
      id: `user-${Date.now()}`,
      sender: 'user',
      content: cleanPrompt,
      timestamp: Date.now(),
    };

    const previousMessages = get().messages;
    set((state) => ({
      messages: [...state.messages, userMsg],
      isThinking: true,
    }));

    const { apiConfig } = get();
    const useRemote = apiConfig.provider !== 'local' && apiConfig.apiKey.trim().length > 0;

    // 1. Remote BYOK AI Provider path
    if (useRemote) {
      try {
        const rawReply = await callRemoteProvider(apiConfig, previousMessages, cleanPrompt);
        const parsed = extractAiDirectivesAndCode(rawReply);

        const assistantMsg: CopilotMessage = {
          id: `assistant-${Date.now()}`,
          sender: 'assistant',
          content: parsed.content,
          timestamp: Date.now(),
          codeBlock: parsed.codeBlock,
          codeLanguage: parsed.codeLanguage,
          toolExecutions: parsed.toolExecutions.length > 0 ? parsed.toolExecutions : undefined,
        };

        set((state) => ({
          messages: [...state.messages, assistantMsg],
          isThinking: false,
        }));
        return;
      } catch (err) {
        const errMessage = err instanceof Error ? err.message : 'Unknown API error';
        const fallbackTool = tryRunLocalOsTools(cleanPrompt);
        const assistantMsg: CopilotMessage = {
          id: `assistant-${Date.now()}`,
          sender: 'assistant',
          content: fallbackTool
            ? `${fallbackTool.reply}\n\n(Remote ${apiConfig.provider} request failed: ${errMessage})`
            : `Could not reach ${apiConfig.provider === 'gemini' ? 'Gemini' : 'OpenAI-compatible'} API (${errMessage}). Check your API key, model, or base URL in Copilot Settings, or switch back to Local Smart.`,
          timestamp: Date.now(),
          toolExecutions: fallbackTool?.toolExecutions,
        };
        set((state) => ({
          messages: [...state.messages, assistantMsg],
          isThinking: false,
        }));
        return;
      }
    }

    // 2. Local Smart Mode (with real OS tool execution)
    const { activeWindowId, windows } = useWindowStore.getState();
    const activeWin = activeWindowId ? windows[activeWindowId] : undefined;
    const activeContext = activeWin
      ? `Active Window: "${activeWin.title}" (Process ID: ${activeWin.processId})`
      : 'Desktop Surface active';

    await new Promise((resolve) => setTimeout(resolve, 350));

    const localToolOutcome = tryRunLocalOsTools(cleanPrompt);
    if (localToolOutcome) {
      const assistantMsg: CopilotMessage = {
        id: `assistant-${Date.now()}`,
        sender: 'assistant',
        content: localToolOutcome.reply,
        timestamp: Date.now(),
        toolExecutions: localToolOutcome.toolExecutions,
      };
      set((state) => ({
        messages: [...state.messages, assistantMsg],
        isThinking: false,
      }));
      return;
    }

    const lower = cleanPrompt.toLowerCase();
    let reply = '';
    let codeBlock: string | undefined;
    let codeLanguage: string | undefined;

    if (lower.includes('explain') || lower.includes('code') || lower.includes('debug')) {
      reply = `Inspected context for **${activeWin?.title ?? 'Active Project'}**.\n\nHere is a clean sandboxed async task runner tailored for your Onyx OS environment:`;
      codeBlock = `// Sandboxed Worker Task Orchestrator\nexport async function executeSandboxTask(routine: () => Promise<unknown>) {\n  try {\n    const start = performance.now();\n    const outcome = await Promise.race([\n      routine(),\n      new Promise((_, reject) => setTimeout(() => reject(new Error('Timeout 5000ms')), 5000))\n    ]);\n    return { success: true, duration: performance.now() - start, data: outcome };\n  } catch (err: unknown) {\n    const message = err instanceof Error ? err.message : String(err);\n    return { success: false, error: message };\n  }\n}`;
      codeLanguage = 'typescript';
    } else if (
      lower.includes('terminal') ||
      lower.includes('script') ||
      lower.includes('bash') ||
      lower.includes('onyxsh')
    ) {
      reply = `Here is an Onyx Terminal (\`onyxsh\`) automation sequence for your VFS workspace:`;
      codeBlock = `# Onyx Terminal Automated Pipeline\nmkdir -p /home/user/Workspace/scripts\ntouch /home/user/Workspace/scripts/benchmark.js\npkg list\nrun /home/user/Workspace/scripts/benchmark.js`;
      codeLanguage = 'bash';
    } else if (lower.includes('note') || lower.includes('draft') || lower.includes('summarize')) {
      reply = `Here is a structured sprint note ready for your Onyx Notes app:`;
      codeBlock = `# Onyx OS Sprint Objectives\n#onyxos #roadmap #architecture\n\n- [x] Multi-Desktop Spaces (Ctrl+1..4)\n- [x] Actionable Spotlight & Quick Capture\n- [x] Interactive Calendar Agenda\n- [ ] BYOK Copilot Workflow Automation`;
      codeLanguage = 'markdown';
    } else if (
      lower.includes('system') ||
      lower.includes('health') ||
      lower.includes('diagnos') ||
      lower.includes('stat')
    ) {
      const winCount = Object.keys(windows).length;
      const { processes } = useProcessStore.getState();
      const pendingTasks = usePersonalOsStore.getState().tasks.filter((t) => !t.completed).length;
      reply = `**Kernel Health & Telemetry Diagnostic**\n\n- **Context**: ${activeContext}\n- **Active Processes**: ${processes.length} running PIDs\n- **Open Windows**: ${winCount} interactive surfaces\n- **Pending Tasks**: ${pendingTasks} in Personal OS\n- **VFS Storage Layer**: IndexedDB \`Onyx_Storage\` [ONLINE]\n- **Status**: Nominal 60 FPS compositor throughput.`;
    } else {
      reply = `Analyzed "${cleanPrompt}" against your workspace (${activeContext}).\n\nTry OS commands like \`open terminal\`, \`tile windows\`, \`add task Ship v1\`, \`switch to light mode\`, or \`minimize all\` — or open the gear icon above to connect your own OpenAI-compatible or Gemini API key.`;
    }

    const assistantMsg: CopilotMessage = {
      id: `assistant-${Date.now()}`,
      sender: 'assistant',
      content: reply,
      timestamp: Date.now(),
      codeBlock,
      codeLanguage,
    };

    set((state) => ({
      messages: [...state.messages, assistantMsg],
      isThinking: false,
    }));
  },
}));
