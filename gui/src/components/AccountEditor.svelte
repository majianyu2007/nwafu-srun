<script lang="ts">
  import { untrack } from 'svelte';
  import { command, runtime } from '../lib/runtime';
  import { t } from '../lib/i18n';
  import type { Account } from '../lib/types';
  import Icon from './Icon.svelte';

  let { account, onclose, onsaved }: {
    account: Account | null;
    onclose: () => void;
    onsaved?: () => void;
  } = $props();

  function hasCustomAdvanced(acc: Account | null): boolean {
    return (
      acc !== null &&
      (acc.acid !== '1' ||
        acc.logout_mode !== 'portal' ||
        !!acc.bind.ip ||
        !!acc.bind.interface ||
        acc.force ||
        acc.bypass ||
        acc.all ||
        acc.bypass_retries !== 3)
    );
  }

  let draft = $state<Account>(
    untrack(() =>
      account
        ? { ...account, bind: { ...account.bind } }
        : {
            id: '',
            name: '',
            username: '',
            acid: '1',
            force: false,
            bypass: false,
            all: false,
            bypass_retries: 3,
            logout_mode: 'portal',
            bind: { ip: '', interface: '' },
          }
    )
  );
  let password = $state('');
  let showPassword = $state(false);
  let advancedOpen = $state(untrack(() => hasCustomAdvanced(account)));
  let dialog = $state<HTMLDialogElement>();
  let usernameInput = $state<HTMLInputElement>();

  const saving = $derived($runtime.pending.includes('save_account'));

  const advancedBadges = $derived.by(() => {
    const badges: string[] = [];
    if (draft.acid && draft.acid !== '1') badges.push(`AC ID ${draft.acid}`);
    if (draft.logout_mode !== 'portal') badges.push($t('自服务下线', 'Self-service'));
    if (draft.bind.ip || draft.bind.interface) badges.push($t('指定出口', 'Custom bind'));
    if (draft.force) badges.push($t('先注销旧会话', 'Force'));
    if (draft.bypass) {
      badges.push('Bypass');
    } else if (draft.all || draft.bypass_retries !== 3) {
      badges.push($t('Bypass 预设', 'Bypass preset'));
    }
    return badges;
  });

  $effect(() => {
    const el = dialog;
    if (!el) return;
    if (!el.open) {
      el.showModal();
      usernameInput?.focus({ preventScroll: true });
    }
    const handleClick = (event: MouseEvent) => {
      if (event.target === el && !saving) onclose();
    };
    el.addEventListener('click', handleClick);
    return () => {
      el.removeEventListener('click', handleClick);
    };
  });

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const result = await command('save_account', { account: draft, password: password || null });
    if (result.ok) {
      password = '';
      showPassword = false;
      onsaved?.();
      onclose();
    }
  }
</script>

<dialog
  bind:this={dialog}
  class="modal sheet-modal account-modal"
  aria-labelledby="account-title"
  oncancel={(event) => {
    event.preventDefault();
    if (!saving) onclose();
  }}
>
  <div class="sheet-handle" aria-hidden="true"></div>

  <div class="modal-header">
    <h2 id="account-title">{account ? $t('编辑账号', 'Edit account') : $t('添加账号', 'Add account')}</h2>
    <button
      type="button"
      class="btn btn-ghost btn-icon btn-sm"
      aria-label={$t('关闭', 'Close')}
      disabled={saving}
      onclick={onclose}
    >
      <Icon name="x" size={16} />
    </button>
  </div>

  <form id="account-editor-form" class="modal-body" onsubmit={save}>
    <fieldset disabled={saving} class="form-grid">
      <label class="field full-width">
        <span>{$t('学号 / 用户名', 'Username')}</span>
        <input
          bind:this={usernameInput}
          bind:value={draft.username}
          required
          placeholder="2024010001"
          autocomplete="username"
          autocapitalize="none"
          spellcheck="false"
        />
      </label>

      <label class="field full-width">
        <span>{account ? $t('新密码（留空保持不变）', 'New password (optional)') : $t('密码', 'Password')}</span>
        <div class="input-group">
          <input
            type={showPassword ? 'text' : 'password'}
            bind:value={password}
            required={!account}
            placeholder={account ? $t('留空则不修改密码', 'Leave blank to keep current password') : $t('输入校园网密码', 'Enter campus password')}
            autocomplete={account ? 'new-password' : 'current-password'}
          />
          <button
            type="button"
            class="btn btn-ghost btn-icon input-action-btn"
            aria-label={showPassword ? $t('隐藏密码', 'Hide password') : $t('显示密码', 'Show password')}
            onclick={() => { showPassword = !showPassword; }}
          >
            <Icon name={showPassword ? 'eye-off' : 'eye'} size={16} />
          </button>
        </div>
      </label>

      <label class="field full-width">
        <span>{$t('备注名称（可选）', 'Label (optional)')}</span>
        <input bind:value={draft.name} placeholder={$t('如：主力校园网', 'e.g. Campus')} autocomplete="off" />
      </label>

      <div class="disclosure-box full-width">
        <button
          type="button"
          class="disclosure-trigger"
          aria-expanded={advancedOpen}
          onclick={() => { advancedOpen = !advancedOpen; }}
        >
          <span class="disclosure-trigger-left">
            <Icon name="sliders" size={15} />
            <span>{$t('高级网络与认证选项', 'Advanced network & auth options')}</span>
            {#if !advancedOpen && advancedBadges.length}
              {#each advancedBadges as badge}
                <span class="pill pill-accent">{badge}</span>
              {/each}
            {/if}
          </span>
          <span class="disclosure-chevron" class:is-open={advancedOpen}>
            <Icon name="chevron-down" size={15} />
          </span>
        </button>

        {#if advancedOpen}
          <div class="disclosure-body">
            <p class="disclosure-group-title">{$t('网络与门户', 'Network & portal')}</p>
            <div class="form-grid">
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
            </div>

            <p class="disclosure-group-title">{$t('计费 Bypass', 'Billing bypass')}</p>
            <div class="form-grid">
              <label class="modal-toggle full-width">
                <span>{$t('登录后执行 bypass', 'Run bypass after login')}</span>
                <input class="switch" type="checkbox" role="switch" bind:checked={draft.bypass} />
              </label>
              <label class="field">
                <span>{$t('Bypass 范围', 'Bypass scope')}</span>
                <select bind:value={draft.all}>
                  <option value={false}>{$t('仅本机', 'This device')}</option>
                  <option value={true}>{$t('此账号全部设备', 'All devices on this account')}</option>
                </select>
              </label>
              <label class="field">
                <span>{$t('Bypass 校验次数', 'Bypass attempts')}</span>
                <input type="number" min="1" max="4294967295" step="1" required bind:value={draft.bypass_retries} />
              </label>
            </div>
          </div>
        {/if}
      </div>
    </fieldset>

    {#if $runtime.error}
      <p class="modal-error" role="alert">{$runtime.error}</p>
    {/if}
  </form>

  <div class="actions modal-actions">
    <button type="button" class="btn btn-secondary" disabled={saving} onclick={onclose}>
      {$t('取消', 'Cancel')}
    </button>
    <button type="submit" form="account-editor-form" class="btn btn-primary" disabled={saving}>
      {saving ? $t('保存中…', 'Saving…') : $t('保存', 'Save')}
    </button>
  </div>
</dialog>
