<script lang="ts">
  import { onMount } from 'svelte';
  import type { UnlistenFn } from '@tauri-apps/api/event';
  import {
    getState,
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
    StateDto,
    TabId,
    ToastMessage,
  } from './lib/types';
  import { t, translate } from './lib/i18n';
  import Header from './lib/components/Header.svelte';
  import TabBar from './lib/components/TabBar.svelte';
  import ThemesSection from './lib/components/ThemesSection.svelte';
  import RefreshSection from './lib/components/RefreshSection.svelte';
  import DisplaySection from './lib/components/DisplaySection.svelte';
  import LogsPanel from './lib/components/LogsPanel.svelte';
  import AboutPanel from './lib/components/AboutPanel.svelte';
  import Toast from './lib/components/Toast.svelte';
  import ConfirmDialog from './lib/components/ConfirmDialog.svelte';

  const LOG_REFRESH_INTERVAL_MS = 4000;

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

  let toastTimer: number | undefined;
  let logTimer: number | undefined;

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
    } catch (error) {
      loadError = errorMessage(error);
    } finally {
      loading = false;
    }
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
      } else {
        startLogTimer();
        void refreshLog(true);
      }
    };
    document.addEventListener('visibilitychange', handleVisibility);
    startLogTimer();

    return () => {
      disposed = true;
      unlisten?.();
      document.removeEventListener('visibilitychange', handleVisibility);
      stopLogTimer();
      clearToastTimer();
    };
  });
</script>

<svelte:window onkeydown={handleWindowKeydown} />

<div class="app-shell">
  {#if applied && draft}
    <Header state={applied} />
    <TabBar active={activeTab} onSelect={(tab) => (activeTab = tab)} />

    <main class="main">
      {#if activeTab === 'home'}
        <div class="panel panel-home" id="panel-home" role="tabpanel" aria-labelledby="tab-home">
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
        />
      {:else}
        <AboutPanel
          onRequestQuit={requestQuit}
          onOpenLink={(link) => void openExternalLink(link)}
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
