<script lang="ts">
  import type { StateDto } from '../types';
  import { t } from '../i18n';
  import { modeLabel, themeLabel } from '../labels';
  import { formatAppVersion } from '../version';

  let { state }: { state: StateDto } = $props();

  const degradedNames = $derived(
    state.children.filter((child) => !child.healthy).map((child) => child.name),
  );
  const allHealthy = $derived(degradedNames.length === 0);
</script>

<header class="app-header">
  <div class="brand">
    <span class="app-logo" aria-hidden="true">
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <rect x="3" y="4" width="18" height="12" rx="2" />
        <path d="M8 20h8" />
        <path d="M12 16v4" />
      </svg>
    </span>
    <div class="brand-copy">
      <h1 class="app-title">{$t('header.title')}</h1>
      <p class="header-summary">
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

  <div class="badges">
    <span class={{ 'badge status': true, degraded: !allHealthy }} role="status">
      <span class="dot" aria-hidden="true"></span>
      {#if allHealthy}
        {$t('header.statusAll')}
      {:else}
        {$t('header.statusDegraded', { names: degradedNames.join(', ') })}
      {/if}
    </span>
    <span class="badge version">{formatAppVersion(state.version)}</span>
  </div>
</header>
