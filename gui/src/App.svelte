<script lang="ts">
  import { onMount } from 'svelte';
  import { command, runtime, start } from './lib/runtime';
  import { t } from './lib/i18n';
  import Overview from './components/Overview.svelte';
  import Sessions from './components/Sessions.svelte';
  import Diagnostics from './components/Diagnostics.svelte';
  import Settings from './components/Settings.svelte';

  type Page = 'overview' | 'sessions' | 'diagnostics' | 'settings';
  let page = $state<Page>('overview');
  const pages: Page[] = ['overview', 'sessions', 'diagnostics', 'settings'];
  const titles = $derived({ overview: $t('概览', 'Overview'), sessions: $t('设备', 'Devices'), diagnostics: $t('诊断', 'Diagnostics'), settings: $t('设置', 'Settings') });
  const theme = $derived($runtime.snapshot?.config.settings.theme ?? 'system');
  const error = $derived($runtime.error ?? $runtime.snapshot?.error);

  function navigate(next: Page) {
    page = next;
    window.history.replaceState(null, '', `#${next}`);
    window.scrollTo(0, 0);
  }

  $effect(() => {
    document.documentElement.dataset.theme = theme;
    document.documentElement.lang = $runtime.snapshot?.config.settings.locale ?? 'zh-CN';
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
      if (disposed) { cleanup(); return; }
      stop = cleanup;
      if ($runtime.snapshot) await command('window_ready');
    });
    return () => { disposed = true; stop(); window.removeEventListener('hashchange', fromHash); };
  });
</script>

<div class="app-shell">
  <aside class="sidebar">
    <div class="wordmark">NWAFU Srun</div>
    <nav aria-label={$t('主导航', 'Main navigation')}>
      {#each pages as item}
        <button class:current={page === item} aria-current={page === item ? 'page' : undefined} onclick={() => navigate(item)}>{titles[item]}</button>
      {/each}
    </nav>
  </aside>
  <main id="main-content">
    <header class="page-header"><h1>{titles[page]}</h1></header>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    {#if page === 'overview'}
      <Overview onsettings={() => navigate('settings')} ondiagnostics={() => navigate('diagnostics')} />
    {:else if page === 'sessions'}
      <Sessions />
    {:else if page === 'diagnostics'}
      <Diagnostics />
    {:else}
      <Settings />
    {/if}
  </main>
</div>
