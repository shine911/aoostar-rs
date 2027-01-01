<script lang="ts">
  import type { StateDto } from '../types';
  import { t } from '../i18n';
  import { modeLabel, themeLabel } from '../labels';

  let { state }: { state: StateDto } = $props();

  const degradedNames = $derived(
    state.children.filter((child) => !child.healthy).map((child) => child.name),
  );
  const allHealthy = $derived(degradedNames.length === 0);
</script>

<header class="app-header">
  <div class="brand">
    <div class="brand-mark" aria-hidden="true">
      <svg viewBox="0 0 24 24" width="22" height="22" fill="none" stroke="currentColor" stroke-width="1.8">
        <rect x="2.5" y="4.5" width="19" height="12.5" rx="2.2" />
        <path d="M8 20.5h8M12 17v3.5" stroke-linecap="round" />
        <path d="M7 10.5h2.2M10.9 10.5h2.2M14.8 10.5H17" stroke-linecap="round" />
      </svg>
    </div>
    <div class="brand-copy">
      <h1 class="app-title">{$t('header.title')}</h1>
      <p class="header-summary muted">
        {$t('header.summary', {
          theme: themeLabel(
            $t,
            state.theme.current,
            state.theme.options.find((option) => option.index === state.theme.current)?.label ??
              String(state.theme.current),
          ),
          refresh: $t('refresh.option', { seconds: state.refresh.current }),
          display: modeLabel(
            $t,
            state.display.current,
            state.display.options.find((option) => option.value === state.display.current)?.label ??
              state.display.current,
          ),
        })}
      </p>
    </div>
  </div>

  <div class="header-meta">
    <span class="version-chip">{$t('header.version', { version: state.version })}</span>
    <span class={{ 'status-chip': true, degraded: !allHealthy }} role="status">
      <span class="chip-dot" aria-hidden="true"></span>
      {#if allHealthy}
        {$t('header.statusAll')}
      {:else}
        {$t('header.statusDegraded', { names: degradedNames.join(', ') })}
      {/if}
    </span>
  </div>
</header>
