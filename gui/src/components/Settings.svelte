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
  const busy = $derived($runtime.pending.some((name) => ['save_settings', 'import_cli', 'export_cli', 'delete_account', 'select_account'].includes(name)));
  $effect(() => { if (snapshot && !dirty) draft = { ...snapshot.config.settings }; });

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!draft) return;
    const result = await command('save_settings', { settings: { ...draft, low_balance: draft.low_balance ?? null } });
    if (result.ok) dirty = false;
  }
  function deleteAccount(account: Account) {
    confirmation = { title: $t(`删除账号 ${account.name || account.username}？`, `Delete account ${account.name || account.username}?`), action: () => { void command('delete_account', { id: account.id }); } };
  }
  function exportCLI() {
    confirmation = { title: $t('导出到 CLI 配置？', 'Export to CLI configuration?'), detail: $t('配置文件将包含明文密码。', 'The configuration file will contain a plaintext password.'), action: () => { void command('export_cli'); } };
  }
</script>

<section class="settings-section first-section">
  <div class="section-heading"><h2>{$t('账号', 'Accounts')}</h2><button disabled={!snapshot || busy} onclick={() => { editor = null; }}>{$t('添加账号', 'Add account')}</button></div>
  {#if snapshot?.config.accounts.length}
    <ul class="account-list">{#each snapshot.config.accounts as account (account.id)}
      <li><label class="account-choice"><input type="radio" name="active-account" checked={snapshot.config.active_id === account.id} disabled={busy} onchange={() => command('select_account', { id: account.id })} /><span><strong>{account.name || account.username}</strong>{#if account.name && account.name !== account.username}<span>{account.username}</span>{/if}</span></label><div class="actions"><button class="plain" disabled={busy} onclick={() => { editor = account; }}>{$t('编辑', 'Edit')}</button><button class="plain danger-text" disabled={busy} onclick={() => deleteAccount(account)}>{$t('删除', 'Delete')}</button></div></li>
    {/each}</ul>
  {:else}<p class="empty">{$t('尚未添加账号', 'No accounts')}</p>{/if}
  {#if snapshot?.desktop}<div class="actions"><button disabled={!snapshot.can_import || busy || dirty} onclick={() => command('import_cli')}>{$t('导入 CLI 配置', 'Import CLI configuration')}</button><button disabled={!snapshot.config.active_id || busy} onclick={exportCLI}>{$t('导出 CLI 配置', 'Export CLI configuration')}</button></div>{/if}
</section>

{#if draft}
  <form class="settings-form" onsubmit={save} oninput={() => { dirty = true; }} onchange={() => { dirty = true; }}>
    <fieldset disabled={busy}>
      <section class="settings-section">
        <h2>{$t('连接', 'Connection')}</h2>
        <label class="toggle"><span>{$t('打开应用时认证', 'Authenticate on open')}</span><input type="checkbox" role="switch" bind:checked={draft.authenticate_on_open} /></label>
        <label class="toggle"><span>{$t('保持在线', 'Keep connected')}</span><input type="checkbox" role="switch" bind:checked={draft.keep_alive} /></label>
        <label class="toggle"><span>{$t('网络变化时检测', 'Check on network change')}</span><input type="checkbox" role="switch" bind:checked={draft.network_trigger} /></label>
        <label class="toggle"><span>{$t('唤醒时检测', 'Check on wake')}</span><input type="checkbox" role="switch" bind:checked={draft.wake_trigger} /></label>
        <label class="toggle"><span>{$t('手动断开后暂停保活', 'Pause keepalive after disconnect')}</span><input type="checkbox" role="switch" bind:checked={draft.pause_on_logout} /></label>
        <div class="form-grid settings-fields">
          <label class="field"><span>{$t('检测间隔（秒）', 'Check interval (seconds)')}</span><select bind:value={draft.poll_secs}><option value={0}>{$t('仅事件触发', 'Events only')}</option>{#each [15, 30, 60, 180, 300, 600] as seconds}<option value={seconds}>{seconds}</option>{/each}{#if ![0, 15, 30, 60, 180, 300, 600].includes(draft.poll_secs)}<option value={draft.poll_secs}>{draft.poll_secs}</option>{/if}</select></label>
          <label class="field"><span>{$t('重试次数', 'Retry limit')}</span><input type="number" min="0" max="10" step="1" required bind:value={draft.retries} /></label>
          <label class="field"><span>{$t('校外行为', 'Off-campus behavior')}</span><select bind:value={draft.off_campus}><option value="idle">{$t('暂停检测', 'Pause checks')}</option><option value="slow">{$t('低频检测', 'Check less often')}</option><option value="poll">{$t('继续检测', 'Keep checking')}</option></select></label>
        </div>
      </section>
      {#if snapshot?.desktop}
        <section class="settings-section">
          <h2>{$t('启动与窗口', 'Startup and window')}</h2>
          <label class="toggle"><span>{$t('开机启动', 'Launch at login')}</span><input type="checkbox" role="switch" bind:checked={draft.autostart} /></label>
          <label class="toggle"><span>{$t('启动时隐藏窗口', 'Start hidden')}</span><input type="checkbox" role="switch" bind:checked={draft.start_hidden} /></label>
          <label class="toggle"><span>{$t('关闭窗口后保留托盘', 'Close to tray')}</span><input type="checkbox" role="switch" bind:checked={draft.close_to_tray} /></label>
          <label class="toggle"><span>{$t('自动同步 CLI 配置', 'Sync CLI configuration')}</span><input type="checkbox" role="switch" bind:checked={draft.auto_sync_cli} /></label>
        </section>
      {/if}
      <section class="settings-section">
        <h2>{$t('通知', 'Notifications')}</h2>
        <div class="form-grid">
          <label class="field"><span>{$t('通知范围', 'Notify me about')}</span><select bind:value={draft.notification}><option value="important">{$t('重要事件', 'Important events')}</option><option value="all">{$t('所有事件', 'All events')}</option><option value="off">{$t('关闭', 'Nothing')}</option></select></label>
          <label class="field"><span>{$t('低余额提醒（元）', 'Low balance threshold (CNY)')}</span><input type="number" min="0" step="0.01" value={draft.low_balance ?? ''} oninput={(event) => { if (draft) draft.low_balance = event.currentTarget.value === '' ? null : event.currentTarget.valueAsNumber; }} /></label>
        </div>
      </section>
      <section class="settings-section">
        <h2>{$t('外观', 'Appearance')}</h2>
        <div class="form-grid">
          <label class="field"><span>{$t('主题', 'Theme')}</span><select bind:value={draft.theme}><option value="system">{$t('跟随系统', 'System')}</option><option value="light">{$t('浅色', 'Light')}</option><option value="dark">{$t('深色', 'Dark')}</option></select></label>
          <label class="field"><span>{$t('语言', 'Language')}</span><select bind:value={draft.locale}><option value="zh-CN">简体中文</option><option value="en">English</option></select></label>
        </div>
      </section>
    </fieldset>
    <div class="actions settings-save"><button class="primary" disabled={!dirty || busy}>{busy ? $t('正在保存', 'Saving') : $t('保存设置', 'Save settings')}</button><button type="button" disabled={!dirty || busy} onclick={() => { dirty = false; }}>{$t('撤销更改', 'Discard changes')}</button></div>
  </form>
{/if}
{#if editor !== undefined}<AccountEditor account={editor} onclose={() => { editor = undefined; }} />{/if}
{#if confirmation}<Confirm title={confirmation.title} detail={confirmation.detail} oncancel={() => { confirmation = null; }} onconfirm={() => { const action = confirmation?.action; confirmation = null; action?.(); }} />{/if}
