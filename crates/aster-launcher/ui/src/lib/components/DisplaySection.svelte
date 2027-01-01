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

<section class="card display-card" aria-labelledby="display-title">
  <div class="card-head">
    <h2 id="display-title" class="card-title">{$t('display.sectionTitle')}</h2>
    <p class="card-desc">{$t('display.description')}</p>
  </div>

  <div class="options" role="radiogroup" aria-labelledby="display-title">
    {#each options as option (option.value)}
      <label class={{ option: true, selected: selected === option.value, disabled }}>
        <input
          type="radio"
          name="display"
          value={option.value}
          checked={selected === option.value}
          {disabled}
          onchange={() => onChange(option.value)}
        />
        <span class="radio" aria-hidden="true"></span>
        <span class="opt-body">
          <span class="opt-title">{modeLabel($t, option.value, option.label)}</span>
          <span class="opt-desc">{modeDescription($t, option.value)}</span>
        </span>
      </label>
    {/each}
  </div>
</section>
