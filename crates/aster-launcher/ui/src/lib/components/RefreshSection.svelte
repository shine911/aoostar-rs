<script lang="ts">
  import { t } from '../i18n';

  let {
    options,
    selected,
    disabled,
    onChange,
  }: {
    options: number[];
    selected: number;
    disabled: boolean;
    onChange: (seconds: number) => void;
  } = $props();
</script>

<section class="card refresh-card" aria-labelledby="refresh-title">
  <div class="card-head">
    <h2 id="refresh-title" class="card-title">{$t('refresh.sectionTitle')}</h2>
  </div>
  <p class="card-desc">{$t('refresh.description')}</p>

  <div class="segmented" role="radiogroup" aria-labelledby="refresh-title">
    {#each options as seconds (seconds)}
      <label class={{ segment: true, selected: selected === seconds, disabled }}>
        <input
          type="radio"
          name="refresh"
          value={seconds}
          checked={selected === seconds}
          {disabled}
          aria-label={$t('refresh.optionAria', { seconds })}
          onchange={() => onChange(seconds)}
        />
        <span>{$t('refresh.option', { seconds })}</span>
      </label>
    {/each}
  </div>

  <p class="mini-note">{$t('refresh.note')}</p>
</section>
