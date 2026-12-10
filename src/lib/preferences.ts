import { resolveLocale, type LanguagePreference } from './i18n';

export type ThemeMode = 'system' | 'scheduled' | 'light' | 'gray' | 'dark';
export type FontSize = 'standard' | 'large' | 'xlarge';
export type InterfaceDensity = 'comfortable' | 'compact';
export type HeatmapPalette = 'green' | 'blue' | 'accessible';
export type StartupPage = 'overview' | 'last';

export interface Preferences {
  language: LanguagePreference;
  theme: ThemeMode;
  fontSize: FontSize;
  density: InterfaceDensity;
  heatmapPalette: HeatmapPalette;
  reduceMotion: boolean;
  startupPage: StartupPage;
  autoCheckUpdates: boolean;
  autoSync: boolean;
  watchedEventRetention: number;
  skippedUpdateVersion: string;
}

export const DEFAULT_PREFERENCES: Preferences = {
  language: 'system',
  theme: 'system',
  fontSize: 'standard',
  density: 'comfortable',
  heatmapPalette: 'green',
  reduceMotion: false,
  startupPage: 'overview',
  autoCheckUpdates: true,
  autoSync: true,
  watchedEventRetention: 20,
  skippedUpdateVersion: '',
};

const STORAGE_KEY = 'oj-insight.preferences';

function member<T extends string>(value: unknown, choices: readonly T[], fallback: T): T {
  return typeof value === 'string' && choices.includes(value as T) ? value as T : fallback;
}

export function loadPreferences(): Preferences {
  try {
    const saved = localStorage.getItem(STORAGE_KEY);
    const value = JSON.parse(saved || '{}') as Partial<Preferences>;
    return {
      language: member(value.language, ['system', 'zh-CN', 'en-US'], 'system'),
      theme: member(value.theme, ['system', 'scheduled', 'light', 'gray', 'dark'], 'system'),
      fontSize: member(value.fontSize, ['standard', 'large', 'xlarge'], 'standard'),
      density: member(value.density, ['comfortable', 'compact'], 'comfortable'),
      heatmapPalette: member(value.heatmapPalette, ['green', 'blue', 'accessible'], 'green'),
      reduceMotion: value.reduceMotion === true,
      startupPage: member(value.startupPage, ['overview', 'last'], 'overview'),
      autoCheckUpdates: value.autoCheckUpdates !== false,
      autoSync: value.autoSync !== false,
      watchedEventRetention: Number.isInteger(value.watchedEventRetention)
        ? Math.min(100, Math.max(1, value.watchedEventRetention as number))
        : 20,
      skippedUpdateVersion: typeof value.skippedUpdateVersion === 'string' ? value.skippedUpdateVersion : '',
    };
  } catch {
    return { ...DEFAULT_PREFERENCES };
  }
}

export function savePreferences(value: Preferences) {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(value));
}

export function applyPreferences(value: Preferences, systemDark: boolean) {
  const root = document.documentElement;
  root.lang = resolveLocale(value.language);
  root.dataset.theme = resolveTheme(value.theme, systemDark);
  root.dataset.fontSize = value.fontSize;
  root.dataset.density = value.density;
  root.dataset.heatmapPalette = value.heatmapPalette;
  root.dataset.reduceMotion = String(value.reduceMotion);
  root.style.colorScheme = root.dataset.theme === 'gray' ? 'dark' : root.dataset.theme;
}

export function resolveTheme(mode: ThemeMode, systemDark: boolean, now = new Date()): 'light' | 'gray' | 'dark' {
  if (mode === 'system') return systemDark ? 'dark' : 'light';
  if (mode !== 'scheduled') return mode;
  const hour = now.getHours();
  if (hour >= 8 && hour < 18) return 'light';
  return hour >= 6 && hour < 20 ? 'gray' : 'dark';
}

export function watchPreferences(preferences: Preferences) {
  const media = window.matchMedia('(prefers-color-scheme: dark)');
  let timer = 0;
  const apply = () => {
    window.clearTimeout(timer);
    applyPreferences(preferences, media.matches);
    if (preferences.theme === 'scheduled') {
      timer = window.setTimeout(apply, 60_000 - Date.now() % 60_000);
    }
  };
  apply();
  media.addEventListener('change', apply);
  window.addEventListener('focus', apply);
  document.addEventListener('visibilitychange', apply);
  return () => {
    window.clearTimeout(timer);
    media.removeEventListener('change', apply);
    window.removeEventListener('focus', apply);
    document.removeEventListener('visibilitychange', apply);
  };
}
