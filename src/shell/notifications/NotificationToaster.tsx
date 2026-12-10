import React from 'react';
import { motion, AnimatePresence } from 'motion/react';
import { useNotificationStore } from '@core/notifications/notificationStore';
import {
  CheckCircle2,
  AlertTriangle,
  AlertCircle,
  Info,
  X,
} from 'lucide-react';
import type { NotificationType } from '@contracts/notification';

const ICONS: Record<NotificationType, React.ComponentType<{ className?: string }>> = {
  success: CheckCircle2,
  warning: AlertTriangle,
  error: AlertCircle,
  info: Info,
};

const TYPE_STYLES: Record<NotificationType, string> = {
  success: 'text-emerald-500 border-emerald-500/25 bg-emerald-500/10',
  warning: 'text-amber-500 border-amber-500/25 bg-amber-500/10',
  error: 'text-rose-500 border-rose-500/25 bg-rose-500/10',
  info: 'text-accent-primary border-accent-primary/25 bg-accent-primary/10',
};

export const NotificationToaster: React.FC = () => {
  const { toasts, dismissToast } = useNotificationStore();

  return (
    <div
      aria-live="polite"
      aria-label="System Notifications"
      className="pointer-events-none fixed top-14 right-4 z-[9990] flex w-80 flex-col gap-2"
    >
      <AnimatePresence>
        {toasts.map((toast) => {
          const Icon = ICONS[toast.type];

          return (
            <motion.div
              key={toast.id}
              initial={{ opacity: 0, y: -12, scale: 0.94 }}
              animate={{ opacity: 1, y: 0, scale: 1 }}
              exit={{ opacity: 0, x: 24, scale: 0.9 }}
              transition={{ type: 'spring', stiffness: 420, damping: 26 }}
              className="pointer-events-auto flex items-start gap-3 rounded-2xl border border-border-subtle bg-surface-panel/95 p-3.5 shadow-2xl backdrop-blur-window text-xs text-content-primary"
            >
              <div
                className={`flex h-6 w-6 shrink-0 items-center justify-center rounded-lg border ${
                  TYPE_STYLES[toast.type]
                }`}
              >
                <Icon className="h-3.5 w-3.5" />
              </div>

              <div className="flex-1 space-y-0.5">
                <div className="font-semibold text-content-primary tracking-tight">
                  {toast.title}
                </div>
                <div className="text-[11px] leading-relaxed text-content-secondary">
                  {toast.message}
                </div>

                {toast.action && (
                  <button
                    onClick={() => {
                      toast.action?.onClick();
                      dismissToast(toast.id);
                    }}
                    className="mt-1.5 rounded bg-surface-subtle border border-border-subtle px-2 py-0.5 font-mono text-[10px] text-content-primary hover:bg-surface-overlay transition-colors"
                  >
                    {toast.action.label}
                  </button>
                )}
              </div>

              <button
                onClick={() => dismissToast(toast.id)}
                aria-label="Dismiss Notification"
                className="rounded p-1 text-content-tertiary hover:bg-surface-subtle hover:text-content-primary transition-colors"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </motion.div>
          );
        })}
      </AnimatePresence>
    </div>
  );
};
