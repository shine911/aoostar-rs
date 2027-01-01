<script lang="ts">
  import type { ThemeOption } from '../types';
  import { t } from '../i18n';
  import { themeOptionLabel } from '../labels';
  import theme0 from '../../assets/themes/theme_0.jpg';
  import theme1 from '../../assets/themes/theme_1.jpg';
  import theme2 from '../../assets/themes/theme_2.jpg';
  import theme3 from '../../assets/themes/theme_3.jpg';

  let {
    options,
    selected,
    disabled,
    onChange,
  }: {
    options: ThemeOption[];
    selected: number;
    disabled: boolean;
    onChange: (index: number) => void;
  } = $props();

  const thumbnails: Record<number, string> = {
    0: theme0,
    1: theme1,
    2: theme2,
    3: theme3,
  };

  function thumbnailFor(index: number): string {
    return thumbnails[index] ?? theme0;
  }
</script>

<section class="card themes-card" aria-labelledby="themes-title">
  <div class="section-head">
    <h2 id="themes-title" class="section-title">{$t('themes.sectionTitle')}</h2>
    <p class="section-note muted">{$t('themes.previewNote')}</p>
  </div>

  <div class="theme-grid" role="radiogroup" aria-labelledby="themes-title">
    {#each options as option (option.index)}
      <label
        class={{ 'theme-card': true, selected: selected === option.index, disabled }}
      >
        <input
          type="radio"
          name="theme"
          value={option.index}
          checked={selected === option.index}
          {disabled}
          onchange={() => onChange(option.index)}
        />
        <span class="theme-thumb">
          <img
            src={thumbnailFor(option.index)}
            alt={$t('themes.thumbnailAlt', { name: themeOptionLabel($t, option) })}
          />
        </span>
        <span class="theme-meta">
          <span class="theme-name">{themeOptionLabel($t, option)}</span>
          <span class="radio-mark" aria-hidden="true"></span>
        </span>
      </label>
    {/each}
  </div>
</section>
