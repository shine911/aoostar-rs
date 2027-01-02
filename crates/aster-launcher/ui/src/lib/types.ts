// Mirrors the snake_case JSON produced by the Rust backend
// (crates/aster-launcher/src/state.rs).

export type DisplayModeValue = 'on' | 'off' | 'follow';

export type TabId = 'home' | 'logs' | 'about';

/** Fixed About-tab link IDs accepted by the Rust `open_link` command. */
export type LinkId =
  | 'repo'
  | 'issues'
  | 'releases'
  | 'license_mit'
  | 'license_apache'
  | 'upstream'
  | 'profile_shine911'
  | 'profile_zehnm'
  | 'profile_modhack';

export interface ThemeOption {
  index: number;
  label: string;
}

export interface ThemeState {
  current: number;
  options: ThemeOption[];
}

export interface RefreshState {
  current: number;
  options: number[];
}

export interface DisplayOption {
  index: number;
  value: DisplayModeValue;
  label: string;
}

export interface DisplayState {
  current: DisplayModeValue;
  options: DisplayOption[];
}

export interface ChildStatus {
  name: string;
  healthy: boolean;
}

export interface PathsState {
  config: string;
  logs: string;
}

export interface StateDto {
  version: string;
  platform: string;
  theme: ThemeState;
  refresh: RefreshState;
  display: DisplayState;
  children: ChildStatus[];
  paths: PathsState;
  config_exists: boolean;
}

export interface Draft {
  theme: number;
  refresh: number;
  display: DisplayModeValue;
}

export interface DraftChanges {
  theme?: number;
  refresh?: number;
  display?: DisplayModeValue;
}

export interface ToastMessage {
  kind: 'success' | 'error';
  message: string;
}
