<script lang="ts">
  import { command, runtime } from '../lib/runtime';
  import {
    formatBalance,
    formatDataUsed,
    locale,
    parseBalance,
    stateLabel,
    stateTone,
    t,
  } from '../lib/i18n';

  let { onsettings, ondiagnostics }: { onsettings: () => void; ondiagnostics: () => void } = $props();
  let copied = $state('');
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  const snapshot = $derived($runtime.snapshot);
  const account = $derived(snapshot?.config.accounts.find((item) => item.id === snapshot.config.active_id));
  const currentState = $derived(snapshot?.state ?? 'stopped');
  const online = $derived(currentState === 'online');
  const tone = $derived(stateTone(currentState));
  const busy = $derived(
    $runtime.pending.some((name) =>
      ['connect', 'disconnect', 'probe', 'select_account', 'save_settings', 'import_cli'].includes(name)
    ) || ['probing', 'reconnecting'].includes(currentState)
  );
  const info = $derived(snapshot?.info);
  const lowBalanceCutoff = $derived(snapshot?.error_feedback?.code === 'LOW_BALANCE_DISCONNECTED');
  const displayBalanceRaw = $derived(
    info?.balance && info.balance.trim() !== ''
      ? info.balance
      : lowBalanceCutoff
        ? snapshot?.last_balance
        : null
  );
  const formattedBalance = $derived(formatBalance(displayBalanceRaw, $locale));
  const numericBalance = $derived(parseBalance(displayBalanceRaw));
  const threshold = $derived(snapshot?.config.settings.low_balance ?? null);
  const disconnectOnLow = $derived(!!snapshot?.config.settings.disconnect_on_low_balance);
  const lowBalance = $derived(numericBalance !== null && threshold !== null && numericBalance < threshold);
  const formattedThreshold = $derived(threshold !== null ? formatBalance(threshold, $locale) : null);

  const subtitle = $derived(() => {
    if (!snapshot) return $t('正在读取状态', 'Loading status');
    if (!account) return $t('添加校园网账号后即可开始认证', 'Add a campus account to begin');
    if (currentState === 'online') {
      return info?.username
        ? $t(`当前登录账号 ${info.username}`, `Signed in as ${info.username}`)
        : $t('校园网连接正常', 'Campus network active');
    }
    if (currentState === 'off_campus') {
      return $t('未检测到西农校园网，校外待机省电中', 'Outside NWAFU campus network; idle to save power');
    }
    if (currentState === 'paused') {
      if (lowBalanceCutoff) {
        return $t('余额低于阈值，已自动断开并暂停保活', 'Balance below threshold; auto-disconnected and paused');
      }
      return $t('已手动断开，保活已暂停，点击连接即可恢复', 'Disconnected manually; keep-alive paused');
    }
    if (currentState === 'proxy_conflict') {
      return $t('疑似被代理软件 TUN / Fake-IP 接管', 'Traffic appears intercepted by a TUN / Fake-IP proxy');
    }
    return account.username;
  });

  const balanceGuardCaption = $derived(() => {
    if (threshold === null || !formattedThreshold) {
      return $t('未启用余额预警', 'Balance alerts off');
    }
    if (disconnectOnLow) {
      return $t(`低于 ${formattedThreshold} 自动断网`, `Auto-disconnect below ${formattedThreshold}`);
    }
    return $t(`低于 ${formattedThreshold} 时提醒`, `Alert below ${formattedThreshold}`);
  });

  async function copy(value: string, key: string) {
    const result = await command('copy_text', { text: value }, false);
    if (result.ok) {
      copied = key;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => { copied = ''; }, 1600);
    }
  }

  async function patchSetting(patch: Record<string, unknown>) {
    if (snapshot) {
      await command('save_settings', { settings: { ...snapshot.config.settings, ...patch } });
    }
  }
</script>

{#if snapshot?.desktop && snapshot.can_import && !snapshot.config.accounts.length}
  <div class="callout">
    <div class="callout-body">
      <p class="callout-title">{$t('检测到本机已有 nwafu-srun CLI 配置', 'Existing nwafu-srun CLI configuration found')}</p>
      <p class="callout-detail">{$t('可直接导入已有账号与自动认证偏好，无需重复输入', 'Import your saved credentials and auto-auth settings in one click')}</p>
    </div>
    <button class="primary btn-sm" disabled={busy} onclick={() => command('import_cli')}>
      {$t('一键导入', 'Import')}
    </button>
  </div>
{/if}

<section class="section-block">
  <div class="hero-card" aria-busy={busy}>
    <div class="hero-status">
      <div class="status-row">
        <span class="dot {tone}" aria-hidden="true"></span>
        <p class="connection-status" aria-live="polite">
          {snapshot ? stateLabel(currentState, $locale) : $t('等待连接', 'Waiting')}
        </p>
      </div>
      <p class="hero-subtitle">{subtitle()}</p>
    </div>

    <div class="hero-actions actions">
      {#if snapshot && !account}
        <button class="primary large" onclick={onsettings}>{$t('添加账号', 'Add account')}</button>
      {:else if online}
        <button class="large" disabled={!snapshot || busy} onclick={() => command('disconnect')}>
          {busy ? $t('处理中', 'Working') : $t('断开连接', 'Disconnect')}
        </button>
      {:else}
        <button class="primary large" disabled={!snapshot || busy} onclick={() => command('connect', { force: false })}>
          {busy
            ? $t('处理中', 'Working')
            : ['auth_failed', 'offline', 'proxy_conflict'].includes(currentState)
              ? $t('重试连接', 'Retry')
              : $t('连接', 'Connect')}
        </button>
      {/if}

      {#if account}
        <button class="plain" disabled={busy} onclick={() => command('connect', { force: true })}>
          {$t('强制重连', 'Force reconnect')}
        </button>
        <button class="plain" disabled={busy} onclick={() => command('probe')}>
          {$t('刷新', 'Refresh')}
        </button>
      {/if}

      {#if currentState === 'proxy_conflict' && !snapshot?.error_feedback?.is_proxy_conflict}
        <button class="plain" onclick={ondiagnostics}>{$t('代理规则', 'Proxy rules')}</button>
      {/if}
    </div>
  </div>
</section>

<section class="section-block" aria-label={$t('账户与网络状态', 'Account and network details')}>
  <div class="stats-card">
    <div class="stats-primary">
      <div class="balance-cell" class:is-low={lowBalance || lowBalanceCutoff}>
        <div class="balance-head">
          <span class="balance-label">
            <span>{$t('账户余额', 'Balance')}</span>
            {#if lowBalanceCutoff}
              <span class="pill pill-warning">{$t('已触发断网', 'Auto-disconnected')}</span>
            {:else if lowBalance}
              <span class="pill pill-warning">{$t('余额偏低', 'Low balance')}</span>
            {/if}
          </span>
        </div>
        <div class="balance-figure" class:low-balance={lowBalance || lowBalanceCutoff}>
          {formattedBalance ?? '—'}
        </div>
        <div class="balance-meta">
          <span>{balanceGuardCaption()}</span>
          <button type="button" class="inline-link" onclick={onsettings}>
            {$t('调整阈值', 'Configure')}
          </button>
        </div>
      </div>

      <dl class="usage-cell">
        <dt>{$t('已用流量', 'Data used')}</dt>
        <dd>{info ? formatDataUsed(info.used_mb, $locale) : '—'}</dd>
        <span class="usage-hint">
          {online
            ? $t('当前计费周期累计', 'Current billing cycle')
            : $t('连入校园网后更新', 'Updates when connected')}
        </span>
      </dl>
    </div>

    <dl class="stats-secondary">
      <div class="metric-cell">
        <dt>{$t('IP 地址', 'IP address')}</dt>
        <dd>
          {#if info?.ip}
            <button class="copy-value" title={$t('点击复制 IP', 'Copy IP')} onclick={() => copy(info.ip, 'ip')}>
              <span>{info.ip}</span>
              {#if copied === 'ip'}<span class="pill pill-online">{$t('已复制', 'Copied')}</span>{/if}
            </button>
          {:else}
            <span class="unavailable">—</span>
          {/if}
        </dd>
      </div>

      <div class="metric-cell">
        <dt>{$t('MAC 地址', 'MAC address')}</dt>
        <dd>
          {#if info?.mac}
            <button class="copy-value" title={$t('点击复制 MAC', 'Copy MAC')} onclick={() => copy(info.mac, 'mac')}>
              <span>{info.mac}</span>
              {#if copied === 'mac'}<span class="pill pill-online">{$t('已复制', 'Copied')}</span>{/if}
            </button>
          {:else}
            <span class="unavailable">—</span>
          {/if}
        </dd>
      </div>
    </dl>
  </div>
</section>

<section class="section-block" aria-label={$t('连接选项', 'Connection options')}>
  <div class="section-label-row">
    <h2>{$t('连接选项', 'Connection')}</h2>
  </div>
  <div class="group">
    <div class="row">
      <div class="row-copy">
        <span class="row-title">{$t('当前账号', 'Account')}</span>
      </div>
      <div class="row-control">
        <select
          aria-label={$t('当前账号', 'Current account')}
          disabled={!snapshot || busy || !snapshot.config.accounts.length}
          value={snapshot?.config.active_id ?? ''}
          onchange={(event) => command('select_account', { id: event.currentTarget.value })}
        >
          {#if !account}<option value="">{$t('尚未添加账号', 'No account')}</option>{/if}
          {#each snapshot?.config.accounts ?? [] as item}
            <option value={item.id}>{item.name || item.username}</option>
          {/each}
        </select>
      </div>
    </div>

    <label class="row row-click">
      <span class="row-copy">
        <span class="row-title">{$t('保持在线', 'Keep connected')}</span>
        <span class="row-sub">{$t('掉线或切网后自动重连，校外自动休眠', 'Auto-reconnect on drop or network change; idle off-campus')}</span>
      </span>
      <span class="row-control">
        <input
          class="switch"
          type="checkbox"
          role="switch"
          checked={snapshot?.config.settings.keep_alive ?? false}
          disabled={!snapshot || busy}
          onchange={(event) => patchSetting({ keep_alive: event.currentTarget.checked })}
        />
      </span>
    </label>

    <label class="row row-click">
      <span class="row-copy">
        <span class="row-title">{$t('打开应用时自动认证', 'Authenticate on open')}</span>
        <span class="row-sub">{$t('启动时若已连接校园网自动完成一次认证', 'Sign in once on launch when on campus network')}</span>
      </span>
      <span class="row-control">
        <input
          class="switch"
          type="checkbox"
          role="switch"
          checked={snapshot?.config.settings.authenticate_on_open ?? false}
          disabled={!snapshot || busy}
          onchange={(event) => patchSetting({ authenticate_on_open: event.currentTarget.checked })}
        />
      </span>
    </label>
  </div>
</section>
<span class="sr-only" role="status">{copied ? $t('已复制', 'Copied') : ''}</span>
