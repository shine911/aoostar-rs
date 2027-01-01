import { derived, get, writable } from 'svelte/store';
import en from './en.json';
import vi from './vi.json';

export type Locale = 'en' | 'vi';
export type TranslationParams = Record<string, string | number>;

const STORAGE_KEY = 'aster-launcher.locale';

const dictionaries: Record<Locale, unknown> = { en, vi };

type NestedDictionary = { [key: string]: string | NestedDictionary };

function isLocale(value: string | null | undefined): value is Locale {
  return value === 'en' || value === 'vi';
}

export function detectLocale(): Locale {
  try {
    if (typeof localStorage !== 'undefined') {
      const stored = localStorage.getItem(STORAGE_KEY);
      if (isLocale(stored)) return stored;
    }
  } catch {
    // localStorage can be unavailable (e.g. restricted webview policies).
  }
  const language =
    typeof navigator !== 'undefined' && typeof navigator.language === 'string'
      ? navigator.language.toLowerCase()
      : 'en';
  return language.startsWith('vi') ? 'vi' : 'en';
}

function lookup(dictionary: unknown, key: string): string | undefined {
  let cursor: unknown = dictionary;
  for (const part of key.split('.')) {
    if (typeof cursor !== 'object' || cursor === null) return undefined;
    cursor = (cursor as NestedDictionary)[part];
  }
  return typeof cursor === 'string' ? cursor : undefined;
}

function interpolate(template: string, params?: TranslationParams): string {
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (match, name: string) => {
    const value = params[name];
    return value === undefined ? match : String(value);
  });
}

export function translateFor(locale: Locale, key: string, params?: TranslationParams): string {
  const template = lookup(dictionaries[locale], key) ?? lookup(dictionaries.en, key);
  return template === undefined ? key : interpolate(template, params);
}

export const locale = writable<Locale>(detectLocale());

/** Reactive translator store: call `$t(...)` in Svelte templates. */
export const t = derived(locale, ($locale) => {
  return (key: string, params?: TranslationParams): string =>
    translateFor($locale, key, params);
});

export function currentLocale(): Locale {
  return get(locale);
}

export function setLocale(next: Locale): void {
  locale.set(next);
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(STORAGE_KEY, next);
    }
  } catch {
    // Best effort persistence only.
  }
  if (typeof document !== 'undefined') {
    document.documentElement.lang = next;
  }
}

/** Applies the initial locale to <html lang>. */
export function initLocale(): Locale {
  const active = detectLocale();
  setLocale(active);
  return active;
}

export function translate(key: string, params?: TranslationParams): string {
  return translateFor(get(locale), key, params);
}
