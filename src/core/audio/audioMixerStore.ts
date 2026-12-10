import { create } from 'zustand';

export type AudioChannelId = 'master' | 'music' | 'ambient' | 'sfx' | 'games';

export interface AudioChannelState {
  volume: number; // 0..100
  muted: boolean;
}

export type AudioChannelsMap = Record<AudioChannelId, AudioChannelState>;

export interface AudioMixerState {
  channels: AudioChannelsMap;
  setChannelVolume: (channel: AudioChannelId, volume: number) => void;
  toggleChannelMute: (channel: AudioChannelId) => void;
  setChannelMuted: (channel: AudioChannelId, muted: boolean) => void;
  resetMixer: () => void;
  getEffectiveVolume: (channel: AudioChannelId) => number;
}

const STORAGE_KEY = 'onyx_audio_mixer_v1';

const CHANNEL_IDS: AudioChannelId[] = ['master', 'music', 'ambient', 'sfx', 'games'];

const DEFAULT_CHANNELS: AudioChannelsMap = {
  master: { volume: 80, muted: false },
  music: { volume: 80, muted: false },
  ambient: { volume: 65, muted: false },
  sfx: { volume: 70, muted: false },
  games: { volume: 75, muted: false },
};

function clampVolume(vol: number): number {
  if (!Number.isFinite(vol)) return 0;
  return Math.max(0, Math.min(100, Math.round(vol)));
}

function cloneDefaults(): AudioChannelsMap {
  return {
    master: { ...DEFAULT_CHANNELS.master },
    music: { ...DEFAULT_CHANNELS.music },
    ambient: { ...DEFAULT_CHANNELS.ambient },
    sfx: { ...DEFAULT_CHANNELS.sfx },
    games: { ...DEFAULT_CHANNELS.games },
  };
}

function loadPersistedChannels(): AudioChannelsMap {
  const defaults = cloneDefaults();
  if (typeof window === 'undefined') return defaults;
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return defaults;
    const parsed = JSON.parse(raw) as Partial<Record<AudioChannelId, Partial<AudioChannelState>>>;
    if (!parsed || typeof parsed !== 'object') return defaults;

    const merged = cloneDefaults();
    for (const id of CHANNEL_IDS) {
      const entry = parsed[id];
      if (entry && typeof entry === 'object') {
        if (typeof entry.volume === 'number') {
          merged[id].volume = clampVolume(entry.volume);
        }
        if (typeof entry.muted === 'boolean') {
          merged[id].muted = entry.muted;
        }
      }
    }
    return merged;
  } catch {
    return defaults;
  }
}

function persistChannels(channels: AudioChannelsMap): void {
  if (typeof window === 'undefined') return;
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(channels));
  } catch {
    // Ignore storage quota / privacy errors
  }
}

function computeEffectiveVolume(channels: AudioChannelsMap, channel: AudioChannelId): number {
  const master = channels.master;
  if (master.muted || master.volume <= 0) return 0;
  const masterNorm = clampVolume(master.volume) / 100;
  if (channel === 'master') return masterNorm;

  const target = channels[channel];
  if (!target || target.muted || target.volume <= 0) return 0;
  return masterNorm * (clampVolume(target.volume) / 100);
}

export const useAudioMixerStore = create<AudioMixerState>((set, get) => ({
  channels: loadPersistedChannels(),

  setChannelVolume: (channel, volume) => {
    const clamped = clampVolume(volume);
    set((state) => {
      const next: AudioChannelsMap = {
        ...state.channels,
        [channel]: {
          ...state.channels[channel],
          volume: clamped,
          muted: clamped > 0 ? false : state.channels[channel].muted,
        },
      };
      persistChannels(next);
      return { channels: next };
    });
  },

  toggleChannelMute: (channel) => {
    set((state) => {
      const next: AudioChannelsMap = {
        ...state.channels,
        [channel]: {
          ...state.channels[channel],
          muted: !state.channels[channel].muted,
        },
      };
      persistChannels(next);
      return { channels: next };
    });
  },

  setChannelMuted: (channel, muted) => {
    set((state) => {
      if (state.channels[channel].muted === muted) return state;
      const next: AudioChannelsMap = {
        ...state.channels,
        [channel]: {
          ...state.channels[channel],
          muted,
        },
      };
      persistChannels(next);
      return { channels: next };
    });
  },

  resetMixer: () => {
    const defaults = cloneDefaults();
    persistChannels(defaults);
    set({ channels: defaults });
  },

  getEffectiveVolume: (channel) => computeEffectiveVolume(get().channels, channel),
}));

/**
 * Helper to read the normalized effective volume (0.0 .. 1.0) for a channel,
 * accounting for both master volume/mute and the target channel's volume/mute.
 */
export function getEffectiveVolume(channel: AudioChannelId): number {
  return useAudioMixerStore.getState().getEffectiveVolume(channel);
}
