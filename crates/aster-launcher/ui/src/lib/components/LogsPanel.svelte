<script lang="ts">
  import { tick } from 'svelte';
  import type { StateDto } from '../types';
  import { t } from '../i18n';

  let {
    appState,
    logLines,
    logLoading,
    logError,
    openingLogs,
    logUpdatedAt,
    autoRefreshSeconds,
    onRefreshLog,
    onOpenLogs,
  }: {
    appState: StateDto;
    logLines: string[];
    logLoading: boolean;
    logError: string | null;
    openingLogs: boolean;
    logUpdatedAt: number | null;
    autoRefreshSeconds: number;
    onRefreshLog: () => void;
    onOpenLogs: () => void;
  } = $props();

  const LOG_FILE_NAME = 'launcher.log';
  const LOG_TAIL_LINES = 200;

  let logViewEl: HTMLPreElement | undefined = $state();
  // Follow the tail (newest entries) unless the user scrolled up to read
  // older lines; scrolling back to the bottom resumes following.
  let stickToBottom = true;

  function handleLogScroll() {
    if (!logViewEl) return;
    stickToBottom =
      logViewEl.scrollHeight - logViewEl.scrollTop - logViewEl.clientHeight <= 24;
  }

  $effect(() => {
    void logLines;
    if (!logViewEl || !stickToBottom) return;
    void tick().then(() => {
      if (stickToBottom && logViewEl) {
        logViewEl.scrollTop = logViewEl.scrollHeight;
      }
    });
  });

  function formatClockTime(timestamp: number | null): string {
    if (timestamp === null) return '—';
    const date = new Date(timestamp);
    const pad = (value: number) => String(value).padStart(2, '0');
    return `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
  }
</script>

<div class="panel panel-logs" id="panel-logs" role="tabpanel" aria-labelledby="tab-logs">
  <div class="card diag-card" aria-labelledby="diagnostics-title">
    <div class="card-head">
      <h2 id="diagnostics-title" class="card-title">{$t('logs.diagnosticsTitle')}</h2>
      <button
        id="open-logs"
        type="button"
        class="btn small ghost"
        onclick={onOpenLogs}
        disabled={openingLogs}
      >
        {#if openingLogs}
          <span class="spinner small" aria-hidden="true"></span>
        {:else}
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
          </svg>
        {/if}
        {$t('logs.openLogs')}
      </button>
    </div>

    {#if appState.children.length > 0}
      <ul class="children">
        {#each appState.children as child (child.name)}
          <li class="child">
            <span class={{ 'child-dot': true, unhealthy: !child.healthy }} aria-hidden="true"></span>
            <span class="child-info">
              <span class="child-name">{child.name}</span>
              <span class="child-state">
                {child.healthy ? $t('logs.running') : $t('logs.unhealthy')}
              </span>
            </span>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="empty-note">{$t('logs.noChildren')}</p>
    {/if}
  </div>

  <div class="card log-card" aria-labelledby="log-title">
    <div class="card-head">
      <h2 id="log-title" class="card-title">{$t('logs.logTitle')}</h2>
      <div class="log-tools">
        <span class="meta">
          {$t('logs.logAutoRefresh', { seconds: autoRefreshSeconds, lines: LOG_TAIL_LINES })}
        </span>
        <button
          id="refresh-log"
          type="button"
          class="btn small ghost"
          onclick={onRefreshLog}
          disabled={logLoading}
        >
          {#if logLoading}
            <span class="spinner small" aria-hidden="true"></span>
          {:else}
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M20 11a8 8 0 1 0-2.3 6.3" />
              <path d="M20 4v6h-6" />
            </svg>
          {/if}
          {$t('logs.logRefresh')}
        </button>
      </div>
    </div>

    {#if logError}
      <p class="inline-error" role="alert">{$t('logs.logError', { error: logError })}</p>
    {/if}

    <pre
      id="log-view"
      class="log-view"
      aria-label={$t('logs.logTitle')}
      bind:this={logViewEl}
      onscroll={handleLogScroll}
    >{#if logLines.length > 0}{logLines.join('\n')}{:else}{$t('logs.logEmpty')}{/if}</pre>

    <div class="log-foot">
      <span>
        {$t('logs.logFooter', { file: LOG_FILE_NAME, time: formatClockTime(logUpdatedAt) })}
      </span>
      <span>{$t('logs.showingLatest')}</span>
    </div>
  </div>
</div>
