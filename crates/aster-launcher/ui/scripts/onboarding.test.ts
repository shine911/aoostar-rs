import assert from 'node:assert/strict';
import test from 'node:test';
import {
  canOfferHelperInstall,
  helperChip,
  helperInstallErrorKind,
  helperInstallGuidanceKey,
  helperLogsDescriptionKey,
  helperReady,
  isUntrustedInstallReason,
  helperReadyDescriptionKey,
  isHelperRunning,
  needsOnboarding,
  onboardingSteps,
  pawnioPresentation,
  shouldShowHelperBanner,
  stepBy,
} from '../src/lib/onboarding.ts';
import type { HelperState, SetupStatusDto } from '../src/lib/types.ts';

function status(patch: Partial<SetupStatusDto> = {}): SetupStatusDto {
  return {
    platform: 'windows',
    helper_state: 'not_installed',
    helper_available: false,
    helper_version: null,
    protocol_version: null,
    hwbridge_running: false,
    sensors_healthy: false,
    uart_recovery_available: false,
    pawnio_state: 'not_detected',
    installable: true,
    service_name: 'aoostar-helper',
    reasons: [],
    ...patch,
  };
}

test('onboarding step lists skip Setup off Windows', () => {
  assert.deepEqual(onboardingSteps(true), ['welcome', 'setup', 'tour', 'ready']);
  assert.deepEqual(onboardingSteps(false), ['welcome', 'tour', 'ready']);
  assert.equal(stepBy(onboardingSteps(true), 'welcome', 1), 'setup');
  assert.equal(stepBy(onboardingSteps(false), 'welcome', 1), 'tour');
  assert.equal(stepBy(onboardingSteps(false), 'tour', -1), 'welcome');
  assert.equal(stepBy(onboardingSteps(false), 'ready', 1), 'ready');
  assert.equal(stepBy(onboardingSteps(false), 'welcome', -1), 'welcome');
});

test('helper chip maps every helper state', () => {
  assert.equal(helperChip(status({ helper_state: 'running', helper_available: true })).labelKey, 'helper.states.running');
  assert.equal(helperChip(status({ helper_state: 'running', helper_available: true })).tone, 'ok');
  assert.equal(helperChip(status({ helper_state: 'running', helper_available: false })).labelKey, 'helper.states.unavailable');
  assert.equal(helperChip(status({ helper_state: 'not_installed' })).labelKey, 'helper.states.notInstalled');
  assert.equal(helperChip(status({ helper_state: 'stopped' })).labelKey, 'helper.states.stopped');
  assert.equal(helperChip(status({ helper_state: 'outdated' })).labelKey, 'helper.states.outdated');
  assert.equal(helperChip(status({ helper_state: 'unavailable' })).labelKey, 'helper.states.unavailable');
  assert.equal(helperChip(status({ helper_state: 'error' })).labelKey, 'helper.states.error');
  assert.equal(helperChip(status({ helper_state: 'installed' })).labelKey, 'helper.states.starting');
  assert.equal(helperChip(status({ helper_state: 'unsupported' })).labelKey, 'helper.states.unsupported');
  assert.equal(helperChip(null).labelKey, 'helper.states.unknown');
  const states: HelperState[] = [
    'unsupported',
    'not_installed',
    'installed',
    'running',
    'stopped',
    'outdated',
    'error',
    'unavailable',
  ];
  for (const state of states) {
    assert.ok(helperChip(status({ helper_state: state })).labelKey.startsWith('helper.states.'));
  }
});

test('ready status is honest about skipped/installed helper', () => {
  assert.equal(
    helperReady(status({ helper_state: 'running', helper_available: true, sensors_healthy: true })).labelKey,
    'helper.ready.connected',
  );
  assert.equal(
    helperReady(status({ helper_state: 'running', helper_available: true, sensors_healthy: false })).labelKey,
    'helper.ready.sensorsPending',
  );
  assert.equal(helperReady(status({ helper_state: 'not_installed' })).labelKey, 'helper.ready.notInstalled');
  assert.equal(helperReady(status({ helper_state: 'not_installed' })).tone, 'warn');
  assert.equal(helperReady(status({ helper_state: 'stopped' })).labelKey, 'helper.ready.stopped');
  assert.equal(helperReady(status({ helper_state: 'outdated' })).labelKey, 'helper.ready.outdated');
  assert.equal(helperReady(status({ helper_state: 'unavailable' })).labelKey, 'helper.ready.unavailable');
  assert.equal(helperReady(status({ helper_state: 'error' })).labelKey, 'helper.ready.error');
  assert.equal(helperReady(status({ helper_state: 'installed' })).labelKey, 'helper.ready.starting');
  assert.equal(helperReady(null).labelKey, 'helper.ready.unknown');
  assert.equal(
    helperReadyDescriptionKey(status({ helper_state: 'running', helper_available: true, sensors_healthy: true })),
    'onboarding.ready.helperDescConnected',
  );
  assert.equal(
    helperReadyDescriptionKey(status({ helper_state: 'running', helper_available: true, sensors_healthy: false })),
    'onboarding.ready.helperDescPending',
  );
  assert.equal(helperReadyDescriptionKey(status({ helper_state: 'not_installed' })), 'onboarding.ready.helperDescOff');
});

test('home banner only shows for completed Windows onboarding without a helper', () => {
  assert.equal(shouldShowHelperBanner(true, false, status()), true);
  assert.equal(shouldShowHelperBanner(true, false, status({ helper_state: 'stopped' })), true);
  assert.equal(shouldShowHelperBanner(true, false, status({ helper_state: 'outdated' })), true);
  assert.equal(shouldShowHelperBanner(true, false, status({ helper_state: 'running', helper_available: true })), false);
  assert.equal(shouldShowHelperBanner(true, true, status()), false);
  assert.equal(shouldShowHelperBanner(false, false, status()), false);
  assert.equal(shouldShowHelperBanner(true, false, status({ platform: 'linux', helper_state: 'unsupported' })), false);
  assert.equal(shouldShowHelperBanner(true, false, null), false);
});

test('install offer requires Windows + installable + not running', () => {
  assert.equal(canOfferHelperInstall(status()), true);
  assert.equal(canOfferHelperInstall(status({ installable: false })), false);
  assert.equal(canOfferHelperInstall(status({ helper_state: 'running', helper_available: true })), false);
  assert.equal(canOfferHelperInstall(status({ platform: 'linux', helper_state: 'unsupported' })), false);
  assert.equal(canOfferHelperInstall(null), false);
  assert.equal(isHelperRunning(status({ helper_state: 'running', helper_available: true })), true);
  assert.equal(isHelperRunning(status({ helper_state: 'running', helper_available: false })), false);
});

test('installer errors classify UAC cancel vs generic failure', () => {
  assert.equal(helperInstallErrorKind('UAC prompt was cancelled; the helper service was not installed.'), 'cancelled');
  assert.equal(helperInstallErrorKind('Helper service installation failed (exit code 5)'), 'failed');
  assert.equal(helperInstallErrorKind(null), null);
  assert.equal(helperInstallErrorKind(''), null);
});

test('logs description and PawnIO presentation cover states', () => {
  assert.equal(
    helperLogsDescriptionKey(status({ helper_state: 'running', helper_available: true, sensors_healthy: true })),
    'logs.helper.descRunningHealthy',
  );
  assert.equal(
    helperLogsDescriptionKey(status({ helper_state: 'running', helper_available: true, hwbridge_running: true })),
    'logs.helper.descRunningStarting',
  );
  assert.equal(
    helperLogsDescriptionKey(status({ helper_state: 'running', helper_available: true, hwbridge_running: false })),
    'logs.helper.descRunningIdle',
  );
  assert.equal(helperLogsDescriptionKey(status({ helper_state: 'not_installed' })), 'logs.helper.descOff');
  assert.equal(helperLogsDescriptionKey(status({ helper_state: 'outdated' })), 'logs.helper.descOutdated');
  assert.equal(helperLogsDescriptionKey(status({ helper_state: 'unavailable' })), 'logs.helper.descUnavailable');
  assert.equal(helperLogsDescriptionKey(status({ helper_state: 'error' })), 'logs.helper.descError');
  assert.equal(helperLogsDescriptionKey(null), 'logs.helper.descStatusUnavailable');
  assert.deepEqual(pawnioPresentation('not_detected'), {
    tone: 'warn',
    labelKey: 'logs.helper.pawnioNotDetected',
    showLink: true,
  });
  assert.deepEqual(pawnioPresentation('detected'), {
    tone: 'ok',
    labelKey: 'logs.helper.pawnioDetected',
    showLink: false,
  });
  assert.deepEqual(pawnioPresentation('unknown'), {
    tone: 'neutral',
    labelKey: 'logs.helper.pawnioUnknown',
    showLink: true,
  });
  assert.equal(pawnioPresentation('not_applicable'), null);
  assert.equal(pawnioPresentation(undefined), null);
});

test('needsOnboarding tolerates missing completion state', () => {
  assert.equal(needsOnboarding(null), true);
  assert.equal(needsOnboarding({ onboarding_version: 1, onboarding_completed: false }), true);
  assert.equal(needsOnboarding({ onboarding_version: 1, onboarding_completed: true }), false);
});

test('install guidance distinguishes untrusted folders from missing binary', () => {
  const untrusted = status({
    installable: false,
    reasons: [
      'Install folder is not protected from non-administrators — run install.ps1 from an elevated PowerShell to install into C:\\Program Files\\AOOSTAR LCD (user-writable)',
    ],
  });
  const missing = status({
    installable: false,
    reasons: ['bin\\aster-helper.exe is missing from the install folder; reinstall with install.ps1'],
  });
  assert.equal(isUntrustedInstallReason(untrusted), true);
  assert.equal(isUntrustedInstallReason(missing), false);
  assert.equal(isUntrustedInstallReason(null), false);
  assert.equal(helperInstallGuidanceKey(untrusted, 'onboarding'), 'onboarding.setup.untrustedFolder');
  assert.equal(helperInstallGuidanceKey(untrusted, 'logs'), 'logs.helper.untrustedFolder');
  assert.equal(helperInstallGuidanceKey(missing, 'onboarding'), 'onboarding.setup.notInstallable');
  assert.equal(helperInstallGuidanceKey(missing, 'logs'), 'logs.helper.missingBinary');
  assert.equal(helperInstallGuidanceKey(null, 'onboarding'), 'onboarding.setup.notInstallable');
});
