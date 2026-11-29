<script lang="ts">
  import { untrack } from 'svelte';
  import { command, runtime } from '../lib/runtime';
  import { t } from '../lib/i18n';
  import type { Account } from '../lib/types';
  let { account, onclose }: { account: Account | null; onclose: () => void } = $props();
  let draft = $state<Account>(untrack(() => account ? { ...account, bind: { ...account.bind } } : {
    id: '', name: '', username: '', acid: '1', force: false, logout_mode: 'portal', bind: { ip: '', interface: '' },
  }));
  let password = $state('');
  let dialog = $state<HTMLDialogElement>();
  const saving = $derived($runtime.pending.includes('save_account'));
  $effect(() => { dialog?.showModal(); });
  async function save(event: SubmitEvent) {
    event.preventDefault();
    const result = await command('save_account', { account: draft, password: password || null });
    if (result.ok) { password = ''; onclose(); }
  }
</script>

<dialog bind:this={dialog} class="modal account-modal" aria-labelledby="account-title" oncancel={(event) => { event.preventDefault(); if (!saving) onclose(); }}>
  <h2 id="account-title">{account ? $t('编辑账号', 'Edit account') : $t('添加账号', 'Add account')}</h2>
  <form onsubmit={save}>
    <fieldset disabled={saving} class="form-grid">
      <label class="field"><span>{$t('名称', 'Name')}</span><input bind:value={draft.name} autocomplete="off" /></label>
      <label class="field"><span>{$t('用户名', 'Username')}</span><input bind:value={draft.username} required autocomplete="username" autocapitalize="none" spellcheck="false" /></label>
      <label class="field full-width"><span>{account ? $t('新密码', 'New password') : $t('密码', 'Password')}</span><input type="password" bind:value={password} required={!account} autocomplete={account ? 'new-password' : 'current-password'} /></label>
      <label class="field"><span>AC ID</span><input bind:value={draft.acid} required inputmode="numeric" pattern="[0-9]+" /></label>
      <label class="field"><span>{$t('退出方式', 'Logout mode')}</span><select bind:value={draft.logout_mode}><option value="portal">Portal</option><option value="selfservice">{$t('自助服务', 'Self-service')}</option></select></label>
      <label class="field"><span>{$t('源 IP', 'Source IP')}</span><input bind:value={draft.bind.ip} autocomplete="off" spellcheck="false" /></label>
      <label class="field"><span>{$t('网络接口', 'Network interface')}</span><input bind:value={draft.bind.interface} autocomplete="off" spellcheck="false" /></label>
      <label class="toggle full-width"><span>{$t('登录前断开连接', 'Disconnect before login')}</span><input type="checkbox" role="switch" bind:checked={draft.force} /></label>
    </fieldset>
    {#if $runtime.error}<p class="error" role="alert">{$runtime.error}</p>{/if}
    <div class="actions modal-actions"><button type="button" disabled={saving} onclick={onclose}>{$t('取消', 'Cancel')}</button><button class="primary" disabled={saving}>{saving ? $t('正在保存', 'Saving') : $t('保存', 'Save')}</button></div>
  </form>
</dialog>
