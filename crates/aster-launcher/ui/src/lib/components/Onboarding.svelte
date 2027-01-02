<script lang="ts">
  import { tick } from 'svelte';
  import type { LinkId, OnboardingStep, SetupStatusDto } from '../types';
  import { t } from '../i18n';
  import {
    canOfferHelperInstall,
    helperChip,
    helperInstallErrorKind,
    helperReady,
    helperReadyDescriptionKey,
    isHelperRunning,
    onboardingSteps,
    pawnioPresentation,
    stepBy,
  } from '../onboarding';

  let {
    isWindows,
    setupStatus,
    setupError,
    setupRefreshing,
    installingHelper,
    helperInstallError,
    completing,
    onInstallHelper,
    onRefreshSetup,
    onOpenLink,
    onComplete,
  }: {
    isWindows: boolean;
    setupStatus: SetupStatusDto | null;
    setupError: string | null;
    setupRefreshing: boolean;
    installingHelper: boolean;
    helperInstallError: string | null;
    completing: boolean;
    onInstallHelper: () => void;
    onRefreshSetup: (manual: boolean) => void;
    onOpenLink: (link: LinkId) => void;
    onComplete: () => void;
  } = $props();

  const steps = $derived(onboardingSteps(isWindows));
  const totalSteps = $derived(steps.length);
  let step = $state<OnboardingStep>('welcome');
  let stepRoot: HTMLElement | undefined = $state();

  const stepIndex = $derived(steps.indexOf(step));
  const currentStepNumber = $derived(stepIndex >= 0 ? stepIndex + 1 : 1);
  const stepLabelKey = $derived(`onboarding.steps.${step}`);
  const showTopSkip = $derived(step === 'setup' || step === 'tour');
  const topSkipKey = $derived(
    step === 'setup' ? 'onboarding.skip.setup' : 'onboarding.skip.onboarding',
  );

  const helperRunning = $derived(isHelperRunning(setupStatus));
  const chip = $derived(helperChip(setupStatus));
  const offerInstall = $derived(canOfferHelperInstall(setupStatus));
  const installable = $derived(Boolean(setupStatus?.installable));
  const pawnio = $derived(isWindows ? pawnioPresentation(setupStatus?.pawnio_state) : null);
  const readyHelper = $derived(helperReady(setupStatus));
  const readyHelperDescKey = $derived(helperReadyDescriptionKey(setupStatus));
  const installErrorKind = $derived(helperInstallErrorKind(helperInstallError));
  const busy = $derived(installingHelper || completing);
  const primaryDisabled = $derived(
    installingHelper || completing || (!helperRunning && !offerInstall),
  );

  function prefersReducedMotion(): boolean {
    return (
      typeof window !== 'undefined' &&
      typeof window.matchMedia === 'function' &&
      window.matchMedia('(prefers-reduced-motion: reduce)').matches
    );
  }

  function goTo(next: OnboardingStep) {
    if (next === step) return;
    step = next;
    if (next === 'setup' || next === 'ready') {
      onRefreshSetup(false);
    }
  }

  function next() {
    if (busy) return;
    const target = stepBy(steps, step, 1);
    if (target !== step) goTo(target);
  }

  function back() {
    if (busy) return;
    const target = stepBy(steps, step, -1);
    if (target !== step) goTo(target);
  }

  function advanceWelcome() {
    if (step !== 'welcome') return;
    const target = stepBy(steps, step, 1);
    if (target !== step) goTo(target);
  }

  function handleWindowKeydown(event: KeyboardEvent) {
    if (step !== 'welcome') return;
    event.preventDefault();
    advanceWelcome();
  }

  function handleWindowClick(event: MouseEvent) {
    if (step !== 'welcome') return;
    const target = event.target;
    // Ignore clicks that were dispatched from a control that navigated *to*
    // Welcome (their event bubbles here after `step` changes), or from the
    // Continue button (it stops propagation itself).
    if (!(target instanceof Element) || !target.closest('.welcome')) return;
    advanceWelcome();
  }

  function handleContinueClick(event: MouseEvent) {
    event.stopPropagation();
    advanceWelcome();
  }

  function handleTopSkip() {
    if (busy) return;
    onComplete();
  }

  // Welcome auto-advances after the shared splash animation (~1.4 s), or
  // promptly when the user prefers reduced motion. Timers are always cleaned
  // up when leaving the step or destroying the component.
  $effect(() => {
    if (step !== 'welcome') return;
    const delay = prefersReducedMotion() ? 550 : 1400;
    const timer = window.setTimeout(() => {
      if (step === 'welcome') advanceWelcome();
    }, delay);
    return () => window.clearTimeout(timer);
  });

  // Move focus to the new step's container for keyboard/screen-reader users
  // without trapping focus. Welcome stays unfocused so its hint stays subtle;
  // any key/click advances it and its Continue button is reachable via Tab.
  $effect(() => {
    const current = step;
    if (current === 'welcome') return;
    void tick().then(() => {
      if (step === current) stepRoot?.focus({ preventScroll: true });
    });
  });
</script>

<svelte:window onkeydown={handleWindowKeydown} onclick={handleWindowClick} />

<section class="onboarding" aria-label={$t('onboarding.regionLabel')}>
  {#if step === 'welcome'}
    <div class="welcome">
      <div class="w-glow" aria-hidden="true"></div>
      <div class="w-glow g2" aria-hidden="true"></div>
      <div class="w-logo" aria-hidden="true">
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <rect x="3" y="4" width="18" height="12" rx="2" />
          <path d="M8 20h8" />
          <path d="M12 16v4" />
        </svg>
      </div>
      <h1 class="w-title">{$t('onboarding.welcome.title')}</h1>
      <p class="w-tagline">{$t('onboarding.welcome.tagline')}</p>
      <div class="w-load" aria-hidden="true"><i></i><i></i><i></i></div>
      <button
        id="onboarding-welcome-continue"
        type="button"
        class="w-hint"
        onclick={handleContinueClick}
      >
        {$t('onboarding.welcome.hint')}
      </button>
    </div>
  {:else}
    <div class="ob-top">
      <span class="ob-step" aria-live="polite">
        {$t('onboarding.stepOf', {
          step: currentStepNumber,
          total: totalSteps,
          label: $t(stepLabelKey),
        })}
      </span>
      {#if showTopSkip}
        <button
          id="onboarding-skip"
          type="button"
          class="ob-skip"
          onclick={handleTopSkip}
          disabled={busy}
        >
          {$t(topSkipKey)}
        </button>
      {/if}
    </div>

    {#key step}
      <div
        class="ob-body step-enter"
        tabindex="-1"
        bind:this={stepRoot}
        aria-labelledby="onboarding-title"
      >
        {#if step === 'setup'}
          <h2 id="onboarding-title" class="ob-title">{$t('onboarding.setup.title')}</h2>
          <p class="ob-sub">{$t('onboarding.setup.subtitle')}</p>

          <div class="setup-cards">
            <section class="card setup-card" aria-labelledby="onboarding-ready-title">
              <div class="setup-card-head">
                <h3 id="onboarding-ready-title" class="setup-card-title">
                  {$t('onboarding.setup.readyTitle')}
                </h3>
                <span class="setup-card-note">{$t('onboarding.setup.readyNote')}</span>
              </div>
              <div class="row-item">
                <span class="row-icon accent" aria-hidden="true">
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                    <rect x="3" y="4" width="18" height="12" rx="2" />
                    <path d="M8 20h8" />
                    <path d="M12 16v4" />
                  </svg>
                </span>
                <div class="row-body">
                  <div class="row-title">{$t('onboarding.setup.lcdTitle')}</div>
                  <div class="row-desc">{$t('onboarding.setup.lcdDesc')}</div>
                </div>
                <span class="tag ok"><span class="dot" aria-hidden="true"></span>{$t('onboarding.setup.readyTag')}</span>
              </div>
              <div class="row-item">
                <span class="row-icon" aria-hidden="true">
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                    <path d="M4 19V5" />
                    <path d="M4 19h16" />
                    <path d="m7 15 3-4 3 2 4-6" />
                  </svg>
                </span>
                <div class="row-body">
                  <div class="row-title">{$t('onboarding.setup.sensorsTitle')}</div>
                  <div class="row-desc">{$t('onboarding.setup.sensorsDesc')}</div>
                </div>
                <span class="tag ok"><span class="dot" aria-hidden="true"></span>{$t('onboarding.setup.readyTag')}</span>
              </div>
            </section>

            <section class="card helper-card" aria-labelledby="onboarding-helper-title">
              <div class="setup-card-head">
                <h3 id="onboarding-helper-title" class="setup-card-title">
                  {$t('onboarding.setup.helperTitle')}
                </h3>
                <div class="helper-head-right">
                  <span class="tag {chip.tone}" role="status" title={setupStatus?.reasons.join('; ') || undefined}>
                    <span class="dot" aria-hidden="true"></span>{$t(chip.labelKey)}
                  </span>
                  <button
                    id="onboarding-refresh-setup"
                    type="button"
                    class="btn small ghost"
                    onclick={() => onRefreshSetup(true)}
                    disabled={setupRefreshing || installingHelper}
                  >
                    {#if setupRefreshing}
                      <span class="spinner small" aria-hidden="true"></span>
                    {/if}
                    {setupRefreshing ? $t('onboarding.setup.checking') : $t('onboarding.setup.recheck')}
                  </button>
                </div>
              </div>
              <div class="row-item helper-row">
                <span class="row-icon accent" aria-hidden="true">
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                    <path d="M12 3v3" />
                    <path d="M12 18v3" />
                    <path d="M3 12h3" />
                    <path d="M18 12h3" />
                    <circle cx="12" cy="12" r="4" />
                  </svg>
                </span>
                <div class="row-body">
                  <div class="row-title">{$t('onboarding.setup.helperRowTitle')}</div>
                  <div class="row-desc">{$t('onboarding.setup.helperRowDesc')}</div>
                </div>
              </div>
              <p class="helper-desc">{$t('onboarding.setup.helperDesc')}</p>
              <div class="helper-points">
                <span class="tag neutral">{$t('onboarding.setup.featureTemps')}</span>
                <span class="tag neutral">{$t('onboarding.setup.featureSleep')}</span>
              </div>

              {#if helperRunning}
                <p class="helper-success" role="status">{$t('onboarding.setup.installedSuccess')}</p>
              {/if}
              {#if installErrorKind}
                <p class="inline-error onboarding-error" role="alert">
                  {#if installErrorKind === 'cancelled'}
                    {$t('helper.errors.cancelled')}
                  {:else}
                    {$t('helper.errors.failed', { error: helperInstallError ?? '' })}
                  {/if}
                </p>
              {/if}
              {#if setupError}
                <p class="inline-error onboarding-error" role="alert">
                  {$t('onboarding.setup.statusError', { error: setupError })}
                </p>
              {/if}
              {#if setupStatus && !installable && !helperRunning && setupStatus.helper_state !== 'unsupported'}
                <p class="helper-guidance">{$t('onboarding.setup.notInstallable')}</p>
              {/if}
              {#if !setupStatus && !setupError}
                <p class="helper-guidance">{$t('onboarding.setup.notConnected')}</p>
              {/if}

              <div class="helper-actions">
                <span class="uac-note">
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="M12 3 4.5 6v5.5c0 4.5 3.1 7.9 7.5 9.5 4.4-1.6 7.5-5 7.5-9.5V6z" />
                    <path d="m9 12 2 2 4-4" />
                  </svg>
                  {$t('onboarding.setup.uacNote')}
                </span>
              </div>
            </section>
          </div>

          {#if pawnio}
            <div class="pawnio {pawnio.tone}" role="note">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M12 3 2.5 20h19z" />
                <path d="M12 9v5" />
                <circle cx="12" cy="17" r=".7" fill="currentColor" />
              </svg>
              <span class="grow">
                {#if setupStatus?.pawnio_state === 'not_detected'}
                  <strong>{$t('onboarding.pawnio.notDetectedTitle')}</strong> {$t('onboarding.pawnio.notDetected')}
                {:else if setupStatus?.pawnio_state === 'detected'}
                  {$t('onboarding.pawnio.detected')}
                {:else}
                  {$t('onboarding.pawnio.unknown')}
                {/if}
              </span>
              {#if pawnio.showLink}
                <button type="button" class="pawnio-link" onclick={() => onOpenLink('pawnio')}>
                  {$t('onboarding.pawnio.download')} ↗
                </button>
              {/if}
            </div>
          {/if}
        {:else if step === 'tour'}
          <h2 id="onboarding-title" class="ob-title">{$t('onboarding.tour.title')}</h2>
          <p class="ob-sub">{$t('onboarding.tour.subtitle')}</p>
          <div class="tour-grid">
            <article class="card tour-card">
              <span class="tour-icon" aria-hidden="true">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                  <rect x="3" y="4" width="18" height="12" rx="2" />
                  <path d="M8 20h8" />
                  <path d="M12 16v4" />
                </svg>
              </span>
              <h3>{$t('onboarding.tour.trayTitle')}</h3>
              <p>{$t('onboarding.tour.trayDesc')}</p>
            </article>
            <article class="card tour-card">
              <span class="tour-icon" aria-hidden="true">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                  <rect x="3" y="3" width="7" height="7" rx="1.5" />
                  <rect x="14" y="3" width="7" height="7" rx="1.5" />
                  <rect x="3" y="14" width="7" height="7" rx="1.5" />
                  <rect x="14" y="14" width="7" height="7" rx="1.5" />
                </svg>
              </span>
              <h3>{$t('onboarding.tour.homeTitle')}</h3>
              <p>{$t('onboarding.tour.homeDesc')}</p>
            </article>
            <article class="card tour-card">
              <span class="tour-icon" aria-hidden="true">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                  <rect x="3" y="4" width="18" height="16" rx="3" />
                  <path d="m7 9 3 3-3 3" />
                  <path d="M12 15h5" />
                </svg>
              </span>
              <h3>{$t(isWindows ? 'onboarding.tour.logsTitle' : 'onboarding.tour.logsTitleNoHelper')}</h3>
              <p>{$t(isWindows ? 'onboarding.tour.logsDesc' : 'onboarding.tour.logsDescNoHelper')}</p>
            </article>
          </div>
          <div class="tour-note" role="note">
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <circle cx="12" cy="12" r="9" />
              <path d="M12 11v5" />
              <circle cx="12" cy="8" r=".7" fill="currentColor" />
            </svg>
            <span>{$t(isWindows ? 'onboarding.tour.note' : 'onboarding.tour.noteNoHelper')}</span>
          </div>
        {:else if step === 'ready'}
          <div class="ready-wrap">
            <div class="ready-check" aria-hidden="true">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round">
                <path d="m5 12.5 4.5 4.5L19 7.5" />
              </svg>
            </div>
            <h2 id="onboarding-title" class="ready-title">{$t('onboarding.ready.title')}</h2>
            <p class="ready-sub">{$t('onboarding.ready.subtitle')}</p>
            <div class="card ready-list">
              <div class="row-item">
                <span class="row-icon accent" aria-hidden="true">
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                    <rect x="3" y="4" width="18" height="12" rx="2" />
                    <path d="M8 20h8" />
                    <path d="M12 16v4" />
                  </svg>
                </span>
                <div class="row-body">
                  <div class="row-title">{$t('onboarding.ready.lcdTitle')}</div>
                  <div class="row-desc">{$t('onboarding.ready.lcdDesc')}</div>
                </div>
                <span class="tag ok"><span class="dot" aria-hidden="true"></span>{$t('onboarding.ready.active')}</span>
              </div>
              <div class="row-item">
                <span class="row-icon" aria-hidden="true">
                  <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                    <path d="M4 19V5" />
                    <path d="M4 19h16" />
                    <path d="m7 15 3-4 3 2 4-6" />
                  </svg>
                </span>
                <div class="row-body">
                  <div class="row-title">{$t('onboarding.ready.sensorsTitle')}</div>
                  <div class="row-desc">{$t('onboarding.ready.sensorsDesc')}</div>
                </div>
                <span class="tag ok"><span class="dot" aria-hidden="true"></span>{$t('onboarding.ready.active')}</span>
              </div>
              {#if isWindows}
                <div class="row-item">
                  <span class="row-icon accent" aria-hidden="true">
                    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                      <path d="M12 3v3" />
                      <path d="M12 18v3" />
                      <path d="M3 12h3" />
                      <path d="M18 12h3" />
                      <circle cx="12" cy="12" r="4" />
                    </svg>
                  </span>
                  <div class="row-body">
                    <div class="row-title">{$t('onboarding.ready.helperTitle')}</div>
                    <div class="row-desc">{$t(readyHelperDescKey)}</div>
                  </div>
                  <span class="tag {readyHelper.tone}" role="status">
                    <span class="dot" aria-hidden="true"></span>{$t(readyHelper.labelKey)}
                  </span>
                </div>
              {/if}
            </div>
            {#if isWindows && pawnio}
              <div class="ready-pawnio {pawnio.tone}" role="note">
                <span class="dot" aria-hidden="true"></span>
                <span>
                  {$t(
                    setupStatus?.pawnio_state === 'not_detected'
                      ? 'onboarding.ready.pawnioNotDetected'
                      : setupStatus?.pawnio_state === 'detected'
                        ? 'onboarding.ready.pawnioDetected'
                        : 'onboarding.ready.pawnioUnknown',
                  )}
                </span>
                {#if pawnio.showLink}
                  <button type="button" class="pawnio-link" onclick={() => onOpenLink('pawnio')}>
                    {$t('onboarding.pawnio.download')} ↗
                  </button>
                {/if}
              </div>
            {:else if !isWindows}
              <p class="ready-note">{$t('onboarding.ready.noHelperNote')}</p>
            {/if}
          </div>
        {/if}
      </div>
    {/key}

    <footer class="ob-footer">
      {#if step === 'setup'}
        <button id="onboarding-back" type="button" class="btn ghost" onclick={back} disabled={busy}>
          {$t('onboarding.setup.back')}
        </button>
        <div class="footer-right">
          <button
            id="onboarding-skip-for-now"
            type="button"
            class="btn"
            onclick={next}
            disabled={busy}
          >
            {$t('onboarding.setup.skipForNow')}
          </button>
          {#if helperRunning}
            <button
              id="onboarding-setup-continue"
              type="button"
              class="btn primary"
              onclick={next}
              disabled={completing}
            >
              {$t('onboarding.setup.continue')}
            </button>
          {:else}
            <button
              id="onboarding-install-helper"
              type="button"
              class="btn primary"
              onclick={onInstallHelper}
              disabled={primaryDisabled}
              aria-busy={installingHelper}
            >
              {#if installingHelper}
                <span class="spinner small" aria-hidden="true"></span>
              {/if}
              {installingHelper
                ? $t('onboarding.setup.installing')
                : $t('onboarding.setup.install')}
            </button>
          {/if}
        </div>
      {:else if step === 'tour'}
        <button id="onboarding-back" type="button" class="btn ghost" onclick={back} disabled={busy}>
          {$t('onboarding.tour.back')}
        </button>
        <div class="footer-right">
          <span class="footer-step">
            {$t('onboarding.stepShort', { step: currentStepNumber, total: totalSteps })}
          </span>
          <span class="step-dots" aria-hidden="true">
            {#each steps as item, index (item)}
              <i class={index === stepIndex ? 'on' : ''}></i>
            {/each}
          </span>
          <button
            id="onboarding-skip-tour"
            type="button"
            class="btn"
            onclick={next}
            disabled={busy}
          >
            {$t('onboarding.tour.skipTour')}
          </button>
          <button
            id="onboarding-next"
            type="button"
            class="btn primary"
            onclick={next}
            disabled={busy}
          >
            {$t('onboarding.tour.next')}
          </button>
        </div>
      {:else if step === 'ready'}
        <div class="ready-footer-left">
          <button id="onboarding-back" type="button" class="btn ghost" onclick={back} disabled={completing}>
            {$t('onboarding.ready.back')}
          </button>
          <span class="footer-hint">
            {$t(isWindows ? 'onboarding.ready.footerWindows' : 'onboarding.ready.footerOther')}
          </span>
        </div>
        <button
          id="onboarding-open-app"
          type="button"
          class="btn primary"
          onclick={onComplete}
          disabled={completing}
          aria-busy={completing}
        >
          {#if completing}
            <span class="spinner small" aria-hidden="true"></span>
          {/if}
          {$t('onboarding.ready.open')}
        </button>
      {/if}
    </footer>
  {/if}
</section>

<style>
  .onboarding {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background: var(--bg);
    color: var(--text);
  }

  /* Welcome splash (shared by every platform) */
  .welcome {
    flex: 1 1 auto;
    min-height: 0;
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    text-align: center;
    overflow: hidden;
    background: radial-gradient(560px 340px at 50% 42%, var(--accent-soft), transparent 70%);
  }

  .w-glow {
    position: absolute;
    width: 360px;
    height: 360px;
    top: 50%;
    left: 50%;
    border-radius: 50%;
    border: 1px solid var(--accent-border-soft);
    transform: translate(-50%, -58%);
    pointer-events: none;
    animation: ob-ripple 2.8s ease-out infinite;
  }

  .w-glow.g2 {
    animation-delay: 1.4s;
  }

  @keyframes ob-ripple {
    0% {
      transform: translate(-50%, -58%) scale(0.62);
      opacity: 0.65;
    }
    100% {
      transform: translate(-50%, -58%) scale(1.22);
      opacity: 0;
    }
  }

  .w-logo {
    position: relative;
    width: 86px;
    height: 86px;
    border-radius: 24px;
    display: flex;
    align-items: center;
    justify-content: center;
    color: #fff;
    background: linear-gradient(145deg, #6ea5ff, #3b7cf6);
    box-shadow: 0 16px 40px rgba(59, 124, 246, 0.35);
    animation: ob-logopop 0.7s cubic-bezier(0.2, 0.8, 0.2, 1) both;
  }

  .w-logo svg {
    width: 46px;
    height: 46px;
  }

  @keyframes ob-logopop {
    from {
      transform: scale(0.72);
      opacity: 0;
    }
    to {
      transform: scale(1);
      opacity: 1;
    }
  }

  .w-title {
    position: relative;
    margin: 22px 0 4px;
    font-size: 28px;
    font-weight: 650;
    letter-spacing: -0.4px;
    color: var(--text);
    animation: ob-fadeup 0.7s 0.15s both;
  }

  .w-tagline {
    position: relative;
    margin: 0;
    font-size: 13px;
    color: var(--muted);
    animation: ob-fadeup 0.7s 0.25s both;
  }

  @keyframes ob-fadeup {
    from {
      transform: translateY(8px);
      opacity: 0;
    }
    to {
      transform: translateY(0);
      opacity: 1;
    }
  }

  .w-load {
    position: relative;
    margin-top: 26px;
    display: flex;
    gap: 5px;
    animation: ob-fadeup 0.7s 0.35s both;
  }

  .w-load i {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--accent);
    opacity: 0.35;
    animation: ob-blink 1.2s infinite;
  }

  .w-load i:nth-child(2) {
    animation-delay: 0.18s;
  }

  .w-load i:nth-child(3) {
    animation-delay: 0.36s;
  }

  @keyframes ob-blink {
    0%,
    100% {
      opacity: 0.25;
    }
    50% {
      opacity: 1;
    }
  }

  .w-hint {
    position: absolute;
    bottom: 26px;
    padding: 4px 10px;
    border: 1px solid transparent;
    border-radius: 7px;
    background: transparent;
    color: var(--faint);
    font-size: 11px;
    cursor: pointer;
  }

  .w-hint:hover {
    color: var(--muted);
    border-color: var(--border-soft);
  }

  /* Step chrome */
  .ob-top {
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 14px 24px 0;
    min-height: 28px;
  }

  .ob-step {
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--faint);
  }

  .ob-skip {
    padding: 3px 8px;
    border: 1px solid transparent;
    border-radius: 6px;
    background: transparent;
    color: var(--muted);
    font-size: 11.5px;
    cursor: pointer;
  }

  .ob-skip:hover:not(:disabled) {
    color: var(--text-soft);
    border-color: var(--border);
    background: var(--surface);
  }

  .ob-skip:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .ob-body {
    flex: 1 1 auto;
    min-height: 0;
    padding: 8px 44px 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .ob-body:focus {
    outline: none;
  }

  .step-enter {
    animation: ob-step-in 180ms ease-out;
  }

  @keyframes ob-step-in {
    from {
      opacity: 0;
      transform: translateY(6px);
    }
    to {
      opacity: 1;
      transform: translateY(0);
    }
  }

  .ob-title {
    margin: 0 0 4px;
    font-size: 22px;
    font-weight: 650;
    letter-spacing: -0.2px;
    color: var(--text);
  }

  .ob-sub {
    margin: 0 0 14px;
    max-width: 700px;
    font-size: 12.5px;
    line-height: 1.45;
    color: var(--muted);
  }

  .ob-footer {
    flex: 0 0 62px;
    padding: 0 24px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    border-top: 1px solid var(--border);
    background: var(--bg);
  }

  .footer-right {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }

  .footer-step {
    font-size: 11.5px;
    color: var(--muted);
    white-space: nowrap;
  }

  .footer-hint {
    font-size: 11px;
    line-height: 1.35;
    color: var(--muted);
    min-width: 0;
  }

  .step-dots {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }

  .step-dots i {
    display: block;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--border);
  }

  .step-dots i.on {
    width: 18px;
    border-radius: 999px;
    background: var(--accent);
  }

  /* Setup */
  .setup-cards {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .setup-card,
  .helper-card {
    flex: 0 0 auto;
    overflow: hidden;
  }

  .helper-card {
    border-color: var(--accent-border-soft);
  }

  .setup-card-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 9px 13px 8px;
  }

  .setup-card-title {
    margin: 0;
    font-size: 11.5px;
    font-weight: 700;
    letter-spacing: 0.07em;
    text-transform: uppercase;
    color: var(--text-soft);
  }

  .setup-card-note {
    font-size: 11px;
    color: var(--muted);
  }

  .helper-head-right {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .row-item {
    display: flex;
    align-items: center;
    gap: 11px;
    padding: 8px 13px;
  }

  .row-item + .row-item {
    border-top: 1px solid var(--border-soft);
  }

  .helper-row {
    padding-top: 0;
  }

  .row-icon {
    width: 30px;
    height: 30px;
    flex: 0 0 auto;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--border-soft);
    border-radius: 8px;
    background: var(--surface-2);
    color: var(--muted);
  }

  .row-icon.accent {
    color: var(--accent);
    background: var(--accent-soft);
    border-color: var(--accent-border-soft);
  }

  .row-icon svg {
    width: 17px;
    height: 17px;
  }

  .row-body {
    flex: 1 1 auto;
    min-width: 0;
  }

  .row-title {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--text);
  }

  .row-desc {
    margin-top: 1px;
    font-size: 11px;
    color: var(--muted);
  }

  .helper-desc {
    margin: 0;
    padding: 0 13px 9px 54px;
    font-size: 11.5px;
    line-height: 1.45;
    color: var(--muted);
  }

  .helper-points {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 0 13px 9px 54px;
  }

  .helper-success {
    margin: 0 13px 8px;
    padding: 6px 9px;
    border-radius: 8px;
    background: var(--success-bg);
    color: var(--success);
    font-size: 11.5px;
  }

  .helper-guidance {
    margin: 0 13px 8px;
    padding: 6px 9px;
    border-radius: 8px;
    background: var(--surface-2);
    color: var(--text-soft);
    font-size: 11.5px;
    line-height: 1.4;
  }

  .onboarding-error {
    margin: 0 13px 8px;
    padding: 7px 9px;
  }

  .helper-actions {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 8px 13px;
    border-top: 1px solid var(--border-soft);
    background: var(--surface-2);
  }

  .uac-note {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 10.5px;
    color: var(--muted);
  }

  .uac-note svg {
    width: 13px;
    height: 13px;
    flex: 0 0 auto;
    color: var(--amber);
  }

  .pawnio {
    display: flex;
    align-items: center;
    gap: 9px;
    margin-top: 10px;
    padding: 8px 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
    font-size: 11.5px;
    line-height: 1.35;
    color: var(--text-soft);
  }

  .pawnio.warn {
    background: var(--amber-bg);
    border-color: var(--amber-border);
    color: var(--amber);
  }

  .pawnio.ok {
    background: var(--success-bg);
    border-color: var(--success-border);
    color: var(--success);
  }

  .pawnio > svg {
    width: 15px;
    height: 15px;
    flex: 0 0 auto;
  }

  .pawnio .grow {
    flex: 1 1 auto;
    min-width: 0;
  }

  .pawnio-link {
    flex: 0 0 auto;
    padding: 2px 4px;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: inherit;
    font-size: 11.5px;
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 2px;
    cursor: pointer;
  }

  .pawnio-link:hover {
    opacity: 0.85;
  }

  /* Tour */
  .tour-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 11px;
  }

  .tour-card {
    display: flex;
    flex-direction: column;
    gap: 7px;
    padding: 14px 14px 15px;
  }

  .tour-icon {
    width: 34px;
    height: 34px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--accent-border-soft);
    border-radius: 10px;
    background: var(--accent-soft);
    color: var(--accent);
  }

  .tour-icon svg {
    width: 18px;
    height: 18px;
  }

  .tour-card h3 {
    margin: 2px 0 0;
    font-size: 13px;
    font-weight: 650;
    color: var(--text);
  }

  .tour-card p {
    margin: 0;
    font-size: 11.5px;
    line-height: 1.5;
    color: var(--muted);
  }

  .tour-card strong {
    color: var(--text-soft);
    font-weight: 600;
  }

  .tour-note {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 11px;
    padding: 9px 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
    font-size: 11.5px;
    line-height: 1.4;
    color: var(--muted);
  }

  .tour-note svg {
    width: 15px;
    height: 15px;
    flex: 0 0 auto;
    color: var(--accent);
  }

  .tour-note strong {
    color: var(--text-soft);
    font-weight: 600;
  }

  /* Ready */
  .ready-wrap {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    padding: 0 100px;
    text-align: center;
    overflow: hidden;
  }

  .ready-check {
    width: 62px;
    height: 62px;
    flex: 0 0 auto;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 1px solid var(--success-border);
    border-radius: 50%;
    background: var(--success-bg);
    color: var(--success);
  }

  .ready-check svg {
    width: 30px;
    height: 30px;
  }

  .ready-title {
    margin: 14px 0 5px;
    font-size: 23px;
    font-weight: 650;
    color: var(--text);
  }

  .ready-sub {
    margin: 0 0 15px;
    font-size: 12.5px;
    color: var(--muted);
  }

  .ready-list {
    width: 100%;
    max-width: 520px;
    text-align: left;
    overflow: hidden;
  }

  .ready-list .row-item {
    padding: 8px 12px;
  }

  .ready-pawnio {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    margin-top: 10px;
    max-width: 520px;
    font-size: 11px;
    color: var(--muted);
  }

  .ready-pawnio .dot {
    width: 6px;
    height: 6px;
    flex: 0 0 auto;
    border-radius: 50%;
    background: currentColor;
  }

  .ready-pawnio.warn {
    color: var(--amber);
  }

  .ready-pawnio.ok {
    color: var(--success);
  }

  .ready-pawnio .pawnio-link {
    padding: 0 2px;
  }

  .ready-note {
    margin: 10px 0 0;
    font-size: 11px;
    color: var(--muted);
  }

  .ready-footer-left {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
  }

  @media (prefers-reduced-motion: reduce) {
    .w-glow,
    .w-logo,
    .w-title,
    .w-tagline,
    .w-load,
    .w-load i,
    .step-enter {
      animation: none !important;
    }

    .w-glow {
      opacity: 0.35;
    }
  }
</style>
