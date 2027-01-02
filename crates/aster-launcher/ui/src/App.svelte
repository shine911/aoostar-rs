<script lang="ts">
  import { onMount } from 'svelte';
  import type { UnlistenFn } from '@tauri-apps/api/event';
  import {
    completeOnboarding,
    getSetupStatus,
    getState,
    getUiState,
    installHelperService,
    onStateChanged,
    openLink,
    openLogsDir,
    quitApp,
    setDisplayMode,
    setRefreshTime,
    setTheme,
    tailLog,
  } from './lib/api';
  import type {
    DisplayModeValue,
    Draft,
    DraftChanges,
    LinkId,
    SetupStatusDto,
    StateDto,
    TabId,
    ToastMessage,
    UiStateDto,
  } from './lib/types';
  import { t, translate } from './lib/i18n';
  import { helperChip, needsOnboarding, shouldShowHelperBanner } from './lib/onboarding';
  import Header from './lib/components/Header.svelte';
  import TabBar from './lib/components/TabBar.svelte';
  import ThemesSection from './lib/components/ThemesSection.svelte';
  import RefreshSection from './lib/components/RefreshSection.svelte';
  import DisplaySection from './lib/components/DisplaySection.svelte';
  import LogsPanel from './lib/components/LogsPanel.svelte';
  import AboutPanel from './lib/components/AboutPanel.svelte';
  import Onboarding from './lib/components/Onboarding.svelte';
  import Toast from './lib/components/Toast.svelte';
  import ConfirmDialog from './lib/components/ConfirmDialog.svelte';

  const LOG_REFRESH_INTERVAL_MS = 4000;
  const SETUP_REFRESH_INTERVAL_MS = 3000;

  let applied = $state<StateDto | null>(null);
  let draft = $state<Draft | null>(null);
  let loading = $state(true);
  let loadError = $state<string | null>(null);
  let saving = $state(false);
  let openingLogs = $state(false);
  let logLines = $state<string[]>([]);
  let logLoading = $state(false);
  let logError = $state<string | null>(null);
  let logUpdatedAt = $state<number | null>(null);
  let activeTab = $state<TabId>('home');
  let toast = $state<ToastMessage | null>(null);
  let confirmQuit = $state(false);
  let quitting = $state(false);
  let uiState = $state<UiStateDto | null>(null);
  let setupStatus = $state<SetupStatusDto | null>(null);
  let setupError = $state<string | null>(null);
  let setupRefreshing = $state(false);
  let installingHelper = $state(false);
  let helperInstallError = $state<string | null>(null);
  let onboardingActive = $state(false);
  let completingOnboarding = $state(false);

  let toastTimer: number | undefined;
  let logTimer: number | undefined;
  let setupTimer: number | undefined;
  let setupSeq = 0;
  let setupPollInFlight = false;

  function draftFromState(state: StateDto): Draft {
    return {
      theme: state.theme.current,
      refresh: state.refresh.current,
      display: state.display.current,
    };
  }

  function countChanges(d: Draft, a: StateDto): number {
    let count = 0;
    if (d.theme !== a.theme.current) count += 1;
    if (d.refresh !== a.refresh.current) count += 1;
    if (d.display !== a.display.current) count += 1;
    return count;
  }

  const dirtyCount = $derived(applied && draft ? countChanges(draft, applied) : 0);
  const dirty = $derived(dirtyCount > 0);
  const isWindows = $derived((setupStatus?.platform ?? applied?.platform) === 'windows');
  const onboardingCompleted = $derived(uiState?.onboarding_completed === true);
  const showHelperBanner = $derived(
    applied !== null &&
      onboardingCompleted &&
      !onboardingActive &&
      shouldShowHelperBanner(onboardingCompleted, onboardingActive, setupStatus),
  );
  const bannerStateKey = $derived(helperChip(setupStatus).labelKey);

  function errorMessage(error: unknown): string {
    if (typeof error === 'string') return error;
    if (error instanceof Error) return error.message;
    try {
      return JSON.stringify(error);
    } catch {
      return String(error);
    }
  }

  function clearToastTimer() {
    if (toastTimer !== undefined) {
      window.clearTimeout(toastTimer);
      toastTimer = undefined;
    }
  }

  function showToast(kind: ToastMessage['kind'], message: string) {
    clearToastTimer();
    toast = { kind, message };
    if (kind === 'success') {
      toastTimer = window.setTimeout(() => {
        toast = null;
        toastTimer = undefined;
      }, 3500);
    }
  }

  function dismissToast() {
    clearToastTimer();
    toast = null;
  }

  /**
   * Applies an applied-state update from get_state/state-changed.
   * A clean draft follows the new applied state; a dirty draft is preserved
   * while the applied baseline updates underneath it.
   */
  function applyIncoming(next: StateDto) {
    const wasDirty = applied && draft ? countChanges(draft, applied) > 0 : false;
    applied = next;
    if (!draft || !wasDirty) {
      draft = draftFromState(next);
    }
  }

  function updateDraft(patch: Partial<Draft>) {
    if (!draft || saving) return;
    draft = { ...draft, ...patch };
  }

  function resetDraft() {
    if (!applied || saving) return;
    draft = draftFromState(applied);
  }

  async function loadInitial() {
    loading = true;
    loadError = null;
    try {
      const state = await getState();
      applyIncoming(state);
      let nextUiState: UiStateDto = { onboarding_version: 1, onboarding_completed: false };
      try {
        nextUiState = await getUiState();
      } catch {
        // Fall back to showing onboarding if ui-state can't be read; the
        // backend already treats missing/corrupt files as not completed.
      }
      uiState = nextUiState;
      try {
        setupStatus = await getSetupStatus();
        setupError = null;
      } catch (error) {
        setupError = errorMessage(error);
      }
      onboardingActive = needsOnboarding(uiState);
    } catch (error) {
      loadError = errorMessage(error);
    } finally {
      loading = false;
    }
  }

  async function refreshSetup(mode: 'silent' | 'manual' = 'silent') {
    if (mode === 'manual') {
      if (setupRefreshing) return;
      setupRefreshing = true;
    } else {
      if (setupPollInFlight || setupRefreshing || installingHelper) return;
      setupPollInFlight = true;
    }
    const seq = ++setupSeq;
    try {
      const next = await getSetupStatus();
      if (seq === setupSeq) {
        setupStatus = next;
        setupError = null;
      }
    } catch (error) {
      if (seq === setupSeq) {
        setupError = errorMessage(error);
      }
    } finally {
      if (mode === 'manual') setupRefreshing = false;
      else setupPollInFlight = false;
    }
  }

  function requestRefreshSetup(manual: boolean) {
    void refreshSetup(manual ? 'manual' : 'silent');
  }

  async function installHelper() {
    if (installingHelper) return;
    installingHelper = true;
    helperInstallError = null;
    let failed = false;
    try {
      setupStatus = await installHelperService();
      setupError = null;
      showToast('success', translate('toast.helperInstalled'));
    } catch (error) {
      helperInstallError = errorMessage(error);
      failed = true;
    } finally {
      installingHelper = false;
    }
    if (failed) {
      void refreshSetup('silent');
    }
  }

  async function finishOnboarding() {
    if (completingOnboarding) return;
    completingOnboarding = true;
    try {
      uiState = await completeOnboarding();
      onboardingActive = false;
      activeTab = 'home';
      helperInstallError = null;
    } catch (error) {
      showToast(
        'error',
        translate('toast.onboardingSaveFailed', { error: errorMessage(error) }),
      );
    } finally {
      completingOnboarding = false;
    }
  }

  function replayOnboarding() {
    helperInstallError = null;
    activeTab = 'home';
    onboardingActive = true;
    void refreshSetup('silent');
  }

  function selectTab(tab: TabId) {
    activeTab = tab;
    if (tab === 'logs') {
      void refreshSetup('silent');
      void refreshLog(true);
    }
  }

  function openLogsForSetup() {
    activeTab = 'logs';
    void refreshSetup('silent');
    void refreshLog(true);
  }

  async function save() {
    if (!applied || !draft || saving) return;
    const changes: DraftChanges = {};
    if (draft.theme !== applied.theme.current) changes.theme = draft.theme;
    if (draft.refresh !== applied.refresh.current) changes.refresh = draft.refresh;
    if (draft.display !== applied.display.current) changes.display = draft.display;
    if (
      changes.theme === undefined &&
      changes.refresh === undefined &&
      changes.display === undefined
    ) {
      return;
    }

    saving = true;
    let latest: StateDto | null = null;
    let failed = false;
    let failure: unknown = null;

    try {
      if (changes.theme !== undefined) latest = await setTheme(changes.theme);
      if (changes.refresh !== undefined) latest = await setRefreshTime(changes.refresh);
      if (changes.display !== undefined) latest = await setDisplayMode(changes.display);
    } catch (error) {
      failed = true;
      failure = error;
    }

    if (failed) {
      // A partial save may have succeeded before the error; refresh from the
      // backend so the UI reflects reality and discard stale draft edits.
      try {
        latest = await getState();
      } catch {
        // Keep the last known state if get_state also fails.
      }
      if (latest) {
        applied = latest;
        draft = draftFromState(latest);
      }
      saving = false;
      showToast('error', translate('toast.saveFailed', { error: errorMessage(failure) }));
      return;
    }

    if (!latest) {
      try {
        latest = await getState();
      } catch {
        // The mutation succeeded; the next state-changed event will catch up.
      }
    }
    if (latest) {
      applied = latest;
      draft = draftFromState(latest);
    }
    saving = false;
    showToast('success', translate('toast.saved'));
  }

  async function refreshLog(silent = false) {
    if (!silent) logLoading = true;
    try {
      logLines = await tailLog(200);
      logError = null;
      logUpdatedAt = Date.now();
    } catch (error) {
      const message = errorMessage(error);
      logError = message;
      if (!silent) {
        showToast('error', translate('toast.logFailed', { error: message }));
      }
    } finally {
      if (!silent) logLoading = false;
    }
  }

  function stopLogTimer() {
    if (logTimer !== undefined) {
      window.clearInterval(logTimer);
      logTimer = undefined;
    }
  }

  function startLogTimer() {
    stopLogTimer();
    if (document.hidden) return;
    logTimer = window.setInterval(() => {
      if (!document.hidden) void refreshLog(true);
    }, LOG_REFRESH_INTERVAL_MS);
  }

  function shouldPollSetup(): boolean {
    if (typeof document === 'undefined' || document.hidden) return false;
    return onboardingActive || activeTab === 'logs';
  }

  function stopSetupTimer() {
    if (setupTimer !== undefined) {
      window.clearInterval(setupTimer);
      setupTimer = undefined;
    }
  }

  function startSetupTimer() {
    stopSetupTimer();
    if (!shouldPollSetup()) return;
    setupTimer = window.setInterval(() => {
      if (shouldPollSetup()) void refreshSetup('silent');
    }, SETUP_REFRESH_INTERVAL_MS);
  }

  async function openLogs() {
    if (openingLogs) return;
    openingLogs = true;
    try {
      await openLogsDir();
    } catch (error) {
      showToast('error', translate('toast.openLogsFailed', { error: errorMessage(error) }));
    } finally {
      openingLogs = false;
    }
  }

  async function openExternalLink(link: LinkId) {
    try {
      await openLink(link);
    } catch (error) {
      showToast('error', translate('toast.openLinkFailed', { error: errorMessage(error) }));
    }
  }

  function requestQuit() {
    confirmQuit = true;
  }

  function cancelQuit() {
    if (!quitting) confirmQuit = false;
  }

  async function confirmQuitAction() {
    if (quitting) return;
    quitting = true;
    try {
      await quitApp();
      confirmQuit = false;
    } catch (error) {
      quitting = false;
      confirmQuit = false;
      showToast('error', translate('toast.quitFailed', { error: errorMessage(error) }));
    }
  }

  function handleWindowKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape' && confirmQuit && !quitting) {
      confirmQuit = false;
    }
  }

  onMount(() => {
    let disposed = false;
    let unlisten: UnlistenFn | undefined;

    void onStateChanged((next) => {
      if (!disposed) applyIncoming(next);
    })
      .then((fn) => {
        if (disposed) {
          fn();
        } else {
          unlisten = fn;
        }
      })
      .catch((error) => {
        if (!disposed) {
          showToast(
            'error',
            translate('toast.listenFailed', { error: errorMessage(error) }),
          );
        }
      });

    void loadInitial().then(() => refreshLog(true));

    const handleVisibility = () => {
      if (document.hidden) {
        stopLogTimer();
        stopSetupTimer();
      } else {
        startLogTimer();
        void refreshLog(true);
        startSetupTimer();
        if (shouldPollSetup()) void refreshSetup('silent');
      }
    };
    document.addEventListener('visibilitychange', handleVisibility);
    startLogTimer();

    return () => {
      disposed = true;
      unlisten?.();
      document.removeEventListener('visibilitychange', handleVisibility);
      stopLogTimer();
      stopSetupTimer();
      clearToastTimer();
    };
  });

  // Refreshes setup status periodically while onboarding is active or the
  // Logs tab (Diagnostics) is visible; pauses when the window is hidden.
  $effect(() => {
    onboardingActive;
    activeTab;
    startSetupTimer();
    return () => stopSetupTimer();
  });
</script>

<svelte:window onkeydown={handleWindowKeydown} />

<div class="app-shell">
  {#if onboardingActive && applied}
    <Onboarding
      {isWindows}
      {setupStatus}
      {setupError}
      {setupRefreshing}
      {installingHelper}
      {helperInstallError}
      completing={completingOnboarding}
      onInstallHelper={() => void installHelper()}
      onRefreshSetup={requestRefreshSetup}
      onOpenLink={(link) => void openExternalLink(link)}
      onComplete={() => void finishOnboarding()}
    />
  {:else if applied && draft}
    <Header state={applied} />
    <TabBar active={activeTab} onSelect={selectTab} />

    <main class="main">
      {#if activeTab === 'home'}
        <div class="panel panel-home" id="panel-home" role="tabpanel" aria-labelledby="tab-home">
          {#if showHelperBanner && setupStatus}
            <div class="helper-banner" role="status">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M12 3 2.5 20h19z" />
                <path d="M12 9v5" />
                <circle cx="12" cy="17" r=".7" fill="currentColor" />
              </svg>
              <span class="helper-banner-text">
                {$t('home.helperBanner', { state: $t(bannerStateKey) })}
              </span>
              <button
                id="helper-banner-setup"
                type="button"
                class="btn small"
                onclick={openLogsForSetup}
              >
                {$t('home.helperBannerAction')}
              </button>
            </div>
          {/if}
          <ThemesSection
            options={applied.theme.options}
            selected={draft.theme}
            disabled={saving}
            onChange={(index) => updateDraft({ theme: index })}
          />

          <div class="home-row">
            <RefreshSection
              options={applied.refresh.options}
              selected={draft.refresh}
              disabled={saving}
              onChange={(seconds) => updateDraft({ refresh: seconds })}
            />
            <DisplaySection
              options={applied.display.options}
              selected={draft.display}
              disabled={saving}
              onChange={(mode: DisplayModeValue) => updateDraft({ display: mode })}
            />
          </div>

          <div class="actionbar">
            <span class={{ 'save-state': true, dirty }}>
              <span class="dot" aria-hidden="true"></span>
              {dirty ? $t('actions.dirty', { count: dirtyCount }) : $t('actions.clean')}
            </span>
            <div class="btn-row">
              <button
                id="discard-changes"
                type="button"
                class="btn ghost"
                onclick={resetDraft}
                disabled={!dirty || saving}
              >
                {$t('actions.reset')}
              </button>
              <button
                id="save-changes"
                type="button"
                class="btn primary"
                onclick={() => void save()}
                disabled={!dirty || saving}
                aria-busy={saving}
              >
                {#if saving}
                  <span class="spinner small" aria-hidden="true"></span>
                {/if}
                {saving ? $t('actions.saving') : $t('actions.save')}
              </button>
            </div>
          </div>
        </div>
      {:else if activeTab === 'logs'}
        <LogsPanel
          appState={applied}
          {logLines}
          {logLoading}
          {logError}
          {logUpdatedAt}
          {openingLogs}
          autoRefreshSeconds={LOG_REFRESH_INTERVAL_MS / 1000}
          onRefreshLog={() => void refreshLog(false)}
          onOpenLogs={() => void openLogs()}
          {setupStatus}
          {setupError}
          {setupRefreshing}
          {installingHelper}
          {helperInstallError}
          onRefreshSetup={() => void refreshSetup('manual')}
          onInstallHelper={() => void installHelper()}
          onOpenLink={(link) => void openExternalLink(link)}
        />
      {:else}
        <AboutPanel
          onRequestQuit={requestQuit}
          onOpenLink={(link) => void openExternalLink(link)}
          onReplayOnboarding={replayOnboarding}
        />
      {/if}
    </main>
  {:else if loading}
    <div class="center-state" role="status">
      <span class="spinner large" aria-hidden="true"></span>
      <p>{translate('app.loading')}</p>
    </div>
  {:else if loadError}
    <div class="center-state error-state" role="alert">
      <p>{translate('errors.loadFailed', { error: loadError })}</p>
      <button type="button" class="btn primary" onclick={() => void loadInitial()}>
        {translate('actions.retry')}
      </button>
    </div>
  {/if}

  <Toast {toast} onDismiss={dismissToast} />
  <ConfirmDialog
    open={confirmQuit}
    {quitting}
    onCancel={cancelQuit}
    onConfirm={() => void confirmQuitAction()}
  />
</div>
