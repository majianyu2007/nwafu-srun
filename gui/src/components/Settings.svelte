<script lang="ts">
  import { command, runtime } from '../lib/runtime';
  import { t } from '../lib/i18n';
  import type { Account, Settings } from '../lib/types';
  import AccountEditor from './AccountEditor.svelte';
  import Confirm from './Confirm.svelte';

  let draft = $state<Settings | null>(null);
  let dirty = $state(false);
  let editor = $state<Account | null | undefined>(undefined);
  let confirmation = $state<{ title: string; detail?: string; action: () => void } | null>(null);

  const snapshot = $derived($runtime.snapshot);
  const busy = $derived(
    $runtime.pending.some((name) => ['save_settings', 'import_cli', 'export_cli', 'delete_account', 'select_account'].includes(name))
  );

  $effect(() => {
    if (snapshot && !dirty) draft = { ...snapshot.config.settings };
  });

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!draft) return;
    const result = await command('save_settings', {
      settings: { ...draft, low_balance: draft.low_balance ?? null },
    });
    if (result.ok) dirty = false;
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

<section class="settings-section first-section">
  <div class="section-heading">
    <h2>{$t('账号档案', 'Accounts')}</h2>
    <button class="btn-sm" disabled={!snapshot || busy} onclick={() => { editor = null; }}>
      {$t('添加账号', 'Add account')}
    </button>
  </div>

  {#if snapshot?.config.accounts.length}
    <ul class="account-list">
      {#each snapshot.config.accounts as account (account.id)}
        <li>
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
        </li>
      {/each}
    </ul>
  {:else}
    <p class="empty">{$t('尚未添加校园网账号', 'No accounts configured')}</p>
  {/if}

  {#if snapshot?.desktop}
    <div class="actions">
      <button class="btn-sm" disabled={!snapshot.can_import || busy || dirty} onclick={() => command('import_cli')}>
        {$t('从 CLI 配置导入', 'Import CLI config')}
      </button>
      <button class="btn-sm" disabled={!snapshot.config.active_id || busy} onclick={exportCLI}>
        {$t('同步到 CLI 配置', 'Export to CLI config')}
      </button>
    </div>
  {/if}
</section>

{#if draft}
  <form class="settings-form" onsubmit={save} oninput={() => { dirty = true; }} onchange={() => { dirty = true; }}>
    <fieldset disabled={busy}>
      <section class="settings-section">
        <h2>{$t('连接与保活策略', 'Connection and keep-alive')}</h2>
        <label class="toggle">
          <span class="toggle-copy">
            <span>{$t('打开应用时自动认证', 'Authenticate on open')}</span>
            <small>{$t('启动或切回应用时，若检测到已连入校园网则自动完成一次认证（校外自动跳过）', 'Authenticate once on launch/resume when on campus network (skipped off-campus)')}</small>
          </span>
          <input type="checkbox" role="switch" bind:checked={draft.authenticate_on_open} />
        </label>
        <label class="toggle">
          <span class="toggle-copy">
            <span>{$t('保持在线（后台保活）', 'Keep connected')}</span>
            <small>{$t('按下方事件与轮询规则自动监测状态并在掉线时重连', 'Monitor status and reconnect automatically using the rules below')}</small>
          </span>
          <input type="checkbox" role="switch" bind:checked={draft.keep_alive} />
        </label>
        <label class="toggle">
          <span>{$t('网络切换时立即检测', 'Check on network change')}</span>
          <input type="checkbox" role="switch" bind:checked={draft.network_trigger} />
        </label>
        {#if snapshot?.desktop}
          <label class="toggle">
            <span>{$t('休眠唤醒时立即检测', 'Check on wake from sleep')}</span>
            <input type="checkbox" role="switch" bind:checked={draft.wake_trigger} />
          </label>
        {/if}
        <label class="toggle">
          <span>{$t('手动断开后暂停保活', 'Pause keep-alive after manual disconnect')}</span>
          <input type="checkbox" role="switch" bind:checked={draft.pause_on_logout} />
        </label>

        <div class="form-grid settings-fields">
          <label class="field">
            <span>{$t('轮询间隔（秒）', 'Poll interval (seconds)')}</span>
            <select bind:value={draft.poll_secs}>
              <option value={0}>{$t('仅事件触发', 'Events only')}</option>
              {#each [15, 30, 60, 180, 300, 600] as seconds}
                <option value={seconds}>{seconds}</option>
              {/each}
              {#if ![0, 15, 30, 60, 180, 300, 600].includes(draft.poll_secs)}
                <option value={draft.poll_secs}>{draft.poll_secs}</option>
              {/if}
            </select>
          </label>
          <label class="field">
            <span>{$t('失败重试次数', 'Retry limit')}</span>
            <input type="number" min="0" max="10" step="1" required bind:value={draft.retries} />
          </label>
          <label class="field">
            <span>{$t('校外网络行为', 'Off-campus behavior')}</span>
            <select bind:value={draft.off_campus}>
              <option value="idle">{$t('自动休眠（切网时恢复）', 'Sleep until network change')}</option>
              <option value="slow">{$t('低频慢探（每 5 分钟）', 'Slow check every 5 min')}</option>
              <option value="poll">{$t('保持常规轮询', 'Keep regular polling')}</option>
            </select>
          </label>
        </div>
      </section>

      {#if snapshot?.desktop}
        <section class="settings-section">
          <h2>{$t('系统与托盘', 'System and tray')}</h2>
          <label class="toggle">
            <span>{$t('开机自动启动', 'Launch at login')}</span>
            <input type="checkbox" role="switch" bind:checked={draft.autostart} />
          </label>
          <label class="toggle">
            <span>{$t('开机静默启动到托盘', 'Start minimized to tray')}</span>
            <input type="checkbox" role="switch" bind:checked={draft.start_hidden} />
          </label>
          <label class="toggle">
            <span class="toggle-copy">
              <span>{$t('关闭窗口后最小化到托盘', 'Close window to tray')}</span>
              <small>{$t('释放界面内存，仅保留轻量保活内核在后台运行', 'Frees UI memory while keeping the lightweight daemon in the tray')}</small>
            </span>
            <input type="checkbox" role="switch" bind:checked={draft.close_to_tray} />
          </label>
          <label class="toggle">
            <span>{$t('修改账号后自动同步 CLI 配置', 'Auto-sync active account to CLI')}</span>
            <input type="checkbox" role="switch" bind:checked={draft.auto_sync_cli} />
          </label>
        </section>
      {:else}
        <section class="settings-section">
          <h2>{$t('快捷方式与自动化', 'Shortcuts and automation')}</h2>
          <div class="guide-list">
            <p>{$t('iOS 自动化：在系统「快捷指令 → 自动化 → 无线局域网」中选择校园网 Wi-Fi，添加操作「连接校园网」，即可在入网时自动触发认证。', 'iOS Automation: In Apple Shortcuts → Automation → Wi-Fi, select your campus network and run "Connect campus".')}</p>
            <p>{$t('Android 快捷磁贴：下拉系统控制中心添加「校园网」磁贴，一键连接或断开。', 'Android Tile: Add the NWAFU Srun tile to Quick Settings for one-tap connect/disconnect.')}</p>
            <p>{$t('URL Scheme：', 'URL Scheme: ')}<code>nwafu-srun://connect</code> · <code>nwafu-srun://logout</code></p>
          </div>
        </section>
      {/if}

      <section class="settings-section">
        <h2>{$t('通知与提醒', 'Notifications')}</h2>
        <div class="form-grid">
          <label class="field">
            <span>{$t('系统通知级别', 'Notification level')}</span>
            <select bind:value={draft.notification}>
              <option value="important">{$t('仅重要异常与余额预警', 'Important alerts only')}</option>
              <option value="all">{$t('全部状态变化', 'All status changes')}</option>
              <option value="off">{$t('完全静音', 'Silent')}</option>
            </select>
          </label>
          <label class="field">
            <span>{$t('低余额预警阈值（元）', 'Low balance threshold (CNY)')}</span>
            <input
              type="number"
              min="0"
              step="0.01"
              placeholder={$t('留空关闭', 'Empty to disable')}
              value={draft.low_balance ?? ''}
              oninput={(event) => {
                if (draft) draft.low_balance = event.currentTarget.value === '' ? null : event.currentTarget.valueAsNumber;
              }}
            />
          </label>
        </div>
      </section>

      <section class="settings-section">
        <h2>{$t('外观与语言', 'Appearance')}</h2>
        <div class="form-grid">
          <label class="field">
            <span>{$t('主题模式', 'Theme')}</span>
            <select bind:value={draft.theme}>
              <option value="system">{$t('跟随系统', 'Follow system')}</option>
              <option value="light">{$t('浅色', 'Light')}</option>
              <option value="dark">{$t('深色', 'Dark')}</option>
            </select>
          </label>
          <label class="field">
            <span>{$t('界面语言', 'Language')}</span>
            <select bind:value={draft.locale}>
              <option value="zh-CN">简体中文</option>
              <option value="en">English</option>
            </select>
          </label>
        </div>
      </section>
    </fieldset>

    {#if dirty}
      <div class="actions settings-save">
        <button class="primary" disabled={busy}>{busy ? $t('保存中…', 'Saving…') : $t('保存设置', 'Save settings')}</button>
        <button type="button" disabled={busy} onclick={() => { dirty = false; }}>{$t('撤销更改', 'Discard')}</button>
      </div>
    {/if}
  </form>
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
