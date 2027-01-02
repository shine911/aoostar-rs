<script lang="ts">
  import type { ToastMessage } from '../types';
  import { t } from '../i18n';

  let {
    toast,
    onDismiss,
  }: {
    toast: ToastMessage | null;
    onDismiss: () => void;
  } = $props();
</script>

{#if toast}
  <div
    class={{ toast: true, 'toast-error': toast.kind === 'error', 'toast-success': toast.kind === 'success' }}
    role="status"
    aria-live={toast.kind === 'error' ? 'assertive' : 'polite'}
  >
    {#if toast.kind === 'error'}
      <span class="toast-icon" aria-hidden="true">!</span>
    {:else}
      <span class="toast-icon" aria-hidden="true">✓</span>
    {/if}
    <span class="toast-message">{toast.message}</span>
    <button type="button" class="toast-close" aria-label={$t('toast.dismiss')} onclick={onDismiss}>
      ×
    </button>
  </div>
{/if}
