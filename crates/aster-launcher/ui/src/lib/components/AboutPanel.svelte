<script lang="ts">
  import { t } from '../i18n';
  import avatarZehnm from '../../assets/avatars/zehnm.png';
  import avatarShine911 from '../../assets/avatars/shine911.jpg';
  import avatarModhack from '../../assets/avatars/modhack.jpg';

  let {
    onRequestQuit,
    onOpenUrl,
  }: {
    onRequestQuit: () => void;
    onOpenUrl: (url: string) => void;
  } = $props();

  const REPOSITORY_URL = 'https://github.com/shine911/aoostar-rs';
  const ISSUES_URL = `${REPOSITORY_URL}/issues`;
  const RELEASES_URL = `${REPOSITORY_URL}/releases`;
  const LICENSE_MIT_URL = `${REPOSITORY_URL}/blob/main/LICENSE-MIT`;
  const LICENSE_APACHE_URL = `${REPOSITORY_URL}/blob/main/LICENSE-APACHE`;

  const PEOPLE = [
    {
      id: 'zehnm',
      name: 'Markus Zehnder (zehnm)',
      handle: 'github.com/zehnm/aoostar-rs',
      url: 'https://github.com/zehnm/aoostar-rs',
      avatar: avatarZehnm,
      roleKey: 'about.roles.zehnm',
    },
    {
      id: 'shine911',
      name: 'Huỳnh Đình Quí (shine911)',
      handle: 'github.com/shine911',
      url: 'https://github.com/shine911',
      avatar: avatarShine911,
      roleKey: 'about.roles.shine911',
    },
    {
      id: 'modhack',
      name: 'Modhack',
      handle: 'github.com/modhack',
      url: 'https://github.com/modhack',
      avatar: avatarModhack,
      roleKey: 'about.roles.modhack',
    },
  ] as const;

  function handleLinkClick(event: MouseEvent, url: string) {
    event.preventDefault();
    onOpenUrl(url);
  }

  function handleLinkAuxClick(event: MouseEvent) {
    event.preventDefault();
  }
</script>

<div class="panel panel-about" id="panel-about" role="tabpanel" aria-labelledby="tab-about">
  <div class="about-row">
    <section class="card about-card" aria-labelledby="about-authors-title">
      <div class="card-head">
        <h2 id="about-authors-title" class="card-title">{$t('about.authorsTitle')}</h2>
      </div>

      <ul class="people">
        {#each PEOPLE as person (person.id)}
          <li class="person">
            <img class="avatar" src={person.avatar} alt="" width="32" height="32" />
            <div class="person-body">
              <div class="person-name">{person.name}</div>
              <div class="person-role">
                {$t(person.roleKey)} ·
                <a
                  class="inline-link"
                  href={person.url}
                  rel="noopener noreferrer"
                  onclick={(event) => handleLinkClick(event, person.url)}
                  onauxclick={handleLinkAuxClick}
                >
                  {person.handle}
                </a>
              </div>
            </div>
          </li>
        {/each}
      </ul>

      <div class="divider" aria-hidden="true"></div>
      <div class="kv">
        <span class="kv-label">{$t('about.thanksLabel')}</span>
        <span class="kv-value">{$t('about.thanks')}</span>
      </div>
    </section>

    <section class="card about-card" aria-labelledby="about-license-title">
      <div class="card-head">
        <h2 id="about-license-title" class="card-title">{$t('about.licenseTitle')}</h2>
      </div>

      <div class="kv">
        <span class="kv-label">{$t('about.licenseLabel')}</span>
        <span class="kv-value">
          {$t('about.licensePrefix')}<strong>MIT OR Apache-2.0</strong>{$t('about.licenseSuffix')}
        </span>
        <div class="link-pills">
          <a
            class="pill-link"
            href={LICENSE_MIT_URL}
            rel="noopener noreferrer"
            onclick={(event) => handleLinkClick(event, LICENSE_MIT_URL)}
            onauxclick={handleLinkAuxClick}
          >
            LICENSE-MIT
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M14 4h6v6" />
              <path d="M20 4 10 14" />
              <path d="M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5" />
            </svg>
          </a>
          <a
            class="pill-link"
            href={LICENSE_APACHE_URL}
            rel="noopener noreferrer"
            onclick={(event) => handleLinkClick(event, LICENSE_APACHE_URL)}
            onauxclick={handleLinkAuxClick}
          >
            LICENSE-APACHE
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M14 4h6v6" />
              <path d="M20 4 10 14" />
              <path d="M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5" />
            </svg>
          </a>
        </div>
      </div>

      <div class="kv">
        <span class="kv-label">{$t('about.sourceLabel')}</span>
        <span class="kv-value"><strong>github.com/shine911/aoostar-rs</strong></span>
        <div class="link-pills">
          <a
            class="pill-link"
            href={REPOSITORY_URL}
            rel="noopener noreferrer"
            onclick={(event) => handleLinkClick(event, REPOSITORY_URL)}
            onauxclick={handleLinkAuxClick}
          >
            {$t('about.repository')}
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M14 4h6v6" />
              <path d="M20 4 10 14" />
              <path d="M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5" />
            </svg>
          </a>
          <a
            class="pill-link"
            href={ISSUES_URL}
            rel="noopener noreferrer"
            onclick={(event) => handleLinkClick(event, ISSUES_URL)}
            onauxclick={handleLinkAuxClick}
          >
            {$t('about.issues')}
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M14 4h6v6" />
              <path d="M20 4 10 14" />
              <path d="M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5" />
            </svg>
          </a>
          <a
            class="pill-link"
            href={RELEASES_URL}
            rel="noopener noreferrer"
            onclick={(event) => handleLinkClick(event, RELEASES_URL)}
            onauxclick={handleLinkAuxClick}
          >
            {$t('about.releases')}
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M14 4h6v6" />
              <path d="M20 4 10 14" />
              <path d="M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5" />
            </svg>
          </a>
        </div>
      </div>

      <div class="kv">
        <span class="kv-label">{$t('about.builtWithLabel')}</span>
        <div class="tech-line">
          <span class="tech">Rust</span>
          <span class="tech">Tauri 2</span>
          <span class="tech">Svelte 5</span>
          <span class="tech">WebView2 / WebKitGTK</span>
        </div>
        <span class="kv-value tech-note">{$t('about.thirdParty')}</span>
      </div>
    </section>
  </div>

  <div class="about-footer">
    <span class="quit-note">{$t('about.quitNote')}</span>
    <button id="open-quit-dialog" type="button" class="btn danger" onclick={onRequestQuit}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M12 3v9" />
        <path d="M6.3 6.8a8 8 0 1 0 11.4 0" />
      </svg>
      {$t('about.quit')}
    </button>
  </div>
</div>
