<script lang="ts">
  import type { LinkId } from '../types';
  import { t } from '../i18n';
  import avatarZehnm from '../../assets/avatars/zehnm.png';
  import avatarShine911 from '../../assets/avatars/shine911.jpg';
  import avatarModhack from '../../assets/avatars/modhack.jpg';

  let {
    onRequestQuit,
    onOpenLink,
    onReplayOnboarding,
  }: {
    onRequestQuit: () => void;
    onOpenLink: (link: LinkId) => void;
    onReplayOnboarding: () => void;
  } = $props();

  // Display-only hrefs for the anchors; clicks send the fixed link ID to the
  // Rust `open_link` command (which maps IDs to hardcoded URLs).
  const LINK_HREFS: Record<LinkId, string> = {
    repo: 'https://github.com/shine911/aoostar-rs',
    issues: 'https://github.com/shine911/aoostar-rs/issues',
    releases: 'https://github.com/shine911/aoostar-rs/releases',
    license_mit: 'https://github.com/shine911/aoostar-rs/blob/main/LICENSE-MIT',
    license_apache: 'https://github.com/shine911/aoostar-rs/blob/main/LICENSE-APACHE',
    upstream: 'https://github.com/zehnm/aoostar-rs',
    profile_shine911: 'https://github.com/shine911',
    profile_zehnm: 'https://github.com/zehnm',
    profile_modhack: 'https://github.com/modhack',
    pawnio: 'https://pawnio.eu/',
  };

  const PEOPLE = [
    {
      id: 'zehnm',
      name: 'Markus Zehnder (zehnm)',
      handle: 'github.com/zehnm/aoostar-rs',
      link: 'upstream',
      avatar: avatarZehnm,
      roleKey: 'about.roles.zehnm',
    },
    {
      id: 'shine911',
      name: 'Huỳnh Đình Quí (shine911)',
      handle: 'github.com/shine911',
      link: 'profile_shine911',
      avatar: avatarShine911,
      roleKey: 'about.roles.shine911',
    },
    {
      id: 'modhack',
      name: 'Modhack',
      handle: 'github.com/modhack',
      link: 'profile_modhack',
      avatar: avatarModhack,
      roleKey: 'about.roles.modhack',
    },
  ] as const satisfies readonly {
    id: string;
    name: string;
    handle: string;
    link: LinkId;
    avatar: string;
    roleKey: string;
  }[];

  function handleLinkClick(event: MouseEvent, link: LinkId) {
    event.preventDefault();
    onOpenLink(link);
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
                  href={LINK_HREFS[person.link]}
                  rel="noopener noreferrer"
                  onclick={(event) => handleLinkClick(event, person.link)}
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
            href={LINK_HREFS.license_mit}
            rel="noopener noreferrer"
            onclick={(event) => handleLinkClick(event, 'license_mit')}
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
            href={LINK_HREFS.license_apache}
            rel="noopener noreferrer"
            onclick={(event) => handleLinkClick(event, 'license_apache')}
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
            href={LINK_HREFS.repo}
            rel="noopener noreferrer"
            onclick={(event) => handleLinkClick(event, 'repo')}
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
            href={LINK_HREFS.issues}
            rel="noopener noreferrer"
            onclick={(event) => handleLinkClick(event, 'issues')}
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
            href={LINK_HREFS.releases}
            rel="noopener noreferrer"
            onclick={(event) => handleLinkClick(event, 'releases')}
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
    <div class="about-actions">
      <button
        id="replay-onboarding"
        type="button"
        class="btn ghost"
        onclick={onReplayOnboarding}
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M3 12a9 9 0 1 0 3-6.7" />
          <path d="M3 4v5h5" />
        </svg>
        {$t('about.replay')}
      </button>
      <button id="open-quit-dialog" type="button" class="btn danger" onclick={onRequestQuit}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M12 3v9" />
          <path d="M6.3 6.8a8 8 0 1 0 11.4 0" />
        </svg>
        {$t('about.quit')}
      </button>
    </div>
  </div>
</div>
