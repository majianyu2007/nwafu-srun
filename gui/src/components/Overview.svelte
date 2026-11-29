<script lang="ts">
  import { command, runtime } from '../lib/runtime';
  import { locale, stateLabel, t } from '../lib/i18n';
  let { onsettings, ondiagnostics }: { onsettings: () => void; ondiagnostics: () => void } = $props();
  let copied = $state('');
  const snapshot = $derived($runtime.snapshot);
  const account = $derived(snapshot?.config.accounts.find((item) => item.id === snapshot.config.active_id));
  const online = $derived(snapshot?.state === 'online');
  const busy = $derived($runtime.pending.some((name) => ['connect', 'disconnect', 'probe', 'select_account', 'save_settings'].includes(name)) || ['probing', 'reconnecting'].includes(snapshot?.state ?? ''));
  const info = $derived(snapshot?.info);
  const currency = $derived(new Intl.NumberFormat($locale, { style: 'currency', currency: 'CNY' }));
  const threshold = $derived(snapshot?.config.settings.low_balance ?? null);
  const lowBalance = $derived(info && threshold !== null && Number(info.balance) < threshold);

  async function copy(value: string, key: string) {
    const result = await command('copy_text', { text: value }, false);
    if (result.ok) copied = key;
  }

  async function keepAlive(checked: boolean) {
    if (snapshot) await command('save_settings', { settings: { ...snapshot.config.settings, keep_alive: checked } });
  }
</script>

<section class="connection" aria-busy={busy}>
  <p class="connection-status" class:connected={online} aria-live="polite">{snapshot ? stateLabel(snapshot.state, $locale) : $t('等待连接', 'Waiting for connection')}</p>
  <div class="connection-actions actions">
    {#if snapshot && !account}
      <button class="primary large" onclick={onsettings}>{$t('添加账号', 'Add account')}</button>
    {:else}
      <button class="primary large" disabled={!snapshot || busy} onclick={() => command(online ? 'disconnect' : 'connect', online ? undefined : { force: false })}>
        {busy ? $t('处理中', 'Working') : online ? $t('断开连接', 'Disconnect') : ['auth_failed', 'offline', 'proxy_conflict'].includes(snapshot?.state ?? '') ? $t('重试连接', 'Retry connection') : $t('连接', 'Connect')}
      </button>
    {/if}
    {#if account}
      <button class="plain" disabled={busy} onclick={() => command('connect', { force: true })}>{$t('强制重连', 'Force reconnect')}</button>
      <button class="plain" disabled={busy} onclick={() => command('probe')}>{$t('刷新状态', 'Refresh status')}</button>
    {/if}
    {#if snapshot?.state === 'proxy_conflict'}
      <button class="plain" onclick={ondiagnostics}>{$t('代理直连规则', 'Proxy direct rules')}</button>
    {/if}
  </div>
</section>

<section class="overview-controls" aria-label={$t('连接选项', 'Connection options')}>
  <label class="field"><span>{$t('账号', 'Account')}</span>
    <select aria-label={$t('当前账号', 'Current account')} disabled={!snapshot || busy || !snapshot.config.accounts.length} value={snapshot?.config.active_id ?? ''} onchange={(event) => command('select_account', { id: event.currentTarget.value })}>
      {#if !account}<option value="">{$t('选择账号', 'Select account')}</option>{/if}
      {#each snapshot?.config.accounts ?? [] as item}<option value={item.id}>{item.name || item.username}</option>{/each}
    </select>
  </label>
  <label class="toggle"><span>{$t('保持在线', 'Keep connected')}</span><input type="checkbox" role="switch" checked={snapshot?.config.settings.keep_alive ?? false} disabled={!snapshot || busy} onchange={(event) => keepAlive(event.currentTarget.checked)} /></label>
</section>

<dl class="connection-details">
  <div><dt>{lowBalance ? $t('余额不足', 'Low balance') : $t('账户余额', 'Balance')}</dt><dd class="metric" class:low-balance={lowBalance}>{info ? currency.format(info.balance) : $t('未获取', 'Not available')}</dd></div>
  <div><dt>{$t('已用流量', 'Data used')}</dt><dd class="metric">{info ? `${new Intl.NumberFormat($locale, { maximumFractionDigits: 2 }).format(info.used_mb / 1024)} GB` : $t('未获取', 'Not available')}</dd></div>
  <div><dt>IP</dt><dd>{#if info?.ip}<button class="copy-value" title={copied === 'ip' ? $t('已复制', 'Copied') : $t('复制 IP', 'Copy IP')} onclick={() => copy(info.ip, 'ip')}>{info.ip}</button>{:else}<span class="unavailable">{$t('未获取', 'Not available')}</span>{/if}</dd></div>
  <div><dt>MAC</dt><dd>{#if info?.mac}<button class="copy-value" title={copied === 'mac' ? $t('已复制', 'Copied') : $t('复制 MAC', 'Copy MAC')} onclick={() => copy(info.mac, 'mac')}>{info.mac}</button>{:else}<span class="unavailable">{$t('未获取', 'Not available')}</span>{/if}</dd></div>
</dl>
<span class="sr-only" role="status">{copied ? $t('已复制', 'Copied') : ''}</span>
