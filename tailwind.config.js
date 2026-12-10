/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{js,ts,jsx,tsx}'],
  darkMode: 'class',
  theme: {
    extend: {
      colors: {
        surface: {
          canvas: 'rgb(var(--surface-canvas) / <alpha-value>)',
          panel: 'rgb(var(--surface-panel) / <alpha-value>)',
          overlay: 'rgb(var(--surface-overlay) / <alpha-value>)',
          glass: 'rgb(var(--surface-glass) / <alpha-value>)',
          subtle: 'rgb(var(--surface-subtle) / <alpha-value>)',
          card: 'rgb(var(--surface-panel) / <alpha-value>)',
          hover: 'rgb(var(--surface-subtle) / <alpha-value>)',
        },
        content: {
          primary: 'rgb(var(--content-primary) / <alpha-value>)',
          secondary: 'rgb(var(--content-secondary) / <alpha-value>)',
          tertiary: 'rgb(var(--content-tertiary) / <alpha-value>)',
          inverse: 'rgb(var(--content-inverse) / <alpha-value>)',
        },
        accent: {
          DEFAULT: 'rgb(var(--accent-primary) / <alpha-value>)',
          primary: 'rgb(var(--accent-primary) / <alpha-value>)',
          hover: 'rgb(var(--accent-hover) / <alpha-value>)',
          muted: 'rgb(var(--accent-muted) / <alpha-value>)',
          fg: '#ffffff',
        },
        border: {
          subtle: ({ opacityValue }) =>
            opacityValue !== undefined
              ? `rgb(var(--border-subtle) / ${opacityValue})`
              : `rgb(var(--border-subtle) / var(--border-subtle-alpha, 0.08))`,
          strong: ({ opacityValue }) =>
            opacityValue !== undefined
              ? `rgb(var(--border-strong) / ${opacityValue})`
              : `rgb(var(--border-strong) / var(--border-strong-alpha, 0.16))`,
        },
      },
      borderRadius: {
        window: 'var(--radius-window, 1rem)',
        dock: 'var(--radius-dock, 1.25rem)',
        control: 'var(--radius-control, 0.5rem)',
      },
      boxShadow: {
        window: 'var(--shadow-window)',
        dock: 'var(--shadow-dock)',
        glow: 'var(--shadow-glow)',
      },
      backdropBlur: {
        window: 'var(--blur-window, 16px)',
        dock: 'var(--blur-dock, 20px)',
      },
      fontFamily: {
        sans: [
          'InterVariable',
          '-apple-system',
          'BlinkMacSystemFont',
          'Segoe UI',
          'Roboto',
          'sans-serif',
        ],
        mono: [
          'JetBrains Mono',
          'Fira Code',
          'ui-monospace',
          'SFMono-Regular',
          'monospace',
        ],
      },
    },
  },
  plugins: [],
};
