import type { DisplayModeValue, ThemeOption } from './types';
import type { TranslationParams } from './i18n';

export type Translator = (key: string, params?: TranslationParams) => string;

/** Localized theme label with fallback to the backend-provided label. */
export function themeLabel(t: Translator, index: number, fallback: string): string {
  const key = `themes.${index}`;
  const value = t(key);
  return value === key ? fallback : value;
}

export function themeOptionLabel(t: Translator, option: ThemeOption): string {
  return themeLabel(t, option.index, option.label);
}

export function modeLabel(t: Translator, mode: DisplayModeValue, fallback: string): string {
  const key = `display.modes.${mode}.name`;
  const value = t(key);
  return value === key ? fallback : value;
}

export function modeDescription(t: Translator, mode: DisplayModeValue): string {
  return t(`display.modes.${mode}.description`);
}
