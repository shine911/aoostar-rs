<script lang="ts">
  import type { StateDto } from '../types';
  import { t } from '../i18n';

  let {
    state,
    logLines,
    logLoading,
    logError,
    openingLogs,
    autoRefreshSeconds,
    onRefreshLog,
    onOpenLogs,
  }: {
    state: StateDto;
    logLines: string[];
    logLoading: boolean;
    logError: string | null;
    openingLogs: boolean;
    autoRefreshSeconds: number;
    onRefreshLog: () => void;
    onOpenLogs: () => void;
  } = $props();
</script>

<section class="diagnostics-grid" aria-labelledby="diagnostics-title">
  <div class="card diagnostics-card">
    <h2 id="diagnostics-title" class="section-title">{$t('diagnostics.sectionTitle')}</h2>

    <h3 class="subsection-title">{$t('diagnostics.childrenTitle')}</h3>
    <ul class="child-list">
      {#each state.children as child (child.name)}
        <li class="child-row">
          <span class="child-name">{child.name}</span>
          <span class={{ 'status-pill': true, ok: child.healthy, down: !child.healthy }}>
            <span class="pill-dot" aria-hidden="true"></span>
            {child.healthy ? $t('diagnostics.running') : $t('diagnostics.problem')}
          </span>
        </li>
      {:else}
        <li class="muted small">{$t('diagnostics.noChildren')}</li>
      {/each}
    </ul>

    <div class="config-line">
      <span class="muted small">{$t('diagnostics.configFile')}</span>
      <code class="config-path">{state.paths.config}</code>
    </div>

    <button id="open-logs" type="button" class="btn secondary" onclick={onOpenLogs} disabled={openingLogs}>
      {#if openingLogs}
        <span class="spinner small" aria-hidden="true"></span>
      {/if}
      {$t('diagnostics.openLogs')}
    </button>
  </div>

  <div class="card log-card">
    <div class="log-head">
      <div>
        <h3 class="subsection-title">{$t('diagnostics.logTitle')}</h3>
        <p class="muted small log-hint">
          {$t('diagnostics.logAutoRefresh', { seconds: autoRefreshSeconds })}
        </p>
      </div>
      <button id="refresh-log" type="button" class="btn secondary" onclick={onRefreshLog} disabled={logLoading}>
        {#if logLoading}
          <span class="spinner small" aria-hidden="true"></span>
        {/if}
        {$t('diagnostics.logRefresh')}
      </button>
    </div>

    {#if logError}
      <p class="inline-error" role="alert">{$t('diagnostics.logError', { error: logError })}</p>
    {/if}

    <pre id="log-view" class="log-view" aria-label={$t('diagnostics.logTitle')}>{#if logLines.length > 0}{logLines.join('\n')}{:else}{$t('diagnostics.logEmpty')}{/if}</pre>
  </div>
</section>
