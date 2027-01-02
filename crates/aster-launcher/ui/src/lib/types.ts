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
  | 'profile_modhack'
  | 'pawnio';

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

export type HelperState =
  | 'unsupported'
  | 'not_installed'
  | 'installed'
  | 'running'
  | 'stopped'
  | 'outdated'
  | 'error'
  | 'unavailable';

export type PawnioState = 'detected' | 'not_detected' | 'unknown' | 'not_applicable';

/** Mirrors `SetupStatusDto` from `crates/aster-launcher/src/setup.rs`. */
export interface SetupStatusDto {
  platform: string;
  helper_state: HelperState;
  helper_available: boolean;
  helper_version: string | null;
  protocol_version: number | null;
  hwbridge_running: boolean;
  sensors_healthy: boolean;
  uart_recovery_available: boolean;
  pawnio_state: PawnioState;
  installable: boolean;
  service_name: string | null;
  reasons: string[];
}

/** Mirrors `UiStateDto` from `crates/aster-launcher/src/ui_state.rs`. */
export interface UiStateDto {
  onboarding_version: number;
  onboarding_completed: boolean;
}

export type OnboardingStep = 'welcome' | 'setup' | 'tour' | 'ready';
