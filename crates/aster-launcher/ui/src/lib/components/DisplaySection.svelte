<script lang="ts">
  import type { DisplayModeValue, DisplayOption } from '../types';
  import { t } from '../i18n';
  import { modeDescription, modeLabel } from '../labels';

  let {
    options,
    selected,
    disabled,
    onChange,
  }: {
    options: DisplayOption[];
    selected: DisplayModeValue;
    disabled: boolean;
    onChange: (mode: DisplayModeValue) => void;
  } = $props();
</script>

<section class="card" aria-labelledby="display-title">
  <div class="section-head compact">
    <h2 id="display-title" class="section-title">{$t('display.sectionTitle')}</h2>
    <p class="section-note muted">{$t('display.description')}</p>
  </div>

  <div class="display-options" role="radiogroup" aria-labelledby="display-title">
    {#each options as option (option.value)}
      <label
        class={{ 'display-option': true, selected: selected === option.value, disabled }}
      >
        <input
          type="radio"
          name="display"
          value={option.value}
          checked={selected === option.value}
          {disabled}
          onchange={() => onChange(option.value)}
        />
        <span class="radio-dot" aria-hidden="true"></span>
        <span class="display-copy">
          <span class="display-name">{modeLabel($t, option.value, option.label)}</span>
          <span class="display-desc muted">{modeDescription($t, option.value)}</span>
        </span>
      </label>
    {/each}
  </div>
</section>
