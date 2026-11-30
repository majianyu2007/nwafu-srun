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
  import type { Account } from '../lib/types';
  import { shouldShowBalance, type SettingsTab } from '../lib/platform';
  import Icon from './Icon.svelte';
  import AccountEditor from './AccountEditor.svelte';

  let { onsettings, ondiagnostics }: {
    onsettings: (tab?: SettingsTab) => void;
    ondiagnostics: () => void;
  } = $props();

  let copied = $state('');
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  let quickUser = $state('');
  let quickPassword = $state('');
  let showQuickPassword = $state(false);
  let showAdvancedEditor = $state(false);
  let quickAction = $state<'connect' | 'save' | null>(null);
  let quickForm = $state<HTMLFormElement>();

  const snapshot = $derived($runtime.snapshot);
  const accounts = $derived(snapshot?.config.accounts ?? []);
  const account = $derived(accounts.find((item) => item.id === snapshot?.config.active_id));
  const settings = $derived(snapshot?.config.settings ?? null);
  const currentState = $derived(snapshot?.state ?? 'stopped');
  const online = $derived(currentState === 'online');
  const lowBalanceCutoff = $derived(snapshot?.error_feedback?.code === 'LOW_BALANCE_DISCONNECTED');
  const tone = $derived(lowBalanceCutoff && currentState === 'paused' ? 'warning' : stateTone(currentState));
  const isPulsing = $derived(currentState === 'probing' || currentState === 'reconnecting');
  const busy = $derived(
    $runtime.pending.some((name) =>
      ['connect', 'disconnect', 'probe', 'bypass', 'select_account', 'save_settings', 'import_cli', 'save_account'].includes(name)
    ) || ['probing', 'reconnecting'].includes(currentState)
  );
  const info = $derived(snapshot?.info);
  const displayBalanceRaw = $derived(
    info?.balance && info.balance.trim() !== ''
      ? info.balance
      : lowBalanceCutoff
        ? snapshot?.last_balance
        : null
  );

  function isCarrierAccount(name: string | null | undefined): boolean {
    if (!name) return false;
    const trimmed = name.trim();
    return (
      /@(?:cmcc|cucc|ctcc|unicom|telecom|chinamobile|chinaunicom|chinatelecom)/i.test(trimmed) ||
      /@[^@\s]+$/.test(trimmed)
    );
  }

  const formattedBalance = $derived(formatBalance(displayBalanceRaw, $locale));
  const numericBalance = $derived(parseBalance(displayBalanceRaw));
  const threshold = $derived(settings?.low_balance ?? null);
  const disconnectOnLow = $derived(!!settings?.disconnect_on_low_balance);
  const lowBalance = $derived(threshold !== null && numericBalance !== null && numericBalance < threshold);
  const formattedThreshold = $derived(threshold !== null ? formatBalance(threshold, $locale) : null);
  const effectiveUsername = $derived(info?.username || account?.username || '');
  const isCarrier = $derived(isCarrierAccount(effectiveUsername));
  const showBalance = $derived(
    shouldShowBalance({
      mode: settings?.balance_display ?? 'auto',
      balance: displayBalanceRaw,
      threshold,
      username: effectiveUsername,
      lowBalanceCutoff,
    })
  );
  const keepAliveOn = $derived(!!settings?.keep_alive);

  const subtitle = $derived(() => {
    if (!snapshot) return $t('正在读取状态', 'Loading status');
    if (!account) return $t('请选择或添加校园网账号', 'Select or add a campus account');
    if (currentState === 'online') {
      return $t('校园网认证已生效', 'Campus network active');
    }
    if (currentState === 'off_campus') {
      return $t('未检测到西农校园网，校外待机省电中', 'Outside NWAFU campus network; idle to save power');
    }
    if (currentState === 'paused') {
      if (lowBalanceCutoff) {
        return $t('充值后点击「连接校园网」，或调整下方保护阈值', 'Top up and click Connect, or adjust the guard threshold below');
      }
      return $t('已手动断开，保活已暂停，点击连接即可恢复', 'Disconnected manually; keep-alive paused');
    }
    if (currentState === 'proxy_conflict') {
      return $t('疑似被代理软件 TUN / Fake-IP 接管', 'Traffic appears intercepted by a TUN / Fake-IP proxy');
    }
    if (currentState === 'auth_failed') {
      return $t('认证未通过，请检查账号密码或代理直连配置', 'Authentication failed; verify credentials or proxy rules');
    }
    if (currentState === 'probing') {
      return $t('正在检测当前校园网连通状态…', 'Checking campus network status…');
    }
    if (currentState === 'reconnecting') {
      return $t('正在向校园网门户提交认证…', 'Authenticating with campus portal…');
    }
    return $t('点击右侧按钮即可完成校园网认证', 'Click Connect to authenticate with campus network');
  });

  const balanceGuardCaption = $derived(() => {
    if (threshold === null || !formattedThreshold) {
      if (isCarrier) {
        return $t('运营商套餐 · 无需余额预警', 'Carrier plan · balance alerts off');
      }
      if (numericBalance === 0) {
        return $t('默认不预警 · 免费/套餐账号无需开启', 'Alerts off · not needed for free/bundled plans');
      }
      return $t('余额预警未开启', 'Balance alerts off');
    }
    if (disconnectOnLow) {
      return $t(`低于 ${formattedThreshold} 自动断网`, `Auto-disconnect below ${formattedThreshold}`);
    }
    return $t(`低于 ${formattedThreshold} 时提醒`, `Alert below ${formattedThreshold}`);
  });

  const keepAliveSummary = $derived(() => {
    if (!settings || !settings.keep_alive) {
      return $t('关闭后掉线需手动重新连接', 'Manual reconnect required when dropped');
    }
    const parts: string[] = [];
    if (settings.poll_secs === 0) {
      parts.push($t('仅事件触发', 'Events only'));
    } else if (settings.poll_secs >= 60 && settings.poll_secs % 60 === 0) {
      const mins = settings.poll_secs / 60;
      parts.push($t(`每 ${mins} 分钟检测`, `Every ${mins}m`));
    } else {
      parts.push($t(`每 ${settings.poll_secs} 秒检测`, `Every ${settings.poll_secs}s`));
    }
    if (settings.network_trigger && settings.poll_secs > 0) {
      parts.push($t('切网触发', 'Network trigger'));
    }
    if (settings.off_campus === 'idle') {
      parts.push($t('校外休眠', 'Off-campus idle'));
    } else if (settings.off_campus === 'slow') {
      parts.push($t('校外慢探', 'Off-campus slow'));
    } else {
      parts.push($t('校外常规轮询', 'Off-campus poll'));
    }
    return parts.join(' · ');
  });

  $effect(() => {
    return () => {
      if (copyTimer) clearTimeout(copyTimer);
    };
  });

  function buildDefaultAccount(username: string): Account {
    return {
      id: '',
      name: '',
      username: username.trim(),
      acid: '1',
      force: false,
      bypass: false,
      all: false,
      bypass_retries: 3,
      logout_mode: 'portal',
      bind: { ip: '', interface: '' },
    };
  }

  async function saveQuickAccount(connectAfter: boolean) {
    if (busy) return;
    if (quickForm && !quickForm.reportValidity()) return;
    const trimmedUser = quickUser.trim();
    if (!trimmedUser || !quickPassword) return;
    quickAction = connectAfter ? 'connect' : 'save';
    try {
      const res = await command('save_account', {
        account: buildDefaultAccount(trimmedUser),
        password: quickPassword,
      });
      if (res.ok) {
        quickUser = '';
        quickPassword = '';
        showQuickPassword = false;
        if (connectAfter) {
          await command('connect', { force: false });
        }
      }
    } finally {
      quickAction = null;
    }
  }

  function handleQuickSubmit(event: SubmitEvent) {
    event.preventDefault();
    void saveQuickAccount(true);
  }

  async function copy(value: string, key: string) {
    const result = await command('copy_text', { text: value }, false);
    if (result.ok) {
      copied = key;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => { copied = ''; }, 1500);
    }
  }

  async function patchSetting(patch: Record<string, unknown>) {
    if (snapshot) {
      await command('save_settings', { settings: { ...snapshot.config.settings, ...patch } });
    }
  }
</script>

{#if !snapshot}
  <section class="section-block">
    <div class="card loading-card" aria-busy="true">
      <span class="status-indicator warning is-pulsing" aria-hidden="true"></span>
      <div class="row-copy">
        <p class="row-title">{$t('正在连接本地服务…', 'Connecting to runtime…')}</p>
        <p class="row-sub">{$t('正在读取校园网连接状态与配置', 'Loading campus network status and settings')}</p>
      </div>
    </div>
  </section>
{:else if accounts.length === 0}
  {#if snapshot.desktop && snapshot.can_import}
    <div class="callout callout-accent">
      <span class="callout-icon icon-badge icon-badge-accent">
        <Icon name="terminal" size={16} />
      </span>
      <div class="callout-body">
        <p class="callout-title">{$t('检测到本机已有 nwafu-srun CLI 配置', 'Existing nwafu-srun CLI configuration found')}</p>
        <p class="callout-detail">{$t('一键导入已有账号与认证偏好，立即开始使用', 'Import your saved credentials and auth preferences in one click')}</p>
      </div>
      <button type="button" class="btn btn-primary btn-sm" disabled={busy} onclick={() => command('import_cli')}>
        <Icon name="download" size={14} />
        <span>{$t('一键导入', 'Import')}</span>
      </button>
    </div>
  {/if}

  <section class="section-block" aria-busy={busy}>
    <div class="card onboarding-card">
      <div class="onboarding-head">
        <span class="icon-badge icon-badge-accent">
          <Icon name="wifi" size={20} />
        </span>
        <div>
          <h2 class="onboarding-title">{$t('西北农林科技大学校园网', 'NWAFU Campus Network')}</h2>
          <p class="onboarding-sub">{$t('输入校园网学号与密码，即刻认证并守护在线状态', 'Enter your campus ID and password to sign in and stay connected')}</p>
        </div>
      </div>

      <form bind:this={quickForm} onsubmit={handleQuickSubmit}>
        <fieldset disabled={busy} class="onboarding-fields">
          <label class="field">
            <span>{$t('学号 / 用户名', 'Username')}</span>
            <input
              bind:value={quickUser}
              required
              placeholder="2024010001"
              autocomplete="username"
              autocapitalize="none"
              spellcheck="false"
            />
          </label>

          <label class="field">
            <span>{$t('密码', 'Password')}</span>
            <div class="input-group">
              <input
                type={showQuickPassword ? 'text' : 'password'}
                bind:value={quickPassword}
                required
                placeholder={$t('校园网登录密码', 'Campus password')}
                autocomplete="current-password"
              />
              <button
                type="button"
                class="btn btn-ghost btn-icon input-action-btn"
                aria-label={showQuickPassword ? $t('隐藏密码', 'Hide password') : $t('显示密码', 'Show password')}
                onclick={() => { showQuickPassword = !showQuickPassword; }}
              >
                <Icon name={showQuickPassword ? 'eye-off' : 'eye'} size={16} />
              </button>
            </div>
          </label>
        </fieldset>

        <div class="onboarding-actions">
          <button type="submit" class="btn btn-primary btn-lg" disabled={busy}>
            <Icon name="power" size={16} />
            <span>{quickAction === 'connect' ? $t('连接中…', 'Connecting…') : $t('保存并连接', 'Save & connect')}</span>
          </button>
          <button
            type="button"
            class="btn btn-secondary"
            disabled={busy}
            onclick={() => void saveQuickAccount(false)}
          >
            <span>{quickAction === 'save' ? $t('保存中…', 'Saving…') : $t('仅保存账号', 'Save only')}</span>
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            disabled={busy}
            onclick={() => { showAdvancedEditor = true; }}
          >
            <Icon name="sliders" size={14} />
            <span>{$t('高级选项配置…', 'Advanced options…')}</span>
          </button>
        </div>
      </form>

      <div class="onboarding-hints" aria-hidden="true">
        <span class="pill">{$t('自动掉线重连', 'Auto-reconnect')}</span>
        <span class="pill">{$t('低余额断网保护', 'Low-balance guard')}</span>
        <span class="pill">{$t('代理冲突自检', 'Proxy conflict checks')}</span>
      </div>
    </div>
  </section>

  {#if showAdvancedEditor}
    <AccountEditor account={null} onclose={() => { showAdvancedEditor = false; }} />
  {/if}
{:else}
  <section class="section-block">
    <div class="card hero-card" aria-busy={busy}>
      <div class="hero-top">
        <div class="hero-status-block">
          <div class="status-row">
            <span class="status-indicator {tone}" class:is-pulsing={isPulsing} aria-hidden="true"></span>
            <p class="connection-status" aria-live="polite">
              {stateLabel(currentState, $locale)}
            </p>
            {#if currentState === 'paused'}
              <span class="pill {lowBalanceCutoff ? 'pill-warning' : ''}">
                {lowBalanceCutoff ? $t('余额保护', 'Balance guard') : $t('手动暂停', 'Paused')}
              </span>
            {:else if currentState === 'off_campus'}
              <span class="pill">{$t('省电待机', 'Idle')}</span>
            {/if}
          </div>
          <p class="hero-subtitle">{subtitle()}</p>
        </div>

        <div class="hero-primary-actions">
          {#if account}
            <button type="button" class="btn btn-secondary" disabled={busy} onclick={() => command('probe')}>
              <Icon name="refresh" size={15} />
              <span>{$t('刷新', 'Refresh')}</span>
            </button>
          {/if}

          {#if !account}
            <button
              type="button"
              class="btn btn-primary btn-lg"
              disabled={busy}
              onclick={() => accounts[0] ? command('select_account', { id: accounts[0].id }) : onsettings('accounts')}
            >
              <Icon name="user" size={16} />
              <span>{$t('启用账号', 'Select account')}</span>
            </button>
          {:else if online}
            <button type="button" class="btn btn-secondary btn-lg" disabled={busy} onclick={() => command('disconnect')}>
              <Icon name="power" size={15} />
              <span>{busy ? $t('处理中…', 'Working…') : $t('断开连接', 'Disconnect')}</span>
            </button>
          {:else}
            <button type="button" class="btn btn-primary btn-lg" disabled={busy} onclick={() => command('connect', { force: false })}>
              <Icon name="power" size={15} />
              <span>
                {busy
                  ? $t('处理中…', 'Working…')
                  : ['auth_failed', 'offline', 'proxy_conflict'].includes(currentState)
                    ? $t('重试连接', 'Retry')
                    : $t('连接校园网', 'Connect')}
              </span>
            </button>
          {/if}
        </div>
      </div>

      <div class="hero-footer">
        <div class="hero-account-bar">
          <Icon name="user" size={13} />
          {#if accounts.length > 1}
            <select
              class="account-pill-select"
              aria-label={$t('切换当前账号', 'Current account')}
              disabled={busy}
              value={snapshot.config.active_id ?? ''}
              onchange={(event) => command('select_account', { id: event.currentTarget.value })}
            >
              {#if !account}<option value="">{$t('选择账号', 'Select account')}</option>{/if}
              {#each accounts as item (item.id)}
                <option value={item.id}>{item.name || item.username}</option>
              {/each}
            </select>
          {:else if account}
            <span class="account-chip-label">{account.name || account.username}</span>
            {#if account.name && account.name !== account.username}
              <span class="row-sub mono">{account.username}</span>
            {/if}
          {:else}
            <span class="account-chip-label">{$t('尚未选定账号', 'No active account')}</span>
          {/if}
          <button type="button" class="inline-link" onclick={() => onsettings('accounts')}>
            {$t('管理', 'Manage')}
          </button>
        </div>

        <div class="hero-footer-actions">
          {#if currentState === 'proxy_conflict' && !snapshot.error_feedback?.is_proxy_conflict}
            <button type="button" class="btn btn-tinted btn-sm" onclick={ondiagnostics}>
              <Icon name="shield" size={14} />
              <span>{$t('代理规则', 'Proxy rules')}</span>
            </button>
          {/if}
          {#if account}
            <button type="button" class="btn btn-ghost btn-sm" disabled={busy} onclick={() => command('connect', { force: true })}>
              <Icon name="zap" size={14} />
              <span>{$t('强制重连', 'Force reconnect')}</span>
            </button>
          {/if}
        </div>
      </div>
    </div>
  </section>

  <section class="section-block" aria-label={$t('账户与网络状态', 'Account and network details')}>
    <div class="card stats-card" class:no-balance={!showBalance}>
      <div class="stats-primary">
        {#if showBalance}
          <div class="balance-cell" class:is-low={lowBalance || lowBalanceCutoff}>
            <div class="balance-head">
              <span class="balance-label">
                <Icon name="wallet" size={14} />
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
              <button type="button" class="inline-link" onclick={() => onsettings('guard')}>
                <span>{threshold === null ? $t('开启预警', 'Set alert') : $t('调整保护', 'Configure')}</span>
                <Icon name="chevron-right" size={13} />
              </button>
            </div>
          </div>
        {/if}

        <div class="usage-cell">
          <div class="usage-head">
            <span class="usage-label">
              <Icon name="activity" size={14} />
              <span>{$t('已用流量', 'Data used')}</span>
            </span>
          </div>
          <div class="usage-figure">
            {info ? formatDataUsed(info.used_mb, $locale) : '—'}
          </div>
          <div class="usage-meta">
            <span class="usage-hint">
              {online
                ? $t('当前计费周期累计', 'Current billing cycle')
                : $t('连入校园网后更新', 'Updates when connected')}
            </span>
            {#if !showBalance}
              <button type="button" class="inline-link" onclick={() => onsettings('guard')}>
                <span>{$t('显示余额', 'Show balance')}</span>
                <Icon name="chevron-right" size={13} />
              </button>
            {/if}
          </div>
        </div>
      </div>

      <dl class="stats-secondary">
        <div class="metric-cell">
          <dt>{$t('IP 地址', 'IP address')}</dt>
          <dd>
            {#if info?.ip}
              <button
                type="button"
                class="copy-value"
                title={$t('点击复制 IP', 'Click to copy IP')}
                onclick={() => copy(info.ip, 'ip')}
              >
                <span>{info.ip}</span>
                {#if copied === 'ip'}
                  <span class="pill pill-online">
                    <Icon name="check" size={11} />
                    <span>{$t('已复制', 'Copied')}</span>
                  </span>
                {/if}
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
              <button
                type="button"
                class="copy-value"
                title={$t('点击复制 MAC', 'Click to copy MAC')}
                onclick={() => copy(info.mac, 'mac')}
              >
                <span>{info.mac}</span>
                {#if copied === 'mac'}
                  <span class="pill pill-online">
                    <Icon name="check" size={11} />
                    <span>{$t('已复制', 'Copied')}</span>
                  </span>
                {/if}
              </button>
            {:else}
              <span class="unavailable">—</span>
            {/if}
          </dd>
        </div>
      </dl>
    </div>
  </section>

  <section class="section-block" aria-label={$t('自动保活控制', 'Keep-alive control')}>
    <div class="card keepalive-strip">
      <div class="keepalive-info">
        <span class="icon-badge {keepAliveOn ? 'icon-badge-online' : 'icon-badge-neutral'}">
          <Icon name="shield" size={16} />
        </span>
        <div class="row-copy">
          <span class="row-title">
            <span>{$t('自动保活', 'Keep-alive')}</span>
            {#if !keepAliveOn}
              <span class="pill">{$t('已关闭', 'Off')}</span>
            {:else if currentState === 'paused'}
              <span class="pill pill-warning">{$t('已暂停', 'Paused')}</span>
            {:else}
              <span class="pill pill-online">{$t('运行中', 'Active')}</span>
            {/if}
          </span>
          <span class="row-sub">{keepAliveSummary()}</span>
        </div>
      </div>

      <div class="keepalive-controls">
        <button type="button" class="inline-link" onclick={() => onsettings('connection')}>
          <span>{$t('规则', 'Rules')}</span>
          <Icon name="chevron-right" size={13} />
        </button>
        <input
          class="switch"
          type="checkbox"
          role="switch"
          aria-label={$t('自动保活', 'Keep-alive')}
          checked={keepAliveOn}
          disabled={busy}
          onchange={(event) => patchSetting({ keep_alive: event.currentTarget.checked })}
        />
      </div>
    </div>
  </section>
{/if}

<span class="sr-only" role="status">{copied ? $t('已复制', 'Copied') : ''}</span>
