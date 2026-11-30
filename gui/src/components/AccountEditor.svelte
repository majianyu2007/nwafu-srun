<script lang="ts">
  import { untrack } from 'svelte';
  import { command, runtime } from '../lib/runtime';
  import { t } from '../lib/i18n';
  import type { Account } from '../lib/types';

  let { account, onclose }: { account: Account | null; onclose: () => void } = $props();
  let draft = $state<Account>(
    untrack(() =>
      account
        ? { ...account, bind: { ...account.bind } }
        : { id: '', name: '', username: '', acid: '1', force: false, logout_mode: 'portal', bind: { ip: '', interface: '' } }
    )
  );
  let password = $state('');
  let dialog = $state<HTMLDialogElement>();
  const saving = $derived($runtime.pending.includes('save_account'));

  $effect(() => { dialog?.showModal(); });

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const result = await command('save_account', { account: draft, password: password || null });
    if (result.ok) {
      password = '';
      onclose();
    }
  }
</script>

<dialog
  bind:this={dialog}
  class="modal account-modal"
  aria-labelledby="account-title"
  oncancel={(event) => {
    event.preventDefault();
    if (!saving) onclose();
  }}
>
  <h2 id="account-title">{account ? $t('编辑账号', 'Edit account') : $t('添加账号', 'Add account')}</h2>
  <form onsubmit={save}>
    <fieldset disabled={saving} class="form-grid">
      <label class="field">
        <span>{$t('备注名称', 'Label')}</span>
        <input bind:value={draft.name} placeholder={$t('如：主力校园网', 'e.g. Campus')} autocomplete="off" />
      </label>
      <label class="field">
        <span>{$t('学号 / 用户名', 'Username')}</span>
        <input bind:value={draft.username} required autocomplete="username" autocapitalize="none" spellcheck="false" />
      </label>
      <label class="field full-width">
        <span>{account ? $t('新密码（留空保持不变）', 'New password (optional)') : $t('密码', 'Password')}</span>
        <input
          type="password"
          bind:value={password}
          required={!account}
          autocomplete={account ? 'new-password' : 'current-password'}
        />
      </label>
      <label class="field">
        <span>AC ID</span>
        <input bind:value={draft.acid} required inputmode="numeric" pattern="[0-9]+" />
      </label>
      <label class="field">
        <span>{$t('注销方式', 'Logout mode')}</span>
        <select bind:value={draft.logout_mode}>
          <option value="portal">Portal</option>
          <option value="selfservice">{$t('自服务下线', 'Self-service')}</option>
        </select>
      </label>
      <label class="field">
        <span>{$t('绑定源 IP（可选）', 'Bind IP (optional)')}</span>
        <input bind:value={draft.bind.ip} placeholder="10.130.x.x" autocomplete="off" spellcheck="false" />
      </label>
      <label class="field">
        <span>{$t('出口接口（可选）', 'Bind interface (optional)')}</span>
        <input bind:value={draft.bind.interface} placeholder="eth0" autocomplete="off" spellcheck="false" />
      </label>
      <label class="modal-toggle full-width">
        <span>{$t('手动登录前先注销旧会话', 'Logout before manual login')}</span>
        <input class="switch" type="checkbox" role="switch" bind:checked={draft.force} />
      </label>
    </fieldset>
    {#if $runtime.error}<p class="error" role="alert">{$runtime.error}</p>{/if}
    <div class="actions modal-actions">
      <button type="button" disabled={saving} onclick={onclose}>{$t('取消', 'Cancel')}</button>
      <button class="primary" disabled={saving}>{saving ? $t('保存中…', 'Saving…') : $t('保存', 'Save')}</button>
    </div>
  </form>
</dialog>
