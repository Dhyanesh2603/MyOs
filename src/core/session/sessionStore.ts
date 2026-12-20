import { create } from 'zustand';

export interface SessionStoreState {
  isLocked: boolean;
  userName: string;
  pinCode: string;
  lock: () => void;
  unlock: (pin?: string) => boolean;
  setPinCode: (newPin: string) => void;
}

export const useSessionStore = create<SessionStoreState>((set, get) => ({
  isLocked: false,
  userName: 'Dhyanesh',
  pinCode: '1234',

  lock: () => set({ isLocked: true }),

  unlock: (pin?: string) => {
    // Allow explicit no-arg quick bypass (`unlock()`), otherwise require exact PIN match
    if (pin === undefined || pin === get().pinCode) {
      set({ isLocked: false });
      return true;
    }
    return false;
  },

  setPinCode: (newPin) => set({ pinCode: newPin }),
}));

// Listen to custom OS lock event from TopMenuBar or CommandPalette
if (typeof window !== 'undefined') {
  window.addEventListener('onyx:lock', () => {
    useSessionStore.getState().lock();
  });
  window.addEventListener('flowos:lock', () => {
    useSessionStore.getState().lock();
  });
}
