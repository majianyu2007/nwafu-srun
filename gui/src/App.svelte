<script lang="ts">
  import { onMount } from 'svelte';
  import { isTauri } from '@tauri-apps/api/core';
  import { listen } from '@tauri-apps/api/event';
  import { command, runtime, start } from './lib/runtime';
  import { formatBalance, locale, parseBalance, stateLabel, stateTone, t } from './lib/i18n';
  import { detectPlatform, isMobilePlatform, shouldShowBalance, type SettingsTab } from './lib/platform';
  import appIcon from './assets/app-icon.png';
  import Icon, { type IconName } from './components/Icon.svelte';
  import Overview from './components/Overview.svelte';
  import Sessions from './components/Sessions.svelte';
  import Diagnostics from './components/Diagnostics.svelte';
  import Settings from './components/Settings.svelte';

  type Page = 'overview' | 'sessions' | 'diagnostics' | 'settings';
  let page = $state<Page>('overview');
  let settingsTab = $state<SettingsTab>('accounts');
  let mainEl = $state<HTMLElement>();
  let contentEl = $state<HTMLElement>();

  const pages: Page[] = ['overview', 'sessions', 'diagnostics', 'settings'];
  const navIcons: Record<Page, IconName> = {
    overview: 'wifi',
    sessions: 'devices',
    diagnostics: 'activity',
    settings: 'settings',
  };

  const titles = $derived({
    overview: $t('概览', 'Overview'),
    sessions: $t('自服务', 'Self-Service'),
    diagnostics: $t('诊断', 'Diagnostics'),
    settings: $t('设置', 'Settings'),
  });

  const snapshot = $derived($runtime.snapshot);
  const platform = $derived(detectPlatform(snapshot?.desktop));
  const mobile = $derived(isMobilePlatform(platform));
  const theme = $derived(snapshot?.config.settings.theme ?? 'system');
  const feedback = $derived(
    $runtime.error && $runtime.error !== snapshot?.error ? null : snapshot?.error_feedback ?? null
  );
  const error = $derived($runtime.error ?? snapshot?.error ?? null);
  const currentState = $derived(snapshot?.state ?? 'stopped');
  const isLowBalanceCutoff = $derived(feedback?.code === 'LOW_BALANCE_DISCONNECTED');
  const isWarningCallout = $derived(!!feedback?.is_proxy_conflict || isLowBalanceCutoff);
  const tone = $derived(isLowBalanceCutoff ? 'warning' : stateTone(currentState));
  const isPulsing = $derived(currentState === 'probing' || currentState === 'reconnecting');

  const activeAccount = $derived(
    snapshot?.config.accounts.find((item) => item.id === snapshot?.config.active_id) ?? null
  );
  const effectiveUsername = $derived(snapshot?.info?.username || activeAccount?.username || '');
  const rawBalance = $derived(
    currentState === 'online'
      ? snapshot?.info?.balance
      : isLowBalanceCutoff
        ? snapshot?.last_balance
        : null
  );
  const showBalance = $derived(
    shouldShowBalance({
      mode: snapshot?.config.settings.balance_display,
      balance: rawBalance,
      threshold: snapshot?.config.settings.low_balance,
      username: effectiveUsername,
      lowBalanceCutoff: isLowBalanceCutoff,
    })
  );
  const sidebarBalance = $derived(showBalance ? formatBalance(rawBalance, $locale) : null);
  const sidebarBalanceNum = $derived(parseBalance(rawBalance));
  const sidebarLowBalance = $derived(
    showBalance &&
      sidebarBalanceNum !== null &&
      snapshot?.config.settings.low_balance !== null &&
      snapshot?.config.settings.low_balance !== undefined &&
      sidebarBalanceNum < snapshot.config.settings.low_balance
  );

  function navigate(next: Page, tab?: SettingsTab) {
    page = next;
    if (tab) settingsTab = tab;
    window.history.replaceState(null, '', `#${next}`);
    mainEl?.scrollTo(0, 0);
    contentEl?.scrollTo(0, 0);
    window.scrollTo(0, 0);
  }

  function openSettings(tab?: SettingsTab) {
    navigate('settings', tab);
  }

  $effect(() => {
    document.documentElement.dataset.platform = platform;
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
    let stopNavigate = () => {};
    if (isTauri()) {
      void listen<string>('srun:navigate', (event) => {
        const target = event.payload as Page;
        if (pages.includes(target)) navigate(target);
      })
        .then((unlisten) => {
          if (disposed) {
            unlisten();
            return;
          }
          stopNavigate = unlisten;
        })
        .catch(() => {});
    }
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
      stopNavigate();
      window.removeEventListener('hashchange', fromHash);
    };
  });
</script>

<div class="app-shell" data-platform={platform}>
  <aside class="sidebar">
    <div class="sidebar-top">
      {#if !mobile}
        <div class="sidebar-drag" data-tauri-drag-region>
          <div class="sidebar-brand" data-tauri-drag-region>
            <span class="brand-emblem" aria-hidden="true" data-tauri-drag-region>
              <img class="brand-emblem-img" src={appIcon} alt="" width="24" height="24" draggable="false" data-tauri-drag-region />
            </span>
            <span class="brand-text" data-tauri-drag-region>
              <span class="wordmark" data-tauri-drag-region>NWAFU Srun</span>
              <span class="brand-sub" data-tauri-drag-region>{$t('西北农林科技大学', 'Northwest A&F Univ.')}</span>
            </span>
          </div>
        </div>
      {/if}
      <nav class="sidebar-nav" aria-label={$t('主导航', 'Main navigation')}>
        {#each pages as item}
          <button
            type="button"
            class="nav-item"
            class:current={page === item}
            aria-current={page === item ? 'page' : undefined}
            onclick={() => navigate(item)}
          >
            <span class="nav-indicator" aria-hidden="true">
              <Icon name={navIcons[item]} size={mobile ? 20 : 16} />
            </span>
            <span class="nav-label">{titles[item]}</span>
          </button>
        {/each}
      </nav>
    </div>

    {#if !mobile}
      <div class="sidebar-footer" aria-live="polite">
        <div class="sidebar-state-row">
          <div class="sidebar-state">
            <span class={`dot ${tone}`} class:is-pulsing={isPulsing} aria-hidden="true"></span>
            <span>{stateLabel(currentState, $locale)}</span>
          </div>
          {#if sidebarBalance}
            <span class="sidebar-balance" class:low={sidebarLowBalance || isLowBalanceCutoff}>
              {sidebarBalance}
            </span>
          {/if}
        </div>
        {#if snapshot?.info?.ip && currentState === 'online'}
          <div class="sidebar-sub mono">{snapshot.info.ip}</div>
        {:else if isLowBalanceCutoff}
          <div class="sidebar-sub">{$t('低余额自动保护已触发', 'Balance guard active')}</div>
        {:else if snapshot?.config.settings.keep_alive}
          <div class="sidebar-sub">{$t('自动保活运行中', 'Keep-alive active')}</div>
        {:else if snapshot && snapshot.config.accounts.length === 0}
          <div class="sidebar-sub">{$t('尚未配置账号', 'No account yet')}</div>
        {/if}
      </div>
    {/if}
  </aside>

  <main id="main-content" class="main-pane" bind:this={mainEl}>
    <header class="topbar" data-tauri-drag-region={!mobile ? '' : undefined}>
      <div class="topbar-inner" data-tauri-drag-region={!mobile ? '' : undefined}>
        <h1 class="topbar-title" data-tauri-drag-region={!mobile ? '' : undefined}>{titles[page]}</h1>
        {#if mobile}
          <div class={`topbar-status-pill tone-${tone}`} aria-live="polite">
            <span class={`dot ${tone}`} class:is-pulsing={isPulsing} aria-hidden="true"></span>
            <span class="topbar-status-label">{stateLabel(currentState, $locale)}</span>
            {#if sidebarBalance}
              <span class="topbar-status-sep" aria-hidden="true">·</span>
              <span class="topbar-status-balance numeric" class:low={sidebarLowBalance || isLowBalanceCutoff}>
                {sidebarBalance}
              </span>
            {/if}
          </div>
        {/if}
      </div>
    </header>

    <div class="content-body" bind:this={contentEl}>
      <div class="content-inner">
        {#if error}
          <div
            class="callout"
            class:callout-warning={isWarningCallout}
            class:callout-danger={!isWarningCallout}
            role="alert"
          >
            <div class="callout-icon" aria-hidden="true">
              <Icon name="alert" size={16} />
            </div>
            <div class="callout-body">
              <p class="callout-title">
                {feedback ? ($locale === 'en' ? feedback.hint_en : feedback.hint_zh) : error}
              </p>
              {#if feedback && feedback.message}
                <p class="callout-detail mono">{feedback.message}</p>
              {/if}
            </div>
            {#if feedback?.is_proxy_conflict && page !== 'diagnostics'}
              <button
                type="button"
                class="btn btn-secondary btn-sm"
                onclick={() => navigate('diagnostics')}
              >
                {$t('查看直连规则', 'Direct rules')}
              </button>
            {:else if isLowBalanceCutoff && page !== 'settings'}
              <button
                type="button"
                class="btn btn-secondary btn-sm"
                onclick={() => navigate('settings', 'guard')}
              >
                {$t('调整阈值', 'Threshold')}
              </button>
            {/if}
          </div>
        {/if}

        {#if page === 'overview'}
          <Overview onsettings={openSettings} ondiagnostics={() => navigate('diagnostics')} />
        {:else if page === 'sessions'}
          <Sessions />
        {:else if page === 'diagnostics'}
          <Diagnostics />
        {:else}
          <Settings
            tab={settingsTab}
            ontabchange={(next) => {
              settingsTab = next;
            }}
          />
        {/if}
      </div>
    </div>
  </main>
</div>
