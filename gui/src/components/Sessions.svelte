<script lang="ts">
  import { command, runtime } from '../lib/runtime';
  import { t } from '../lib/i18n';
  import type { Sessions } from '../lib/types';
  import Confirm from './Confirm.svelte';
  let data = $state<Sessions | null>(null);
  let confirmation = $state<{ title: string; action: () => Promise<void> } | null>(null);
  let generation = 0;
  const activeId = $derived($runtime.snapshot?.config.active_id);
  const busy = $derived($runtime.pending.some((name) => ['sessions', 'end_session', 'end_all_sessions', 'set_mac_auth'].includes(name)));
  const ownMac = $derived($runtime.snapshot?.info?.mac);
  const normalize = (mac: string) => mac.replace(/[^a-f0-9]/gi, '').toLowerCase();
  const ownEnabled = $derived(!!ownMac && !!data?.macs.some((entry) => normalize(entry.mac) === normalize(ownMac)));

  async function load() {
    const request = ++generation;
    const accountId = activeId;
    if (!accountId) { data = null; return; }
    const result = await command<Sessions>('sessions', undefined, false);
    if (result.ok && request === generation && accountId === activeId) data = result.value;
  }
  $effect(() => { if (activeId) { data = null; void load(); } else data = null; });

  async function act(name: string, args?: Record<string, unknown>) {
    const result = await command(name, args);
    if (result.ok) await load();
  }

  function disconnectAll() {
    confirmation = { title: $t('断开此账号的全部设备？', 'Disconnect all devices on this account?'), action: () => act('end_all_sessions') };
  }
</script>

<div class="section-toolbar actions">
  <button disabled={!activeId || busy} onclick={load}>{$t('刷新', 'Refresh')}</button>
  <button class="plain danger-text" disabled={!data?.sessions.length || busy} onclick={disconnectAll}>{$t('全部断开', 'Disconnect all')}</button>
</div>
<section aria-busy={busy}>
  {#if !activeId}<p class="empty">{$t('尚未选择账号', 'No account selected')}</p>
  {:else if !data}<p class="empty">{busy ? $t('正在读取设备', 'Loading devices') : $t('未获取设备', 'Devices unavailable')}</p>
  {:else if !data.sessions.length}<p class="empty">{$t('没有在线设备', 'No active devices')}</p>
  {:else}
    <ul class="device-list">
      {#each data.sessions as session (session.id)}
        <li class="device-row">
          <div class="device-content"><h2>{session.device || session.ip || $t('设备', 'Device')}</h2><dl class="device-details">
            <div><dt>IP</dt><dd>{session.ip}</dd></div>
            <div><dt>MAC</dt><dd>{session.mac}</dd></div>
            {#if session.started_at}<div><dt>{$t('上线时间', 'Connected at')}</dt><dd>{session.started_at}</dd></div>{/if}
          </dl></div>
          <button disabled={busy} onclick={() => { confirmation = { title: $t('断开此设备？', 'Disconnect this device?'), action: () => act('end_session', { id: session.id }) }; }}>{$t('断开', 'Disconnect')}</button>
        </li>
      {/each}
    </ul>
  {/if}
</section>
<section class="settings-section">
  <h2>MAC-Auth</h2>
  <label class="toggle"><span>{$t('本机免密认证', 'Passwordless access on this device')}</span><input type="checkbox" role="switch" checked={ownEnabled} disabled={!activeId || !data || !ownMac || busy} onchange={(event) => act('set_mac_auth', { enabled: event.currentTarget.checked })} /></label>
  {#if data?.macs.length}<ul class="mac-list">{#each data.macs as entry}<li><span class="mono">{entry.mac}</span>{#if entry.remark}<span>{entry.remark}</span>{/if}</li>{/each}</ul>{/if}
</section>
{#if confirmation}
  <Confirm title={confirmation.title} confirmLabel={$t('断开', 'Disconnect')} oncancel={() => { confirmation = null; }} onconfirm={() => { const action = confirmation?.action; confirmation = null; void action?.(); }} />
{/if}
