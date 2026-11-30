<script lang="ts">
  import { command, runtime } from '../lib/runtime';
  import { diagnosticLabel, locale, logKindLabel, logTime, t } from '../lib/i18n';
  import type { Diagnostic, ProxyClient } from '../lib/types';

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
  const kinds = $derived([...new Set($runtime.snapshot?.logs.map((entry) => entry.kind) ?? [])]);
  const logs = $derived(
    ($runtime.snapshot?.logs ?? [])
      .filter((entry) => (kind === 'all' || entry.kind === kind) && entry.message.toLowerCase().includes(query.toLowerCase()))
      .slice()
      .reverse()
  );

  const proxyClients: { id: ProxyClient; label: string }[] = [
    { id: 'clash', label: 'Clash / Mihomo' },
    { id: 'surge', label: 'Surge' },
    { id: 'sing-box', label: 'sing-box' },
  ];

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
    if (ready) void loadRules(client);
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

<section class="diagnostic-section" aria-busy={running}>
  <div class="section-heading">
    <h2>{$t('网络链路自检', 'Network checks')}</h2>
    <button class="primary btn-sm" disabled={!ready || running} onclick={run}>
      {running ? $t('检测中…', 'Checking…') : $t('开始检测', 'Run checks')}
    </button>
  </div>
  {#if results}
    <ul class="check-results">
      {#each results as result}
        <li>
          <span>{diagnosticLabel(result.name, $locale)}</span>
          <span class:passed={result.ok} class:failure={!result.ok}>
            {result.ok ? $t('正常', 'Passed') : $t('失败', 'Failed')}
          </span>
          <span class="numeric">{result.ms} ms</span>
        </li>
      {/each}
    </ul>
  {:else}
    <p class="empty">{$t('点击「开始检测」测试门户域名、回退 IP、校园 DNS 与代理劫持状态', 'Run checks to test portal hosts, fallback IPs, campus DNS, and Fake-IP interference')}</p>
  {/if}
</section>

<section class="diagnostic-section">
  <div class="section-heading">
    <h2>{$t('代理直连规则', 'Proxy direct rules')}</h2>
    <button class="btn-sm" disabled={!rules} onclick={() => rules && copy(rules, 'rules')}>
      {copied === 'rules' ? $t('已复制', 'Copied') : $t('复制规则', 'Copy rules')}
    </button>
  </div>
  <div class="segmented" role="tablist" aria-label={$t('代理客户端', 'Proxy client')}>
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
  {#if rules}<pre class="rules"><code>{rules}</code></pre>{/if}
</section>

<section class="diagnostic-section">
  <div class="section-heading">
    <h2>{$t('运行日志', 'Event log')}</h2>
    <button class="btn-sm" disabled={!ready} onclick={report}>
      {copied === 'report' ? $t('已复制', 'Copied') : $t('复制脱敏报告', 'Copy report')}
    </button>
  </div>
  <div class="log-filters">
    <label class="field">
      <span>{$t('分类', 'Category')}</span>
      <select bind:value={kind}>
        <option value="all">{$t('全部', 'All')}</option>
        {#each kinds as value}<option value={value}>{logKindLabel(value, $locale)}</option>{/each}
      </select>
    </label>
    <label class="field">
      <span>{$t('筛选', 'Filter')}</span>
      <input type="search" bind:value={query} placeholder={$t('关键词搜索…', 'Filter events…')} />
    </label>
  </div>
  {#if !logs.length}
    <p class="empty">{$t('暂无匹配的事件记录', 'No matching events')}</p>
  {:else}
    <ol class="event-log">
      {#each logs as entry}
        <li>
          <div class="event-meta">
            <time datetime={new Date(entry.time < 1e12 ? entry.time * 1000 : entry.time).toISOString()}>
              {logTime(entry.time, $locale)}
            </time>
            <span class="pill">{logKindLabel(entry.kind, $locale)}</span>
          </div>
          <p>{entry.message}</p>
        </li>
      {/each}
    </ol>
  {/if}
</section>
