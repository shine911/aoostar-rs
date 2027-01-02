import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  DisplayModeValue,
  LinkId,
  SetupStatusDto,
  StateDto,
  UiStateDto,
} from './types';

export const getState = (): Promise<StateDto> => invoke<StateDto>('get_state');

export const setTheme = (theme: number): Promise<StateDto> =>
  invoke<StateDto>('set_theme', { theme });

export const setRefreshTime = (secs: number): Promise<StateDto> =>
  invoke<StateDto>('set_refresh_time', { secs });

export const setDisplayMode = (mode: DisplayModeValue): Promise<StateDto> =>
  invoke<StateDto>('set_display_mode', { mode });

export const tailLog = (lines: number): Promise<string[]> =>
  invoke<string[]>('tail_log', { lines });

export const openLogsDir = (): Promise<void> => invoke<void>('open_logs_dir');

export const openLink = (link: LinkId): Promise<void> => invoke<void>('open_link', { link });

export const getSetupStatus = (): Promise<SetupStatusDto> => invoke<SetupStatusDto>('get_setup_status');

export const installHelperService = (): Promise<SetupStatusDto> =>
  invoke<SetupStatusDto>('install_helper_service');

export const getUiState = (): Promise<UiStateDto> => invoke<UiStateDto>('get_ui_state');

export const completeOnboarding = (): Promise<UiStateDto> =>
  invoke<UiStateDto>('complete_onboarding');

export const quitApp = (): Promise<void> => invoke<void>('quit_app');

export const onStateChanged = (handler: (state: StateDto) => void): Promise<UnlistenFn> =>
  listen<StateDto>('state-changed', (event) => handler(event.payload));
