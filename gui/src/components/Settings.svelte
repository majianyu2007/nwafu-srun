<script lang="ts">
  import { untrack } from 'svelte';
  import { command, runtime } from '../lib/runtime';
  import { t } from '../lib/i18n';
  import { detectPlatform, type SettingsTab } from '../lib/platform';
  import type { Account, Settings } from '../lib/types';
  import AccountEditor from './AccountEditor.svelte';
  import Confirm from './Confirm.svelte';
  import Icon, { type IconName } from './Icon.svelte';

  let { tab = 'accounts', ontabchange }: {
    tab?: SettingsTab;
    ontabchange?: (next: SettingsTab) => void;
  } = $props();

  let activeTab = $state<SettingsTab>(untrack(() => tab));
  let draft = $state<Settings | null>(null);
  let lowBalanceInput = $state('');
  let retriesInput = $state('3');
  let portalUrlInput = $state('');
  let selfserviceUrlInput = $state('');
  let campusDnsInput = $state('');
  let timeoutInput = $state('10');
  let macRemarkInput = $state('');
  let advancedError = $state<string | null>(null);
  let savedFlag = $state(false);
  let savedTimer: ReturnType<typeof setTimeout> | null = null;
  let copiedScheme = $state('');
  let copyTimer: ReturnType<typeof setTimeout> | null = null;
  let editor = $state<Account | null | undefined>(undefined);
  let confirmation = $state<{
    title: string;
    detail?: string;
    confirmLabel?: string;
    tone?: 'danger' | 'primary';
    action: () => void;
  } | null>(null);

  const snapshot = $derived($runtime.snapshot);
  const platform = $derived(detectPlatform(snapshot?.desktop));
  const isMacDesktop = $derived(platform === 'macos');
  const isIOS = $derived(platform === 'ios');
  const isAndroid = $derived(platform === 'android');
  const busy = $derived(
    $runtime.pending.some((name) =>
      ['save_settings', 'import_cli', 'export_cli', 'delete_account', 'select_account'].includes(name)
    )
  );
  const hasCustomAdvanced = $derived(
    !!draft &&
      (draft.portal_url !== '' ||
        draft.selfservice_url !== '' ||
        draft.campus_dns.length > 0 ||
        draft.request_timeout_secs !== 10 ||
        !draft.bypass_system_proxy ||
        draft.mac_auth_remark !== '' ||
        draft.tray_display !== 'balance')
  );

  const tabs: { id: SettingsTab; zh: string; en: string }[] = [
    { id: 'accounts', zh: '账号', en: 'Accounts' },
    { id: 'connection', zh: '连接', en: 'Connect' },
    { id: 'guard', zh: '通知', en: 'Alerts' },
    { id: 'general', zh: '通用', en: 'General' },
    { id: 'advanced', zh: '高级', en: 'Advanced' },
  ];

  const themeOptions: { id: Settings['theme']; icon: IconName; zh: string; en: string }[] = [
    { id: 'system', icon: 'monitor', zh: '跟随系统', en: 'System' },
    { id: 'light', icon: 'sun', zh: '浅色', en: 'Light' },
    { id: 'dark', icon: 'moon', zh: '深色', en: 'Dark' },
  ];

  const balanceDisplayOptions: { id: Settings['balance_display']; zh: string; en: string }[] = [
    { id: 'auto', zh: '智能', en: 'Auto' },
    { id: 'show', zh: '始终显示', en: 'Show' },
    { id: 'hide', zh: '隐藏', en: 'Hide' },
  ];

  const trayDisplayOptions: { id: Settings['tray_display']; zh: string; en: string }[] = [
    { id: 'balance', zh: '图标 + 余额', en: 'Balance' },
    { id: 'ip', zh: '图标 + IP', en: 'IP' },
    { id: 'icon', zh: '仅图标', en: 'Icon only' },
  ];

  const balancePresets: { value: number | null; zh: string; en: string }[] = [
    { value: null, zh: '关闭', en: 'Off' },
    { value: 5, zh: '¥5', en: '¥5' },
    { value: 10, zh: '¥10', en: '¥10' },
    { value: 20, zh: '¥20', en: '¥20' },
  ];

  const urlSchemes: { id: string; url: string }[] = [
    { id: 'connect', url: 'nwafu-srun://connect' },
    { id: 'logout', url: 'nwafu-srun://logout' },
  ];

  function syncDraftInputs(s: Settings) {
    draft = { ...s, campus_dns: [...(s.campus_dns ?? [])] };
    lowBalanceInput = s.low_balance === null ? '' : String(s.low_balance);
    retriesInput = String(s.retries);
    portalUrlInput = s.portal_url ?? '';
    selfserviceUrlInput = s.selfservice_url ?? '';
    campusDnsInput = (s.campus_dns ?? []).join(', ');
    timeoutInput = String(s.request_timeout_secs ?? 10);
    macRemarkInput = s.mac_auth_remark ?? '';
  }

  $effect(() => {
    activeTab = tab;
  });

  $effect(() => {
    if (snapshot) {
      syncDraftInputs(snapshot.config.settings);
    }
  });

  $effect(() => {
    return () => {
      if (savedTimer) clearTimeout(savedTimer);
      if (copyTimer) clearTimeout(copyTimer);
    };
  });

  function selectTab(next: SettingsTab) {
    activeTab = next;
    advancedError = null;
    ontabchange?.(next);
  }

  function flashSaved() {
    savedFlag = true;
    if (savedTimer) clearTimeout(savedTimer);
    savedTimer = setTimeout(() => { savedFlag = false; }, 1600);
  }

  async function persist(patch: Partial<Settings>, trackAdvancedError = false) {
    if (!draft) return;
    const next: Settings = { ...draft, ...patch };
    draft = next;
    if (trackAdvancedError) advancedError = null;
    const result = await command('save_settings', { settings: next });
    if (result.ok) {
      flashSaved();
    } else {
      if (trackAdvancedError) {
        advancedError = $runtime.error ?? $t('参数格式无效，请检查后重试', 'Invalid setting value');
      }
      if (snapshot) {
        syncDraftInputs(snapshot.config.settings);
      }
    }
  }

  function commitRetries() {
    if (!draft) return;
    const parsed = Math.round(Number(retriesInput));
    const clamped = Number.isFinite(parsed) ? Math.min(10, Math.max(0, parsed)) : draft.retries;
    retriesInput = String(clamped);
    if (clamped !== draft.retries) {
      void persist({ retries: clamped });
    }
  }

  function commitLowBalance() {
    if (!draft) return;
    const trimmed = lowBalanceInput.trim();
    if (trimmed === '') {
      if (draft.low_balance !== null || draft.disconnect_on_low_balance) {
        void persist({ low_balance: null, disconnect_on_low_balance: false });
      }
      return;
    }
    const parsed = Number(trimmed);
    if (!Number.isFinite(parsed) || parsed < 0) {
      lowBalanceInput = draft.low_balance === null ? '' : String(draft.low_balance);
      return;
    }
    const normalized = Math.round(parsed * 100) / 100;
    lowBalanceInput = String(normalized);
    if (normalized !== draft.low_balance) {
      void persist({ low_balance: normalized });
    }
  }

  function applyBalancePreset(value: number | null) {
    if (!draft || busy) return;
    if (value === null) {
      lowBalanceInput = '';
      if (draft.low_balance !== null || draft.disconnect_on_low_balance) {
        void persist({ low_balance: null, disconnect_on_low_balance: false });
      }
    } else {
      lowBalanceInput = String(value);
      if (draft.low_balance !== value) {
        void persist({ low_balance: value });
      }
    }
  }

  function commitPortalUrl() {
    if (!draft) return;
    const trimmed = portalUrlInput.trim().replace(/\/+$/, '');
    portalUrlInput = trimmed;
    if (trimmed !== draft.portal_url) {
      void persist({ portal_url: trimmed }, true);
    }
  }

  function commitSelfserviceUrl() {
    if (!draft) return;
    const trimmed = selfserviceUrlInput.trim().replace(/\/+$/, '');
    selfserviceUrlInput = trimmed;
    if (trimmed !== draft.selfservice_url) {
      void persist({ selfservice_url: trimmed }, true);
    }
  }

  function commitCampusDns() {
    if (!draft) return;
    const entries: string[] = [];
    for (const part of campusDnsInput.split(/[\s,，;；]+/)) {
      const item = part.trim();
      if (item && !entries.includes(item)) entries.push(item);
    }
    const current = draft.campus_dns ?? [];
    const changed = entries.length !== current.length || entries.some((v, i) => v !== current[i]);
    if (changed) {
      void persist({ campus_dns: entries }, true);
    } else {
      campusDnsInput = current.join(', ');
    }
  }

  function commitTimeout() {
    if (!draft) return;
    const parsed = Math.round(Number(timeoutInput));
    const clamped = Number.isFinite(parsed) ? Math.min(60, Math.max(3, parsed)) : draft.request_timeout_secs;
    timeoutInput = String(clamped);
    if (clamped !== draft.request_timeout_secs) {
      void persist({ request_timeout_secs: clamped }, true);
    }
  }

  function commitMacRemark() {
    if (!draft) return;
    const trimmed = macRemarkInput.trim();
    macRemarkInput = trimmed;
    if (trimmed !== draft.mac_auth_remark) {
      void persist({ mac_auth_remark: trimmed }, true);
    }
  }

  function resetAdvancedDefaults() {
    if (!draft || busy) return;
    void persist(
      {
        portal_url: '',
        selfservice_url: '',
        campus_dns: [],
        request_timeout_secs: 10,
        bypass_system_proxy: true,
        mac_auth_remark: '',
        tray_display: 'balance',
      },
      true
    );
  }

  function onEnterCommit(event: KeyboardEvent, commit: () => void) {
    if (event.key === 'Enter') {
      event.preventDefault();
      commit();
    }
  }

  async function copyScheme(id: string, url: string) {
    const result = await command('copy_text', { text: url }, false);
    if (result.ok) {
      copiedScheme = id;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => { copiedScheme = ''; }, 1600);
    }
  }

  function deleteAccount(account: Account) {
    confirmation = {
      title: $t(`删除账号「${account.name || account.username}」？`, `Delete account "${account.name || account.username}"?`),
      detail: $t('将从本地移除该账号配置与已保存的密码。', 'Removes this account profile and saved password from this device.'),
      confirmLabel: $t('删除', 'Delete'),
      tone: 'danger',
      action: () => { void command('delete_account', { id: account.id }); },
    };
  }

  function exportCLI() {
    confirmation = {
      title: $t('导出当前账号到 CLI 配置？', 'Export active account to CLI config?'),
      detail: $t('CLI config.json 遵循明文格式（0600 权限），将写入当前账号密码。', 'CLI config.json stores the password in plaintext with 0600 permissions.'),
      confirmLabel: $t('确认导出', 'Export'),
      tone: 'primary',
      action: () => { void command('export_cli'); },
    };
  }
</script>

<div class="settings-header-bar">
  <div class="segmented segmented-tabs" role="tablist" aria-label={$t('设置分类', 'Settings categories')}>
    {#each tabs as item}
      <button
        type="button"
        role="tab"
        aria-selected={activeTab === item.id}
        class:active={activeTab === item.id}
        onclick={() => selectTab(item.id)}
      >
        {$t(item.zh, item.en)}
      </button>
    {/each}
  </div>

  <span
    class="saved-badge"
    class:visible={savedFlag}
    class:is-visible={savedFlag}
    style:opacity={savedFlag ? 1 : 0}
    style:pointer-events="none"
    aria-hidden={!savedFlag}
  >
    <Icon name="check" size={13} />
    <span>{$t('已自动保存', 'Saved')}</span>
  </span>
</div>

{#if activeTab === 'accounts'}
  <section class="section-block">
    <div class="section-label-row">
      <h2>{$t('账号档案', 'Accounts')}</h2>
      <button type="button" class="btn btn-primary btn-sm" disabled={!snapshot || busy} onclick={() => { editor = null; }}>
        <Icon name="plus" size={14} />
        <span>{$t('添加账号', 'Add account')}</span>
      </button>
    </div>

    <div class="group">
      {#if snapshot?.config.accounts.length}
        {#each snapshot.config.accounts as account (account.id)}
          <div class="row">
            <label class="account-choice">
              <input
                type="radio"
                class="account-radio"
                name="active-account"
                checked={snapshot.config.active_id === account.id}
                disabled={busy}
                onchange={() => command('select_account', { id: account.id })}
              />
              <span class="row-copy">
                <span class="row-title">
                  <strong>{account.name || account.username}</strong>
                  {#if account.name && account.name !== account.username}
                    <span class="row-sub mono">{account.username}</span>
                  {/if}
                </span>
                {#if account.bypass || account.bind.ip || account.bind.interface || account.acid !== '1'}
                  <span class="account-meta-pills">
                    {#if account.bypass}<span class="pill pill-accent">Bypass</span>{/if}
                    {#if account.bind.ip || account.bind.interface}<span class="pill">{$t('指定出口', 'Custom bind')}</span>{/if}
                    {#if account.acid !== '1'}<span class="pill">AC {account.acid}</span>{/if}
                  </span>
                {/if}
              </span>
            </label>
            <div class="actions">
              <button type="button" class="btn btn-ghost btn-sm" disabled={busy} onclick={() => { editor = account; }}>
                <Icon name="edit" size={14} />
                <span>{$t('编辑', 'Edit')}</span>
              </button>
              <button type="button" class="btn btn-danger-ghost btn-sm" disabled={busy} onclick={() => deleteAccount(account)}>
                <Icon name="trash" size={14} />
                <span>{$t('删除', 'Delete')}</span>
              </button>
            </div>
          </div>
        {/each}
      {:else}
        <p class="empty-row">{$t('尚未添加校园网账号，点击右上角「添加账号」开始配置', 'No accounts configured yet')}</p>
      {/if}
    </div>
  </section>

  {#if snapshot?.desktop}
    <section class="section-block">
      <div class="section-label-row">
        <h2>{$t('CLI 配置同步', 'CLI config sync')}</h2>
      </div>
      <div class="group">
        <div class="row">
          <div class="row-copy">
            <span class="row-title">{$t('CLI 配置文件', 'CLI config file')}</span>
            <span class="row-sub">{$t('与命令行工具 nwafu-srun 互通账号和认证配置', 'Import from or export to the nwafu-srun CLI config')}</span>
          </div>
          <div class="row-control actions">
            <button type="button" class="btn btn-secondary btn-sm" disabled={!snapshot.can_import || busy} onclick={() => command('import_cli')}>
              <Icon name="download" size={14} />
              <span>{$t('导入', 'Import')}</span>
            </button>
            <button type="button" class="btn btn-secondary btn-sm" disabled={!snapshot.config.active_id || busy} onclick={exportCLI}>
              <Icon name="upload" size={14} />
              <span>{$t('导出', 'Export')}</span>
            </button>
          </div>
        </div>

        {#if draft}
          <label class="row row-click">
            <span class="row-copy">
              <span class="row-title">{$t('修改账号后自动同步 CLI 配置', 'Auto-sync active account to CLI')}</span>
              <span class="row-sub">{$t('保存或切换账号时自动更新本机 CLI 配置文件', 'Automatically update local CLI config when accounts change')}</span>
            </span>
            <span class="row-control">
              <input
                class="switch"
                type="checkbox"
                role="switch"
                checked={draft.auto_sync_cli}
                disabled={busy}
                onchange={(event) => persist({ auto_sync_cli: event.currentTarget.checked })}
              />
            </span>
          </label>
        {/if}
      </div>
    </section>
  {/if}
{:else if draft && activeTab === 'connection'}
  <section class="section-block">
    <div class="section-label-row">
      <h2>{$t('认证与保活开关', 'Authentication & keep-alive')}</h2>
    </div>
    <div class="group">
      <label class="row row-click">
        <span class="row-copy">
          <span class="row-title">{$t('打开应用时自动认证', 'Authenticate on open')}</span>
          <span class="row-sub">{$t('启动或切回应用时，若已连入校园网则自动完成一次认证', 'Sign in once on launch/resume when connected to campus network')}</span>
        </span>
        <span class="row-control">
          <input
            class="switch"
            type="checkbox"
            role="switch"
            checked={draft.authenticate_on_open}
            disabled={busy}
            onchange={(event) => persist({ authenticate_on_open: event.currentTarget.checked })}
          />
        </span>
      </label>

      <label class="row row-click">
        <span class="row-copy">
          <span class="row-title">{$t('保持在线（后台保活）', 'Keep connected')}</span>
          <span class="row-sub">{$t('按下方事件与轮询规则自动监测并在掉线时重连', 'Monitor status and reconnect automatically using the rules below')}</span>
        </span>
        <span class="row-control">
          <input
            class="switch"
            type="checkbox"
            role="switch"
            checked={draft.keep_alive}
            disabled={busy}
            onchange={(event) => persist({ keep_alive: event.currentTarget.checked })}
          />
        </span>
      </label>
    </div>
  </section>

  <section class="section-block">
    <div class="section-label-row">
      <h2>
        <span>{$t('保活触发与策略', 'Keep-alive triggers & policy')}</span>
        {#if !draft.keep_alive}
          <span class="pill">{$t('需开启「保持在线」后生效', 'Requires Keep connected')}</span>
        {/if}
      </h2>
    </div>
    <div class="group" class:is-dimmed={!draft.keep_alive}>
      <label class="row row-click">
        <span class="row-copy">
          <span class="row-title">{$t('网络切换时立即检测', 'Check on network change')}</span>
        </span>
        <span class="row-control">
          <input
            class="switch"
            type="checkbox"
            role="switch"
            checked={draft.network_trigger}
            disabled={busy}
            onchange={(event) => persist({ network_trigger: event.currentTarget.checked })}
          />
        </span>
      </label>

      {#if snapshot?.desktop}
        <label class="row row-click">
          <span class="row-copy">
            <span class="row-title">{$t('休眠唤醒时立即检测', 'Check on wake from sleep')}</span>
          </span>
          <span class="row-control">
            <input
              class="switch"
              type="checkbox"
              role="switch"
              checked={draft.wake_trigger}
              disabled={busy}
              onchange={(event) => persist({ wake_trigger: event.currentTarget.checked })}
            />
          </span>
        </label>
      {/if}

      <label class="row row-click">
        <span class="row-copy">
          <span class="row-title">{$t('手动断开后暂停保活', 'Pause keep-alive after manual disconnect')}</span>
        </span>
        <span class="row-control">
          <input
            class="switch"
            type="checkbox"
            role="switch"
            checked={draft.pause_on_logout}
            disabled={busy}
            onchange={(event) => persist({ pause_on_logout: event.currentTarget.checked })}
          />
        </span>
      </label>

      <div class="row">
        <div class="row-copy">
          <span class="row-title">{$t('轮询间隔', 'Poll interval')}</span>
        </div>
        <div class="row-control">
          <select
            aria-label={$t('轮询间隔', 'Poll interval')}
            value={draft.poll_secs}
            disabled={busy}
            onchange={(event) => persist({ poll_secs: Number(event.currentTarget.value) })}
          >
            <option value={0}>{$t('仅事件触发', 'Events only')}</option>
            <option value={15}>{$t('15 秒', '15 seconds')}</option>
            <option value={30}>{$t('30 秒', '30 seconds')}</option>
            <option value={60}>{$t('60 秒', '60 seconds')}</option>
            <option value={180}>{$t('3 分钟', '3 minutes')}</option>
            <option value={300}>{$t('5 分钟', '5 minutes')}</option>
            <option value={600}>{$t('10 分钟', '10 minutes')}</option>
            {#if ![0, 15, 30, 60, 180, 300, 600].includes(draft.poll_secs)}
              <option value={draft.poll_secs}>{draft.poll_secs} {$t('秒', 's')}</option>
            {/if}
          </select>
        </div>
      </div>

      <div class="row">
        <div class="row-copy">
          <span class="row-title">{$t('失败重试次数', 'Retry limit')}</span>
        </div>
        <div class="row-control">
          <input
            class="num-input"
            type="number"
            aria-label={$t('失败重试次数', 'Retry limit')}
            min="0"
            max="10"
            step="1"
            disabled={busy}
            bind:value={retriesInput}
            onchange={commitRetries}
            onblur={commitRetries}
          />
          <span class="unit">{$t('次', 'x')}</span>
        </div>
      </div>

      <div class="row">
        <div class="row-copy">
          <span class="row-title">{$t('校外网络行为', 'Off-campus behavior')}</span>
        </div>
        <div class="row-control">
          <select
            aria-label={$t('校外网络行为', 'Off-campus behavior')}
            value={draft.off_campus}
            disabled={busy}
            onchange={(event) => persist({ off_campus: event.currentTarget.value as Settings['off_campus'] })}
          >
            <option value="idle">{$t('自动休眠（切网恢复）', 'Sleep until network change')}</option>
            <option value="slow">{$t('低频慢探（每 5 分钟）', 'Slow check every 5 min')}</option>
            <option value="poll">{$t('保持常规轮询', 'Keep regular polling')}</option>
          </select>
        </div>
      </div>
    </div>
  </section>
{:else if draft && activeTab === 'guard'}
  <section class="section-block">
    <div class="section-label-row">
      <h2>{$t('余额显示与保护', 'Balance display & guard')}</h2>
    </div>
    <div class="group">
      <div class="row">
        <div class="row-copy">
          <span class="row-title">{$t('余额显示', 'Balance display')}</span>
          <span class="row-sub">
            {$t(
              '智能模式会自动为 0 元免费套餐与运营商账号隐藏余额（含侧栏与托盘）',
              'Auto hides balance across the app and tray for 0-yuan free and carrier plans'
            )}
          </span>
        </div>
        <div class="row-control">
          <div class="segmented segmented-sm" role="radiogroup" aria-label={$t('余额显示', 'Balance display')}>
            {#each balanceDisplayOptions as option}
              <button
                type="button"
                role="radio"
                aria-checked={draft.balance_display === option.id}
                class:active={draft.balance_display === option.id}
                disabled={busy}
                onclick={() => persist({ balance_display: option.id })}
              >
                {$t(option.zh, option.en)}
              </button>
            {/each}
          </div>
        </div>
      </div>

      <div class="row">
        <div class="row-copy">
          <span class="row-title">{$t('低余额阈值', 'Low balance threshold')}</span>
          <span class="row-sub">
            {$t(
              '默认关闭（运营商不扣费套餐及免费教职工账号无需开启）；按量计费账号可点下方快捷阈值启用',
              'Off by default (not needed for carrier or free faculty plans); pick a preset below for pay-as-you-go accounts'
            )}
          </span>
          <div class="preset-chips" role="group" aria-label={$t('快速设置低余额阈值', 'Quick balance threshold presets')}>
            {#each balancePresets as preset}
              <button
                type="button"
                class="chip"
                class:chip-active={draft.low_balance === preset.value}
                disabled={busy}
                onclick={() => applyBalancePreset(preset.value)}
              >
                {$t(preset.zh, preset.en)}
              </button>
            {/each}
          </div>
        </div>
        <div class="row-control">
          <input
            class="num-input"
            type="number"
            aria-label={$t('低余额阈值（元）', 'Low balance threshold (CNY)')}
            min="0"
            step="0.01"
            placeholder={$t('关闭', 'Off')}
            disabled={busy}
            bind:value={lowBalanceInput}
            onchange={commitLowBalance}
            onblur={commitLowBalance}
          />
          <span class="unit">{$t('元', 'CNY')}</span>
        </div>
      </div>

      <label class="row row-click">
        <span class="row-copy">
          <span class="row-title">{$t('低于阈值时自动断开网络', 'Auto-disconnect below threshold')}</span>
          <span class="row-sub">
            {#if draft.low_balance === null}
              {$t('请先在上方填写低余额阈值后开启', 'Set a balance threshold above to enable')}
            {:else}
              {$t('检测到余额低于阈值时自动下线并暂停保活（持续监控需开启「保持在线」）', 'Disconnect and pause keep-alive when balance drops below threshold (enable Keep connected for continuous polling)')}
            {/if}
          </span>
        </span>
        <span class="row-control">
          <input
            class="switch"
            type="checkbox"
            role="switch"
            checked={draft.disconnect_on_low_balance}
            disabled={busy || draft.low_balance === null}
            onchange={(event) => persist({ disconnect_on_low_balance: event.currentTarget.checked })}
          />
        </span>
      </label>
    </div>
  </section>

  <section class="section-block">
    <div class="section-label-row">
      <h2>{$t('系统通知', 'Notifications')}</h2>
    </div>
    <div class="group">
      <div class="row">
        <div class="row-copy">
          <span class="row-title">{$t('系统通知级别', 'Notification level')}</span>
          <span class="row-sub">{$t('控制校园网状态变化与余额预警的系统推送提醒', 'Control system alerts for status changes and low balance warnings')}</span>
        </div>
        <div class="row-control">
          <select
            aria-label={$t('系统通知级别', 'Notification level')}
            value={draft.notification}
            disabled={busy}
            onchange={(event) => persist({ notification: event.currentTarget.value as Settings['notification'] })}
          >
            <option value="important">{$t('仅重要异常与余额预警', 'Important alerts only')}</option>
            <option value="all">{$t('全部状态变化', 'All status changes')}</option>
            <option value="off">{$t('完全静音', 'Silent')}</option>
          </select>
        </div>
      </div>
    </div>
  </section>
{:else if draft && activeTab === 'general'}
  <section class="section-block">
    <div class="section-label-row">
      <h2>{$t('外观与语言', 'Appearance & language')}</h2>
    </div>
    <div class="group">
      <div class="row">
        <div class="row-copy">
          <span class="row-title">{$t('主题模式', 'Theme')}</span>
        </div>
        <div class="row-control">
          <div class="segmented segmented-sm" role="radiogroup" aria-label={$t('主题模式', 'Theme')}>
            {#each themeOptions as option}
              <button
                type="button"
                role="radio"
                aria-checked={draft.theme === option.id}
                class:active={draft.theme === option.id}
                disabled={busy}
                onclick={() => persist({ theme: option.id })}
              >
                <Icon name={option.icon} size={13} />
                <span>{$t(option.zh, option.en)}</span>
              </button>
            {/each}
          </div>
        </div>
      </div>

      <div class="row">
        <div class="row-copy">
          <span class="row-title">{$t('界面语言', 'Language')}</span>
        </div>
        <div class="row-control">
          <div class="segmented segmented-sm" role="radiogroup" aria-label={$t('界面语言', 'Language')}>
            <button
              type="button"
              role="radio"
              aria-checked={draft.locale === 'zh-CN'}
              class:active={draft.locale === 'zh-CN'}
              disabled={busy}
              onclick={() => persist({ locale: 'zh-CN' })}
            >
              简体中文
            </button>
            <button
              type="button"
              role="radio"
              aria-checked={draft.locale === 'en'}
              class:active={draft.locale === 'en'}
              disabled={busy}
              onclick={() => persist({ locale: 'en' })}
            >
              English
            </button>
          </div>
        </div>
      </div>
    </div>
  </section>

  {#if snapshot?.desktop}
    <section class="section-block">
      <div class="section-label-row">
        <h2>{$t('系统与托盘', 'System & tray')}</h2>
      </div>
      <div class="group">
        <label class="row row-click">
          <span class="row-copy">
            <span class="row-title">{$t('开机自动启动', 'Launch at login')}</span>
          </span>
          <span class="row-control">
            <input
              class="switch"
              type="checkbox"
              role="switch"
              checked={draft.autostart}
              disabled={busy}
              onchange={(event) => persist({ autostart: event.currentTarget.checked })}
            />
          </span>
        </label>

        <label class="row row-click">
          <span class="row-copy">
            <span class="row-title">{$t('开机静默启动到托盘', 'Start hidden in tray')}</span>
            {#if isMacDesktop}
              <span class="row-sub">{$t('登录时不显示主窗口与 Dock 图标，仅在菜单栏运行', 'Runs in the menu bar at login without showing a Dock icon')}</span>
            {/if}
          </span>
          <span class="row-control">
            <input
              class="switch"
              type="checkbox"
              role="switch"
              checked={draft.start_hidden}
              disabled={busy}
              onchange={(event) => persist({ start_hidden: event.currentTarget.checked })}
            />
          </span>
        </label>

        <label class="row row-click">
          <span class="row-copy">
            <span class="row-title">
              {isMacDesktop ? $t('关闭窗口后隐藏到菜单栏', 'Close window to menu bar') : $t('关闭窗口后最小化到托盘', 'Close window to tray')}
            </span>
            <span class="row-sub">
              {#if isMacDesktop}
                {$t('隐藏 Dock 图标并释放界面内存，仅保留顶部菜单栏保活（退出请从菜单栏选择或按 ⌘Q）', 'Hides the Dock icon and frees UI memory while staying active in the menu bar')}
              {:else}
                {$t('释放界面内存，仅保留轻量保活内核在托盘后台运行', 'Frees UI memory while keeping the lightweight daemon in the tray')}
              {/if}
            </span>
          </span>
          <span class="row-control">
            <input
              class="switch"
              type="checkbox"
              role="switch"
              checked={draft.close_to_tray}
              disabled={busy}
              onchange={(event) => persist({ close_to_tray: event.currentTarget.checked })}
            />
          </span>
        </label>
      </div>
    </section>
  {:else}
    <section class="section-block">
      <div class="section-label-row">
        <h2>{$t('快捷方式与自动化', 'Shortcuts & automation')}</h2>
      </div>
      <div class="group">
        <div class="guide-body">
          {#if isIOS}
            <p>
              {$t(
                'iOS 自动化：在系统「快捷指令 → 自动化 → 无线局域网」中选择校园网 Wi-Fi，添加「打开 URL」操作并填入下方链接，即可在连入校园网时自动触发认证。',
                'iOS Automation: In Apple Shortcuts → Automation → Wi-Fi, choose your campus Wi-Fi and add an "Open URL" action with the link below.'
              )}
            </p>
          {:else if isAndroid}
            <p>
              {$t(
                'Android 快捷磁贴：下拉系统控制中心，点击编辑并添加「校园网」快捷磁贴，即可一键连接或断开；也可配合自动化应用调用下方 URL Scheme。',
                'Android Quick Settings Tile: Pull down Quick Settings, add the NWAFU Srun tile for one-tap connect/disconnect, or trigger the URL schemes below.'
              )}
            </p>
          {/if}

          <div class="scheme-chips" role="group" aria-label={$t('点击复制 URL Scheme', 'Click to copy URL Scheme')}>
            {#each urlSchemes as item}
              <button
                type="button"
                class="chip"
                class:chip-active={copiedScheme === item.id}
                onclick={() => copyScheme(item.id, item.url)}
              >
                <Icon name={copiedScheme === item.id ? 'check' : 'link'} size={13} />
                <span class="mono">{item.url}</span>
                {#if copiedScheme === item.id}
                  <span>{$t('已复制', 'Copied')}</span>
                {/if}
              </button>
            {/each}
          </div>
        </div>
      </div>
    </section>
  {/if}
{:else if draft && activeTab === 'advanced'}
  {#if advancedError}
    <div class="inline-notice inline-notice-danger" role="alert">
      <Icon name="alert" size={15} />
      <span>{advancedError}</span>
    </div>
  {/if}

  <section class="section-block">
    <div class="section-label-row">
      <h2>{$t('自定义服务端点', 'Custom endpoints')}</h2>
    </div>
    <div class="group">
      <div class="row">
        <div class="row-copy">
          <label class="row-title" for="adv-portal-url">{$t('Portal 地址', 'Portal URL')}</label>
          <span class="row-sub">{$t('留空使用西农默认门户与回退 IP', 'Leave blank for default NWAFU portal & fallback IP')}</span>
        </div>
        <div class="row-control">
          <input
            id="adv-portal-url"
            type="url"
            class="text-input mono"
            placeholder={$t('默认 https://portal.nwafu.edu.cn', 'Default https://portal.nwafu.edu.cn')}
            disabled={busy}
            spellcheck="false"
            autocomplete="off"
            bind:value={portalUrlInput}
            onchange={commitPortalUrl}
            onblur={commitPortalUrl}
            onkeydown={(event) => onEnterCommit(event, commitPortalUrl)}
          />
        </div>
      </div>

      <div class="row">
        <div class="row-copy">
          <label class="row-title" for="adv-service-url">{$t('自服务地址', 'Self-service URL')}</label>
          <span class="row-sub">{$t('留空使用西农默认自服务门户与回退 IP', 'Leave blank for default NWAFU self-service & fallback IP')}</span>
        </div>
        <div class="row-control">
          <input
            id="adv-service-url"
            type="url"
            class="text-input mono"
            placeholder={$t('默认 https://service.nwafu.edu.cn', 'Default https://service.nwafu.edu.cn')}
            disabled={busy}
            spellcheck="false"
            autocomplete="off"
            bind:value={selfserviceUrlInput}
            onchange={commitSelfserviceUrl}
            onblur={commitSelfserviceUrl}
            onkeydown={(event) => onEnterCommit(event, commitSelfserviceUrl)}
          />
        </div>
      </div>

      <div class="row">
        <div class="row-copy">
          <label class="row-title" for="adv-campus-dns">{$t('自定义校园 DNS', 'Custom campus DNS')}</label>
          <span class="row-sub">{$t('逗号分隔最多 4 个 IPv4 地址，留空使用西农默认 DNS', 'Up to 4 comma-separated IPv4s; blank for NWAFU default')}</span>
        </div>
        <div class="row-control">
          <input
            id="adv-campus-dns"
            type="text"
            class="text-input mono"
            placeholder={$t('默认 210.27.82.101, 210.27.82.102', 'Default 210.27.82.101, 210.27.82.102')}
            disabled={busy}
            spellcheck="false"
            autocomplete="off"
            bind:value={campusDnsInput}
            onchange={commitCampusDns}
            onblur={commitCampusDns}
            onkeydown={(event) => onEnterCommit(event, commitCampusDns)}
          />
        </div>
      </div>
    </div>
  </section>

  <section class="section-block">
    <div class="section-label-row">
      <h2>{$t('网络与认证参数', 'Network & auth parameters')}</h2>
    </div>
    <div class="group">
      <div class="row">
        <div class="row-copy">
          <label class="row-title" for="adv-timeout">{$t('请求超时', 'Request timeout')}</label>
          <span class="row-sub">{$t('门户与自服务单次请求超时时间（3–60 秒）', 'Timeout per portal or self-service request (3–60s)')}</span>
        </div>
        <div class="row-control">
          <input
            id="adv-timeout"
            class="num-input"
            type="number"
            min="3"
            max="60"
            step="1"
            disabled={busy}
            bind:value={timeoutInput}
            onchange={commitTimeout}
            onblur={commitTimeout}
            onkeydown={(event) => onEnterCommit(event, commitTimeout)}
          />
          <span class="unit">{$t('秒', 's')}</span>
        </div>
      </div>

      <label class="row row-click">
        <span class="row-copy">
          <span class="row-title">{$t('绕过系统代理直连', 'Bypass system proxy')}</span>
          <span class="row-sub">{$t('默认开启，避免代理软件干扰校园网认证与自服务访问', 'Enabled by default to keep proxy software from interfering with portal auth')}</span>
        </span>
        <span class="row-control">
          <input
            class="switch"
            type="checkbox"
            role="switch"
            checked={draft.bypass_system_proxy}
            disabled={busy}
            onchange={(event) => persist({ bypass_system_proxy: event.currentTarget.checked }, true)}
          />
        </span>
      </label>

      <div class="row">
        <div class="row-copy">
          <label class="row-title" for="adv-mac-remark">{$t('无感知认证设备备注', 'MAC-Auth device remark')}</label>
          <span class="row-sub">{$t('绑定本机 MAC 时写入的备注（最多 32 字，留空自动使用本机主机名）', 'Remark saved when binding this device MAC (max 32 chars; empty uses device hostname)')}</span>
        </div>
        <div class="row-control">
          <input
            id="adv-mac-remark"
            type="text"
            class="text-input"
            maxlength="32"
            placeholder={snapshot?.device_name ? $t(`自动（${snapshot.device_name}）`, `Auto (${snapshot.device_name})`) : $t('自动使用本机设备名', 'Auto device hostname')}
            disabled={busy}
            autocomplete="off"
            bind:value={macRemarkInput}
            onchange={commitMacRemark}
            onblur={commitMacRemark}
            onkeydown={(event) => onEnterCommit(event, commitMacRemark)}
          />
        </div>
      </div>

      {#if isMacDesktop}
        <div class="row">
          <div class="row-copy">
            <span class="row-title">{$t('菜单栏显示内容', 'Menu bar display')}</span>
            <span class="row-sub">{$t('控制 macOS 顶部菜单栏图标旁展示的实时信息', 'Choose live info shown next to the macOS menu bar icon')}</span>
          </div>
          <div class="row-control">
            <div class="segmented segmented-sm" role="radiogroup" aria-label={$t('菜单栏显示内容', 'Menu bar display')}>
              {#each trayDisplayOptions as option}
                <button
                  type="button"
                  role="radio"
                  aria-checked={draft.tray_display === option.id}
                  class:active={draft.tray_display === option.id}
                  disabled={busy}
                  onclick={() => persist({ tray_display: option.id }, true)}
                >
                  {$t(option.zh, option.en)}
                </button>
              {/each}
            </div>
          </div>
        </div>
      {/if}

      <div class="group-footer">
        <button
          type="button"
          class="btn btn-secondary btn-sm"
          disabled={busy || !hasCustomAdvanced}
          onclick={resetAdvancedDefaults}
        >
          <Icon name="refresh" size={14} />
          <span>{$t('恢复高级默认', 'Reset advanced defaults')}</span>
        </button>
      </div>
    </div>
  </section>
{/if}

{#if editor !== undefined}
  <AccountEditor account={editor} onclose={() => { editor = undefined; }} />
{/if}

{#if confirmation}
  <Confirm
    title={confirmation.title}
    detail={confirmation.detail}
    confirmLabel={confirmation.confirmLabel}
    tone={confirmation.tone ?? 'danger'}
    oncancel={() => { confirmation = null; }}
    onconfirm={() => {
      const action = confirmation?.action;
      confirmation = null;
      action?.();
    }}
  />
{/if}

<span class="sr-only" role="status">
  {savedFlag ? $t('已自动保存', 'Saved') : copiedScheme ? $t('已复制', 'Copied') : ''}
</span>
