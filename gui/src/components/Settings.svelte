<script lang="ts">
  import { command, runtime } from '../lib/runtime';
  import { t } from '../lib/i18n';
  import type { Account, Settings } from '../lib/types';
  import AccountEditor from './AccountEditor.svelte';
  import Confirm from './Confirm.svelte';

  let draft = $state<Settings | null>(null);
  let lowBalanceInput = $state('');
  let retriesInput = $state('3');
  let savedFlag = $state(false);
  let savedTimer: ReturnType<typeof setTimeout> | null = null;
  let editor = $state<Account | null | undefined>(undefined);
  let confirmation = $state<{ title: string; detail?: string; action: () => void } | null>(null);

  const snapshot = $derived($runtime.snapshot);
  const busy = $derived(
    $runtime.pending.some((name) => ['save_settings', 'import_cli', 'export_cli', 'delete_account', 'select_account'].includes(name))
  );
  const isMacDesktop = $derived(
    !!snapshot?.desktop && /Mac/i.test(typeof navigator !== 'undefined' ? navigator.platform || navigator.userAgent : '')
  );

  $effect(() => {
    if (snapshot) {
      draft = { ...snapshot.config.settings };
      lowBalanceInput = snapshot.config.settings.low_balance === null ? '' : String(snapshot.config.settings.low_balance);
      retriesInput = String(snapshot.config.settings.retries);
    }
  });

  function flashSaved() {
    savedFlag = true;
    if (savedTimer) clearTimeout(savedTimer);
    savedTimer = setTimeout(() => { savedFlag = false; }, 1600);
  }

  async function persist(patch: Partial<Settings>) {
    if (!draft) return;
    const next: Settings = { ...draft, ...patch };
    draft = next;
    const result = await command('save_settings', { settings: next });
    if (result.ok) {
      flashSaved();
    } else if (snapshot) {
      draft = { ...snapshot.config.settings };
      lowBalanceInput = snapshot.config.settings.low_balance === null ? '' : String(snapshot.config.settings.low_balance);
      retriesInput = String(snapshot.config.settings.retries);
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

  function deleteAccount(account: Account) {
    confirmation = {
      title: $t(`删除账号「${account.name || account.username}」？`, `Delete account "${account.name || account.username}"?`),
      action: () => { void command('delete_account', { id: account.id }); },
    };
  }

  function exportCLI() {
    confirmation = {
      title: $t('导出当前账号到 CLI 配置？', 'Export active account to CLI config?'),
      detail: $t('CLI config.json 遵循明文格式（0600 权限），将写入当前账号密码。', 'CLI config.json stores the password in plaintext with 0600 permissions.'),
      action: () => { void command('export_cli'); },
    };
  }
</script>

<section class="section-block">
  <div class="section-label-row">
    <h2>{$t('账号档案', 'Accounts')}</h2>
    <div class="actions">
      {#if savedFlag}
        <span class="saved-badge" role="status">{$t('已自动保存', 'Saved')}</span>
      {/if}
      <button class="btn-sm" disabled={!snapshot || busy} onclick={() => { editor = null; }}>
        {$t('添加账号', 'Add account')}
      </button>
    </div>
  </div>

  <div class="group">
    {#if snapshot?.config.accounts.length}
      {#each snapshot.config.accounts as account (account.id)}
        <div class="row">
          <label class="account-choice">
            <input
              type="radio"
              name="active-account"
              checked={snapshot.config.active_id === account.id}
              disabled={busy}
              onchange={() => command('select_account', { id: account.id })}
            />
            <span>
              <strong>{account.name || account.username}</strong>
              {#if account.name && account.name !== account.username}
                <span class="mono">{account.username}</span>
              {/if}
            </span>
          </label>
          <div class="actions">
            <button class="plain btn-sm" disabled={busy} onclick={() => { editor = account; }}>
              {$t('编辑', 'Edit')}
            </button>
            <button class="plain btn-sm danger-text" disabled={busy} onclick={() => deleteAccount(account)}>
              {$t('删除', 'Delete')}
            </button>
          </div>
        </div>
      {/each}
    {:else}
      <p class="empty-row">{$t('尚未添加校园网账号', 'No accounts configured')}</p>
    {/if}

    {#if snapshot?.desktop}
      <div class="group-footer">
        <button class="btn-sm" disabled={!snapshot.can_import || busy} onclick={() => command('import_cli')}>
          {$t('从 CLI 配置导入', 'Import CLI config')}
        </button>
        <button class="btn-sm" disabled={!snapshot.config.active_id || busy} onclick={exportCLI}>
          {$t('同步到 CLI 配置', 'Export to CLI config')}
        </button>
      </div>
    {/if}
  </div>
</section>

{#if draft}
  <section class="section-block">
    <div class="section-label-row">
      <h2>{$t('连接与保活', 'Connection & keep-alive')}</h2>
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
            <option value="idle">{$t('自动休眠（切网时恢复）', 'Sleep until network change')}</option>
            <option value="slow">{$t('低频慢探（每 5 分钟）', 'Slow check every 5 min')}</option>
            <option value="poll">{$t('保持常规轮询', 'Keep regular polling')}</option>
          </select>
        </div>
      </div>
    </div>
  </section>

  <section class="section-block">
    <div class="section-label-row">
      <h2>{$t('余额保护与通知', 'Balance guard & notifications')}</h2>
    </div>
    <div class="group">
      <div class="row">
        <div class="row-copy">
          <span class="row-title">{$t('低余额阈值', 'Low balance threshold')}</span>
          <span class="row-sub">{$t('留空则关闭余额提醒与低余额断网', 'Leave empty to disable balance alerts and cutoff')}</span>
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

      <div class="row">
        <div class="row-copy">
          <span class="row-title">{$t('系统通知级别', 'Notification level')}</span>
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
            <span class="row-title">{isMacDesktop ? $t('关闭窗口后隐藏到菜单栏', 'Close window to menu bar') : $t('关闭窗口后最小化到托盘', 'Close window to tray')}</span>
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

        <label class="row row-click">
          <span class="row-copy">
            <span class="row-title">{$t('修改账号后自动同步 CLI 配置', 'Auto-sync active account to CLI')}</span>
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
      </div>
    </section>
  {:else}
    <section class="section-block">
      <div class="section-label-row">
        <h2>{$t('快捷方式与自动化', 'Shortcuts & automation')}</h2>
      </div>
      <div class="group">
        <div class="guide-body">
          <p>{$t('iOS 自动化：在系统「快捷指令 → 自动化 → 无线局域网」中选择校园网 Wi-Fi，添加操作「连接校园网」，即可在入网时自动触发认证。', 'iOS Automation: In Apple Shortcuts → Automation → Wi-Fi, select your campus network and run "Connect campus".')}</p>
          <p>{$t('Android 快捷磁贴：下拉系统控制中心添加「校园网」磁贴，一键连接或断开。', 'Android Tile: Add the NWAFU Srun tile to Quick Settings for one-tap connect/disconnect.')}</p>
          <p>{$t('URL Scheme：', 'URL Scheme: ')}<code>nwafu-srun://connect</code> · <code>nwafu-srun://logout</code></p>
        </div>
      </div>
    </section>
  {/if}

  <section class="section-block">
    <div class="section-label-row">
      <h2>{$t('外观与语言', 'Appearance')}</h2>
    </div>
    <div class="group">
      <div class="row">
        <div class="row-copy">
          <span class="row-title">{$t('主题模式', 'Theme')}</span>
        </div>
        <div class="row-control">
          <select
            aria-label={$t('主题模式', 'Theme')}
            value={draft.theme}
            disabled={busy}
            onchange={(event) => persist({ theme: event.currentTarget.value as Settings['theme'] })}
          >
            <option value="system">{$t('跟随系统', 'Follow system')}</option>
            <option value="light">{$t('浅色', 'Light')}</option>
            <option value="dark">{$t('深色', 'Dark')}</option>
          </select>
        </div>
      </div>

      <div class="row">
        <div class="row-copy">
          <span class="row-title">{$t('界面语言', 'Language')}</span>
        </div>
        <div class="row-control">
          <select
            aria-label={$t('界面语言', 'Language')}
            value={draft.locale}
            disabled={busy}
            onchange={(event) => persist({ locale: event.currentTarget.value as Settings['locale'] })}
          >
            <option value="zh-CN">简体中文</option>
            <option value="en">English</option>
          </select>
        </div>
      </div>
    </div>
  </section>
{/if}

{#if editor !== undefined}<AccountEditor account={editor} onclose={() => { editor = undefined; }} />{/if}
{#if confirmation}
  <Confirm
    title={confirmation.title}
    detail={confirmation.detail}
    oncancel={() => { confirmation = null; }}
    onconfirm={() => {
      const action = confirmation?.action;
      confirmation = null;
      action?.();
    }}
  />
{/if}
