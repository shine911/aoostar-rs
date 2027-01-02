// Pure onboarding / helper-status mapping helpers (no DOM or Tauri imports),
// unit-tested by `scripts/onboarding.test.ts`.

import type {
  HelperState,
  OnboardingStep,
  PawnioState,
  SetupStatusDto,
  UiStateDto,
} from './types';

export type HelperTone = 'ok' | 'warn' | 'neutral';

export interface HelperChipPresentation {
  tone: HelperTone;
  labelKey: string;
}

export interface PawnioPresentation {
  tone: HelperTone;
  labelKey: string;
  showLink: boolean;
}

/** Ordered onboarding steps for the current platform (Setup is Windows-only). */
export function onboardingSteps(isWindows: boolean): OnboardingStep[] {
  return isWindows
    ? ['welcome', 'setup', 'tour', 'ready']
    : ['welcome', 'tour', 'ready'];
}

/** Moves `delta` steps from `current`, clamped to the list bounds. */
export function stepBy(
  steps: OnboardingStep[],
  current: OnboardingStep,
  delta: number,
): OnboardingStep {
  const index = steps.indexOf(current);
  if (index < 0) return steps[0];
  const next = Math.min(steps.length - 1, Math.max(0, index + delta));
  return steps[next];
}

export function isWindowsPlatform(platform: string | null | undefined): boolean {
  return platform === 'windows';
}

export function isHelperRunning(status: SetupStatusDto | null | undefined): boolean {
  return Boolean(status && status.helper_state === 'running' && status.helper_available);
}

/** Status chip for the helper card in Setup, Logs and the Home banner. */
export function helperChip(status: SetupStatusDto | null | undefined): HelperChipPresentation {
  if (!status) return { tone: 'warn', labelKey: 'helper.states.unknown' };
  const state: HelperState = status.helper_state;
  if (state === 'running') {
    return status.helper_available
      ? { tone: 'ok', labelKey: 'helper.states.running' }
      : { tone: 'warn', labelKey: 'helper.states.unavailable' };
  }
  const map: Record<Exclude<HelperState, 'running'>, HelperChipPresentation> = {
    unsupported: { tone: 'neutral', labelKey: 'helper.states.unsupported' },
    not_installed: { tone: 'warn', labelKey: 'helper.states.notInstalled' },
    installed: { tone: 'neutral', labelKey: 'helper.states.starting' },
    stopped: { tone: 'warn', labelKey: 'helper.states.stopped' },
    outdated: { tone: 'warn', labelKey: 'helper.states.outdated' },
    error: { tone: 'warn', labelKey: 'helper.states.error' },
    unavailable: { tone: 'warn', labelKey: 'helper.states.unavailable' },
  };
  return map[state];
}

/** Honest Ready-screen helper row: never claims Connected unless the helper is
 *  actually running with fresh sensor data. */
export function helperReady(status: SetupStatusDto | null | undefined): HelperChipPresentation {
  if (!status) return { tone: 'warn', labelKey: 'helper.ready.unknown' };
  const state: HelperState = status.helper_state;
  if (state === 'running' && status.helper_available) {
    return status.sensors_healthy
      ? { tone: 'ok', labelKey: 'helper.ready.connected' }
      : { tone: 'warn', labelKey: 'helper.ready.sensorsPending' };
  }
  const map: Record<Exclude<HelperState, 'running'>, HelperChipPresentation> = {
    unsupported: { tone: 'neutral', labelKey: 'helper.ready.unknown' },
    not_installed: { tone: 'warn', labelKey: 'helper.ready.notInstalled' },
    installed: { tone: 'warn', labelKey: 'helper.ready.starting' },
    stopped: { tone: 'warn', labelKey: 'helper.ready.stopped' },
    outdated: { tone: 'warn', labelKey: 'helper.ready.outdated' },
    error: { tone: 'warn', labelKey: 'helper.ready.error' },
    unavailable: { tone: 'warn', labelKey: 'helper.ready.unavailable' },
  };
  return map[state === 'running' ? 'unavailable' : state];
}

/** Description row under the Ready helper row. */
export function helperReadyDescriptionKey(status: SetupStatusDto | null | undefined): string {
  if (status && status.helper_state === 'running' && status.helper_available) {
    return status.sensors_healthy
      ? 'onboarding.ready.helperDescConnected'
      : 'onboarding.ready.helperDescPending';
  }
  return 'onboarding.ready.helperDescOff';
}

/** Home banner: only after onboarding, on Windows, while the helper is not
 *  available (missing/stopped/outdated/unreachable/error). */
export function shouldShowHelperBanner(
  onboardingCompleted: boolean,
  onboardingActive: boolean,
  status: SetupStatusDto | null | undefined,
): boolean {
  if (!onboardingCompleted || onboardingActive || !status) return false;
  if (!isWindowsPlatform(status.platform)) return false;
  if (status.helper_state === 'unsupported') return false;
  return !status.helper_available;
}

/** Install button is offered only on Windows, when the helper binary exists
 *  and the service is not already running/reachable. */
export function canOfferHelperInstall(status: SetupStatusDto | null | undefined): boolean {
  if (!status || !isWindowsPlatform(status.platform)) return false;
  if (!status.installable) return false;
  if (status.helper_state === 'unsupported') return false;
  return !isHelperRunning(status);
}

/** Maps installer errors from `install_helper_service` to friendly copy. */
export function helperInstallErrorKind(
  message: string | null | undefined,
): 'cancelled' | 'failed' | null {
  if (!message) return null;
  return /cancel/i.test(message) ? 'cancelled' : 'failed';
}

/** Logs -> Diagnostics helper card description key. */
export function helperLogsDescriptionKey(status: SetupStatusDto | null | undefined): string {
  if (!status) return 'logs.helper.descStatusUnavailable';
  if (status.helper_state === 'running' && status.helper_available) {
    if (status.sensors_healthy) return 'logs.helper.descRunningHealthy';
    if (status.hwbridge_running) return 'logs.helper.descRunningStarting';
    return 'logs.helper.descRunningIdle';
  }
  if (status.helper_state === 'outdated') return 'logs.helper.descOutdated';
  if (status.helper_state === 'unavailable' || status.helper_state === 'running') {
    return 'logs.helper.descUnavailable';
  }
  if (status.helper_state === 'error') return 'logs.helper.descError';
  return 'logs.helper.descOff';
}


/** True when the setup-status reasons indicate the install folder itself is
 *  user-writable/untrusted (portable extract outside Program Files). */
export function isUntrustedInstallReason(status: SetupStatusDto | null | undefined): boolean {
  if (!status) return false;
  const text = status.reasons.join(' ').toLowerCase();
  return (
    text.includes('not protected from non-administrators') ||
    text.includes('not protected') ||
    text.includes('untrusted') ||
    text.includes('user-writable')
  );
}

/** Guidance key shown when installable === false, per surface (Setup/Logs). */
export function helperInstallGuidanceKey(
  status: SetupStatusDto | null | undefined,
  surface: 'onboarding' | 'logs',
): string {
  if (isUntrustedInstallReason(status)) {
    return surface === 'onboarding'
      ? 'onboarding.setup.untrustedFolder'
      : 'logs.helper.untrustedFolder';
  }
  return surface === 'onboarding'
    ? 'onboarding.setup.notInstallable'
    : 'logs.helper.missingBinary';
}

/** PawnIO callout in Setup and status meta in Logs. */
export function pawnioPresentation(
  state: PawnioState | null | undefined,
): PawnioPresentation | null {
  switch (state) {
    case 'detected':
      return { tone: 'ok', labelKey: 'logs.helper.pawnioDetected', showLink: false };
    case 'not_detected':
      return { tone: 'warn', labelKey: 'logs.helper.pawnioNotDetected', showLink: true };
    case 'unknown':
      return { tone: 'neutral', labelKey: 'logs.helper.pawnioUnknown', showLink: true };
    default:
      return null;
  }
}

/** Whether a saved UI state requires onboarding on next launch. */
export function needsOnboarding(uiState: UiStateDto | null | undefined): boolean {
  return !(uiState && uiState.onboarding_completed);
}
