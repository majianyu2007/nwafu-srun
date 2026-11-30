<script lang="ts">
  import { command, runtime } from '../lib/runtime';
  import { diagnosticLabel, locale, logKindLabel, logTime, t } from '../lib/i18n';
  import type { Diagnostic, ProxyClient } from '../lib/types';
  import Icon from './Icon.svelte';

  let results = $state<Diagnostic[] | null>(null);
  let client = $state<ProxyClient>('clash');
  let rules = $state<string | null>(null);
  let kind = $state('all');
  let query = $state('');
  let copied = $state('');
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  const ready = $derived(!!$runtime.snapshot);
  const running = $derived($runtime.pending.includes('diagnostics'));
  const rulesBusy = $derived($runtime.pending.includes('proxy_rules'));
  const clearingLogs = $derived($runtime.pending.includes('clear_logs'));
  const netRulesKey = $derived(
    $runtime.snapshot
      ? JSON.stringify([
          $runtime.snapshot.config.settings.portal_url,
          $runtime.snapshot.config.settings.selfservice_url,
          $runtime.snapshot.config.settings.campus_dns,
        ])
      : ''
  );
  const kinds = $derived([...new Set($runtime.snapshot?.logs.map((entry) => entry.kind) ?? [])]);
  const logs = $derived(
    ($runtime.snapshot?.logs ?? [])
      .filter((entry) => (kind === 'all' || entry.kind === kind) && entry.message.toLowerCase().includes(query.toLowerCase()))
      .slice()
      .reverse()
  );
  const passCount = $derived(results ? results.filter((item) => item.ok).length : 0);
  const allPassed = $derived(!!results && results.length > 0 && passCount === results.length);

  const proxyClients: { id: ProxyClient; label: string }[] = [
    { id: 'clash', label: 'Clash / Mihomo' },
    { id: 'surge', label: 'Surge' },
    { id: 'sing-box', label: 'sing-box' },
  ];

  function kindPillClass(entryKind: string): string {
    if (entryKind === 'error') return 'pill pill-danger';
    if (entryKind === 'warning') return 'pill pill-warning';
    if (entryKind === 'success' || entryKind === 'auth') return 'pill pill-online';
    if (entryKind === 'keepalive') return 'pill pill-accent';
    return 'pill';
  }

  async function run() {
    results = null;
    const result = await command<Diagnostic[]>('diagnostics', undefined, false);
    if (result.ok) results = result.value;
  }

  async function loadRules(selected: ProxyClient) {
    rules = null;
    const result = await command<string>('proxy_rules', { client: selected }, false);
    if (result.ok && selected === client) rules = result.value;
  }

  $effect(() => {
    if (ready) {
      void netRulesKey;
      void loadRules(client);
    }
  });

  $effect(() => {
    return () => {
      if (copyTimer) clearTimeout(copyTimer);
    };
  });

  async function copy(text: string, target: string) {
    const result = await command('copy_text', { text }, false);
    if (result.ok) {
      copied = target;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => { copied = ''; }, 1600);
    }
  }

  function report() {
    const content = [
      'NWAFU Srun diagnostics',
      new Date().toISOString(),
      `State: ${$runtime.snapshot?.state ?? 'unavailable'}`,
      ...(results ?? []).map((result) => `${result.name}\t${result.ok ? 'OK' : 'FAIL'}\t${result.ms} ms`),
      ...logs.map((entry) => `${logTime(entry.time, $locale)}\t${entry.kind}\t${entry.message}`),
    ].join('\n');
    void copy(content, 'report');
  }
</script>

<section class="section-block" aria-busy={running}>
  <div class="section-label-row">
    <h2>
      <span>{$t('网络链路自检', 'Network checks')}</span>
      {#if results}
        <span class="pill {allPassed ? 'pill-online' : 'pill-warning'}">
          {$t(`${passCount}/${results.length} 通过`, `${passCount}/${results.length} passed`)}
        </span>
      {/if}
    </h2>
    <button type="button" class="btn btn-primary btn-sm" disabled={!ready || running} onclick={run}>
      <Icon name="activity" size={14} />
      <span>{running ? $t('检测中…', 'Checking…') : $t('开始检测', 'Run checks')}</span>
    </button>
  </div>
  <div class="group">
    {#if results}
      <ul>
        {#each results as result}
          <li class="check-row">
            <Icon name={result.ok ? 'check' : 'x'} size={15} class={result.ok ? 'passed' : 'failure'} />
            <span>{diagnosticLabel(result.name, $locale)}</span>
            <span class="pill {result.ok ? 'pill-online' : 'pill-danger'}">
              {result.ok ? $t('正常', 'Passed') : $t('失败', 'Failed')}
            </span>
            <span class="numeric">{result.ms} ms</span>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="empty-row">{$t('点击「开始检测」测试门户域名、回退 IP、校园 DNS 与代理劫持状态', 'Run checks to test portal hosts, fallback IPs, campus DNS, and Fake-IP interference')}</p>
    {/if}
  </div>
</section>

<section class="section-block">
  <div class="section-label-row">
    <h2>{$t('代理直连规则', 'Proxy direct rules')}</h2>
    <button type="button" class="btn btn-secondary btn-sm" disabled={!rules} onclick={() => rules && copy(rules, 'rules')}>
      <Icon name={copied === 'rules' ? 'check' : 'copy'} size={14} />
      <span>{copied === 'rules' ? $t('已复制', 'Copied') : $t('复制规则', 'Copy rules')}</span>
    </button>
  </div>
  <div class="group">
    <div class="row">
      <div class="segmented segmented-sm" role="tablist" aria-label={$t('代理客户端', 'Proxy client')}>
        {#each proxyClients as item}
          <button
            type="button"
            role="tab"
            aria-selected={client === item.id}
            class:active={client === item.id}
            disabled={!ready || rulesBusy}
            onclick={() => { client = item.id; }}
          >
            {item.label}
          </button>
        {/each}
      </div>
    </div>
    {#if rules}
      <div class="code-wrap">
        <div class="code-block">
          <pre class="rules mono selectable"><code>{rules}</code></pre>
        </div>
      </div>
    {/if}
  </div>
</section>

<section class="section-block">
  <div class="section-label-row">
    <h2>
      <span>{$t('运行日志', 'Event log')}</span>
      <span class="count-badge">{logs.length}</span>
    </h2>
    <div class="actions">
      <button
        type="button"
        class="btn btn-ghost btn-sm"
        disabled={!ready || !$runtime.snapshot?.logs.length || clearingLogs}
        onclick={() => command('clear_logs')}
      >
        <Icon name="trash" size={14} />
        <span>{$t('清空日志', 'Clear')}</span>
      </button>
      <button type="button" class="btn btn-secondary btn-sm" disabled={!ready} onclick={report}>
        <Icon name={copied === 'report' ? 'check' : 'copy'} size={14} />
        <span>{copied === 'report' ? $t('已复制', 'Copied') : $t('复制脱敏报告', 'Copy report')}</span>
      </button>
    </div>
  </div>
  <div class="group">
    <div class="log-toolbar">
      <select aria-label={$t('日志分类', 'Log category')} bind:value={kind}>
        <option value="all">{$t('全部分类', 'All categories')}</option>
        {#each kinds as value}<option value={value}>{logKindLabel(value, $locale)}</option>{/each}
      </select>
      <div class="search-input-wrap">
        <Icon name="search" size={14} />
        <input type="search" aria-label={$t('筛选日志', 'Filter logs')} bind:value={query} placeholder={$t('关键词搜索…', 'Filter events…')} />
      </div>
    </div>
    {#if !logs.length}
      <p class="empty-row">{$t('暂无匹配的事件记录', 'No matching events')}</p>
    {:else}
      <ol>
        {#each logs as entry}
          <li class="log-row">
            <div class="event-meta">
              <time datetime={new Date(entry.time < 1e12 ? entry.time * 1000 : entry.time).toISOString()}>
                {logTime(entry.time, $locale)}
              </time>
              <span class={kindPillClass(entry.kind)}>{logKindLabel(entry.kind, $locale)}</span>
            </div>
            <p class="selectable">{entry.message}</p>
          </li>
        {/each}
      </ol>
    {/if}
  </div>
</section>

<span class="sr-only" role="status">{copied ? $t('已复制', 'Copied') : ''}</span>
