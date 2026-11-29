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
  const ready = $derived(!!$runtime.snapshot);
  const running = $derived($runtime.pending.includes('diagnostics'));
  const rulesBusy = $derived($runtime.pending.includes('proxy_rules'));
  const kinds = $derived([...new Set($runtime.snapshot?.logs.map((entry) => entry.kind) ?? [])]);
  const logs = $derived(($runtime.snapshot?.logs ?? []).filter((entry) => (kind === 'all' || entry.kind === kind) && entry.message.toLowerCase().includes(query.toLowerCase())).slice().reverse());

  async function run() {
    results = null;
    const result = await command<Diagnostic[]>('diagnostics', undefined, false);
    if (result.ok) results = result.value;
  }
  async function loadRules(selected: ProxyClient) {
    rules = null;
    copied = '';
    const result = await command<string>('proxy_rules', { client: selected }, false);
    if (result.ok && selected === client) rules = result.value;
  }
  $effect(() => { if (ready) void loadRules(client); });

  async function copy(text: string, target: string) {
    const result = await command('copy_text', { text }, false);
    if (result.ok) copied = target;
  }
  function report() {
    const content = [
      'NWAFU Srun diagnostics', new Date().toISOString(),
      `State: ${$runtime.snapshot?.state ?? 'unavailable'}`,
      ...(results ?? []).map((result) => `${result.name}\t${result.ok ? 'OK' : 'FAIL'}\t${result.ms} ms`),
      ...logs.map((entry) => `${logTime(entry.time, $locale)}\t${entry.kind}\t${entry.message}`),
    ].join('\n');
    void copy(content, 'report');
  }
</script>

<section class="diagnostic-section" aria-busy={running}>
  <div class="section-heading"><h2>{$t('网络检测', 'Network checks')}</h2><button class="primary" disabled={!ready || running} onclick={run}>{running ? $t('正在检测', 'Checking') : $t('开始检测', 'Run checks')}</button></div>
  {#if results}
    <ul class="check-results">{#each results as result}<li><span>{diagnosticLabel(result.name, $locale)}</span><span class:failure={!result.ok}>{result.ok ? $t('正常', 'Passed') : $t('失败', 'Failed')}</span><span class="numeric">{result.ms} ms</span></li>{/each}</ul>
  {/if}
</section>

<section class="diagnostic-section">
  <div class="section-heading"><h2>{$t('代理直连规则', 'Proxy direct rules')}</h2></div>
  <div class="actions">
    <label class="field compact"><span>{$t('代理客户端', 'Proxy client')}</span><select bind:value={client} disabled={!ready || rulesBusy}><option value="clash">Clash</option><option value="surge">Surge</option><option value="sing-box">sing-box</option></select></label>
    <button disabled={!rules} onclick={() => rules && copy(rules, 'rules')}>{copied === 'rules' ? $t('已复制', 'Copied') : $t('复制规则', 'Copy rules')}</button>
  </div>
  {#if rules}<pre class="rules"><code>{rules}</code></pre>{/if}
</section>

<section class="diagnostic-section">
  <div class="section-heading"><h2>{$t('事件日志', 'Event log')}</h2><button disabled={!ready} onclick={report}>{copied === 'report' ? $t('已复制', 'Copied') : $t('复制报告', 'Copy report')}</button></div>
  <div class="log-filters">
    <label class="field"><span>{$t('级别', 'Level')}</span><select bind:value={kind}><option value="all">{$t('全部', 'All')}</option>{#each kinds as value}<option value={value}>{logKindLabel(value, $locale)}</option>{/each}</select></label>
    <label class="field"><span>{$t('搜索', 'Search')}</span><input type="search" bind:value={query} /></label>
  </div>
  {#if !logs.length}<p class="empty">{$t('没有匹配的日志', 'No matching events')}</p>
  {:else}<ol class="event-log">{#each logs as entry}<li><div class="event-meta"><time datetime={new Date(entry.time < 1e12 ? entry.time * 1000 : entry.time).toISOString()}>{logTime(entry.time, $locale)}</time><span>{logKindLabel(entry.kind, $locale)}</span></div><p>{entry.message}</p></li>{/each}</ol>{/if}
</section>
