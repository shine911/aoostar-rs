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
      <h2 id="quit-dialog-title" class="modal-title">{$t('footer.quitTitle')}</h2>
      <p id="quit-dialog-message" class="modal-message muted">{$t('footer.quitMessage')}</p>
      <div class="modal-actions">
        <button id="cancel-quit" type="button" class="btn secondary" onclick={onCancel} disabled={quitting}>
          {$t('footer.cancel')}
        </button>
        <button id="confirm-quit" type="button" class="btn danger" onclick={onConfirm} disabled={quitting}>
          {#if quitting}
            <span class="spinner small" aria-hidden="true"></span>
          {/if}
          {$t('footer.confirmQuit')}
        </button>
      </div>
    </div>
  </div>
{/if}
