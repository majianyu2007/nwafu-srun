<script lang="ts">
  import { onMount } from 'svelte';
  import { command, runtime, start } from './lib/runtime';
  import { formatBalance, locale, parseBalance, stateLabel, stateTone, t } from './lib/i18n';
  import Overview from './components/Overview.svelte';
  import Sessions from './components/Sessions.svelte';
  import Diagnostics from './components/Diagnostics.svelte';
  import Settings from './components/Settings.svelte';

  type Page = 'overview' | 'sessions' | 'diagnostics' | 'settings';
  let page = $state<Page>('overview');
  let mainEl = $state<HTMLElement>();
  let contentEl = $state<HTMLElement>();
  const pages: Page[] = ['overview', 'sessions', 'diagnostics', 'settings'];
  const titles = $derived({
    overview: $t('概览', 'Overview'),
    sessions: $t('设备', 'Devices'),
    diagnostics: $t('诊断', 'Diagnostics'),
    settings: $t('设置', 'Settings'),
  });

  const snapshot = $derived($runtime.snapshot);
  const theme = $derived(snapshot?.config.settings.theme ?? 'system');
  const feedback = $derived(
    $runtime.error && $runtime.error !== snapshot?.error ? null : snapshot?.error_feedback ?? null
  );
  const error = $derived($runtime.error ?? snapshot?.error ?? null);
  const currentState = $derived(snapshot?.state ?? 'stopped');
  const tone = $derived(stateTone(currentState));
  const isMacDesktop = $derived(
    !!snapshot?.desktop && /Mac/i.test(typeof navigator !== 'undefined' ? navigator.platform || navigator.userAgent : '')
  );
  const isLowBalanceCutoff = $derived(feedback?.code === 'LOW_BALANCE_DISCONNECTED');
  const isWarningCallout = $derived(!!feedback?.is_proxy_conflict || isLowBalanceCutoff);
  const rawBalance = $derived(
    currentState === 'online'
      ? snapshot?.info?.balance
      : isLowBalanceCutoff
        ? snapshot?.last_balance
        : null
  );
  const sidebarBalance = $derived(formatBalance(rawBalance, $locale));
  const sidebarBalanceNum = $derived(parseBalance(rawBalance));
  const sidebarLowBalance = $derived(
    sidebarBalanceNum !== null &&
      snapshot?.config.settings.low_balance !== null &&
      snapshot?.config.settings.low_balance !== undefined &&
      sidebarBalanceNum < snapshot.config.settings.low_balance
  );

  function navigate(next: Page) {
    page = next;
    window.history.replaceState(null, '', `#${next}`);
    mainEl?.scrollTo(0, 0);
    contentEl?.scrollTo(0, 0);
    window.scrollTo(0, 0);
  }

  $effect(() => {
    document.documentElement.dataset.theme = theme;
    document.documentElement.lang = snapshot?.config.settings.locale ?? 'zh-CN';
  });

  onMount(() => {
    const fromHash = () => {
      const value = window.location.hash.slice(1) as Page;
      if (pages.includes(value)) navigate(value);
    };
    fromHash();
    window.addEventListener('hashchange', fromHash);
    let disposed = false;
    let stop = () => {};
    void start().then(async (cleanup) => {
      if (disposed) {
        cleanup();
        return;
      }
      stop = cleanup;
      if ($runtime.snapshot) await command('window_ready');
    });
    return () => {
      disposed = true;
      stop();
      window.removeEventListener('hashchange', fromHash);
    };
  });
</script>

<div class="app-shell" class:is-mac={isMacDesktop}>
  <aside class="sidebar">
    <div class="sidebar-top">
      <div class="sidebar-drag" data-tauri-drag-region>
        <span class="wordmark" data-tauri-drag-region>NWAFU Srun</span>
      </div>
      <nav aria-label={$t('主导航', 'Main navigation')}>
        {#each pages as item}
          <button
            class:current={page === item}
            aria-current={page === item ? 'page' : undefined}
            onclick={() => navigate(item)}
          >
            <svg class="nav-icon" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              {#if item === 'overview'}
                <path d="M2.5 6.8a7.8 7.8 0 0 1 11 0" />
                <path d="M5 9.4a4.4 4.4 0 0 1 6 0" />
                <circle cx="8" cy="12.2" r="1" fill="currentColor" stroke="none" />
              {:else if item === 'sessions'}
                <rect x="2" y="3" width="12" height="8" rx="1.5" />
                <path d="M5.5 13.5h5M8 11v2.5" />
              {:else if item === 'diagnostics'}
                <path d="M2 8.5h2.4l1.6-4 2.8 7 1.7-3H14" />
              {:else}
                <path d="M3 4.5h10M3 8h10M3 11.5h10" />
                <circle cx="6" cy="4.5" r="1.3" fill="var(--sidebar)" />
                <circle cx="10.5" cy="8" r="1.3" fill="var(--sidebar)" />
                <circle cx="7" cy="11.5" r="1.3" fill="var(--sidebar)" />
              {/if}
            </svg>
            <span>{titles[item]}</span>
          </button>
        {/each}
      </nav>
    </div>

    <div class="sidebar-footer" aria-live="polite">
      <div class="sidebar-state-row">
        <div class="sidebar-state">
          <span class="dot {tone}" aria-hidden="true"></span>
          <span>{stateLabel(currentState, $locale)}</span>
        </div>
        {#if sidebarBalance}
          <span class="sidebar-balance" class:low={sidebarLowBalance}>{sidebarBalance}</span>
        {/if}
      </div>
      {#if snapshot?.info?.ip && currentState === 'online'}
        <div class="sidebar-sub mono">{snapshot.info.ip}</div>
      {:else if isLowBalanceCutoff}
        <div class="sidebar-sub">{$t('余额低于阈值已断开', 'Low balance cutoff')}</div>
      {:else if snapshot?.config.settings.keep_alive}
        <div class="sidebar-sub">{$t('自动保活已开启', 'Keep-alive on')}</div>
      {/if}
    </div>
  </aside>

  <main id="main-content" bind:this={mainEl}>
    <header class="topbar" data-tauri-drag-region={snapshot?.desktop ? '' : undefined}>
      <h1 data-tauri-drag-region={snapshot?.desktop ? '' : undefined}>{titles[page]}</h1>
    </header>

    <div class="content-body" bind:this={contentEl}>
      {#if error}
        <div class="callout" class:callout-warning={isWarningCallout} class:callout-danger={!isWarningCallout} role="alert">
          <div class="callout-body">
            <p class="callout-title">
              {feedback ? ($locale === 'en' ? feedback.hint_en : feedback.hint_zh) : error}
            </p>
            {#if feedback && feedback.message}
              <p class="callout-detail mono">{feedback.message}</p>
            {/if}
          </div>
          {#if feedback?.is_proxy_conflict && page !== 'diagnostics'}
            <button class="btn-sm" onclick={() => navigate('diagnostics')}>
              {$t('查看直连规则', 'Direct rules')}
            </button>
          {:else if isLowBalanceCutoff && page !== 'settings'}
            <button class="btn-sm" onclick={() => navigate('settings')}>
              {$t('调整阈值', 'Threshold')}
            </button>
          {/if}
        </div>
      {/if}

      {#if page === 'overview'}
        <Overview onsettings={() => navigate('settings')} ondiagnostics={() => navigate('diagnostics')} />
      {:else if page === 'sessions'}
        <Sessions />
      {:else if page === 'diagnostics'}
        <Diagnostics />
      {:else}
        <Settings />
      {/if}
    </div>
  </main>
</div>
