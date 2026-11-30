<script lang="ts">
  import { command, runtime } from '../lib/runtime';
  import { t } from '../lib/i18n';
  import type { Sessions } from '../lib/types';
  import Confirm from './Confirm.svelte';

  let data = $state<Sessions | null>(null);
  let confirmation = $state<{ title: string; action: () => Promise<void> } | null>(null);
  let generation = 0;

  const activeId = $derived($runtime.snapshot?.config.active_id);
  const busy = $derived(
    $runtime.pending.some((name) => ['sessions', 'end_session', 'end_all_sessions', 'set_mac_auth'].includes(name))
  );
  const ownMac = $derived($runtime.snapshot?.info?.mac);
  const normalize = (mac: string) => mac.replace(/[^a-f0-9]/gi, '').toLowerCase();
  const isOwn = (mac: string) => !!ownMac && normalize(mac) === normalize(ownMac);
  const ownEnabled = $derived(!!ownMac && !!data?.macs.some((entry) => normalize(entry.mac) === normalize(ownMac)));

  async function load() {
    const request = ++generation;
    const accountId = activeId;
    if (!accountId) {
      data = null;
      return;
    }
    const result = await command<Sessions>('sessions', undefined, false);
    if (result.ok && request === generation && accountId === activeId) data = result.value;
  }

  $effect(() => {
    if (activeId) {
      data = null;
      void load();
    } else {
      data = null;
    }
  });

  async function act(name: string, args?: Record<string, unknown>) {
    const result = await command(name, args);
    if (result.ok) await load();
  }

  function disconnectAll() {
    confirmation = {
      title: $t('断开此账号的全部在线设备？', 'Disconnect all active devices on this account?'),
      action: () => act('end_all_sessions'),
    };
  }
</script>

<div class="section-toolbar actions">
  <button disabled={!activeId || busy} onclick={load}>{busy ? $t('读取中', 'Loading') : $t('刷新列表', 'Refresh')}</button>
  <button class="plain danger-text" disabled={!data?.sessions.length || busy} onclick={disconnectAll}>
    {$t('全部断开', 'Disconnect all')}
  </button>
</div>

<section aria-busy={busy}>
  {#if !activeId}
    <p class="empty">{$t('尚未选择账号', 'No account selected')}</p>
  {:else if !data}
    <p class="empty">{busy ? $t('正在从自服务读取在线设备…', 'Loading active sessions…') : $t('暂未获取到在线设备', 'Sessions unavailable')}</p>
  {:else if !data.sessions.length}
    <p class="empty">{$t('当前账号没有在线设备', 'No active sessions')}</p>
  {:else}
    <ul class="device-list">
      {#each data.sessions as session (session.id)}
        <li class="device-row">
          <div class="device-content">
            <div class="device-title">
              <h2>{session.device || session.ip || $t('在线设备', 'Device')}</h2>
              {#if isOwn(session.mac)}
                <span class="pill pill-online">{$t('本机', 'This device')}</span>
              {/if}
            </div>
            <dl class="device-details">
              {#if session.ip}<div><dt>IP</dt><dd class="mono">{session.ip}</dd></div>{/if}
              <div><dt>MAC</dt><dd class="mono">{session.mac}</dd></div>
              {#if session.started_at}<div><dt>{$t('上线时间', 'Connected')}</dt><dd class="numeric">{session.started_at}</dd></div>{/if}
            </dl>
          </div>
          <button
            class="btn-sm"
            disabled={busy}
            onclick={() => {
              confirmation = {
                title: $t('断开该设备的校园网会话？', 'Disconnect this device session?'),
                action: () => act('end_session', { id: session.id }),
              };
            }}
          >
            {$t('断开', 'Disconnect')}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<section class="settings-section">
  <h2>{$t('无感知认证 (MAC-Auth)', 'MAC-Auth')}</h2>
  <label class="toggle">
    <span class="toggle-copy">
      <span>{$t('本机无感知认证', 'Passwordless login on this device')}</span>
      <small>{$t('绑定本机 MAC 后，接入校园网时网关会自动放行', 'Allow the campus gateway to authenticate this MAC automatically')}</small>
    </span>
    <input
      type="checkbox"
      role="switch"
      checked={ownEnabled}
      disabled={!activeId || !data || !ownMac || busy}
      onchange={(event) => act('set_mac_auth', { enabled: event.currentTarget.checked })}
    />
  </label>
  {#if data?.macs.length}
    <ul class="mac-list">
      {#each data.macs as entry}
        <li>
          <span class="mono">
            {entry.mac}
            {#if isOwn(entry.mac)}<span class="pill pill-online">{$t('本机', 'This device')}</span>{/if}
          </span>
          {#if entry.remark}<span class="mac-remark">{entry.remark}</span>{/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

{#if confirmation}
  <Confirm
    title={confirmation.title}
    confirmLabel={$t('断开', 'Disconnect')}
    oncancel={() => { confirmation = null; }}
    onconfirm={() => {
      const action = confirmation?.action;
      confirmation = null;
      void action?.();
    }}
  />
{/if}
