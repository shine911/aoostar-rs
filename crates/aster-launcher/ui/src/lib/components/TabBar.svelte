<script lang="ts">
  import type { TabId } from '../types';
  import { t } from '../i18n';

  let {
    active,
    onSelect,
  }: {
    active: TabId;
    onSelect: (tab: TabId) => void;
  } = $props();

  const order: TabId[] = ['home', 'logs', 'about'];
  let tablistEl: HTMLElement | undefined = $state();

  function select(tab: TabId) {
    onSelect(tab);
    tablistEl
      ?.querySelector<HTMLButtonElement>(`#tab-${tab}`)
      ?.focus();
  }

  function handleKeydown(event: KeyboardEvent) {
    const current = order.indexOf(active);
    let next: TabId | undefined;
    if (event.key === 'ArrowRight') {
      next = order[(current + 1) % order.length];
    } else if (event.key === 'ArrowLeft') {
      next = order[(current - 1 + order.length) % order.length];
    } else if (event.key === 'Home') {
      next = order[0];
    } else if (event.key === 'End') {
      next = order[order.length - 1];
    } else {
      return;
    }
    event.preventDefault();
    if (next && next !== active) {
      select(next);
    }
  }
</script>

<div
  class="tabs"
  role="tablist"
  aria-label={$t('tabs.label')}
  tabindex="-1"
  bind:this={tablistEl}
  onkeydown={handleKeydown}
>
  <button
    id="tab-home"
    type="button"
    role="tab"
    class="tab"
    aria-selected={active === 'home'}
    aria-controls="panel-home"
    tabindex={active === 'home' ? 0 : -1}
    onclick={() => select('home')}
  >
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M3 10.5 12 3l9 7.5" />
      <path d="M5 9.5V21h14V9.5" />
      <path d="M9.5 21v-6h5v6" />
    </svg>
    {$t('tabs.home')}
  </button>
  <button
    id="tab-logs"
    type="button"
    role="tab"
    class="tab"
    aria-selected={active === 'logs'}
    aria-controls="panel-logs"
    tabindex={active === 'logs' ? 0 : -1}
    onclick={() => select('logs')}
  >
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <rect x="3" y="4" width="18" height="16" rx="3" />
      <path d="m7 9 3 3-3 3" />
      <path d="M12 15h5" />
    </svg>
    {$t('tabs.logs')}
  </button>
  <button
    id="tab-about"
    type="button"
    role="tab"
    class="tab"
    aria-selected={active === 'about'}
    aria-controls="panel-about"
    tabindex={active === 'about' ? 0 : -1}
    onclick={() => select('about')}
  >
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <circle cx="12" cy="12" r="9" />
      <path d="M12 11v5" />
      <circle cx="12" cy="8" r=".7" fill="currentColor" />
    </svg>
    {$t('tabs.about')}
  </button>
</div>
