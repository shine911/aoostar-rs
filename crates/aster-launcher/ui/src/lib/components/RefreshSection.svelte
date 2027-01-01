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

<section class="card" aria-labelledby="refresh-title">
  <div class="section-head compact">
    <h2 id="refresh-title" class="section-title">{$t('refresh.sectionTitle')}</h2>
    <p class="section-note muted">{$t('refresh.description')}</p>
  </div>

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
</section>
