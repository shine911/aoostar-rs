<script lang="ts">
  import { t } from '../i18n';

  let {
    open,
    quitting,
    onCancel,
    onConfirm,
  }: {
    open: boolean;
    quitting: boolean;
    onCancel: () => void;
    onConfirm: () => void;
  } = $props();
</script>

{#if open}
  <div class="modal-backdrop">
    <div
      class="modal"
      role="dialog"
      aria-modal="true"
      aria-labelledby="quit-dialog-title"
      aria-describedby="quit-dialog-message"
      tabindex="-1"
    >
      <h2 id="quit-dialog-title" class="modal-title">{$t('quit.title')}</h2>
      <p id="quit-dialog-message" class="modal-message">{$t('quit.message')}</p>
      <div class="modal-actions">
        <button id="cancel-quit" type="button" class="btn" onclick={onCancel} disabled={quitting}>
          {$t('quit.cancel')}
        </button>
        <button id="confirm-quit" type="button" class="btn danger" onclick={onConfirm} disabled={quitting}>
          {#if quitting}
            <span class="spinner small" aria-hidden="true"></span>
          {/if}
          {$t('quit.confirm')}
        </button>
      </div>
    </div>
  </div>
{/if}
