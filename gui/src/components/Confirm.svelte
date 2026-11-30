<script lang="ts">
  import { t } from '../lib/i18n';
  import Icon from './Icon.svelte';

  let {
    title,
    detail,
    confirmLabel,
    tone = 'danger',
    onconfirm,
    oncancel,
  }: {
    title: string;
    detail?: string;
    confirmLabel?: string;
    tone?: 'danger' | 'primary';
    onconfirm: () => void;
    oncancel: () => void;
  } = $props();

  let dialog = $state<HTMLDialogElement>();

  $effect(() => {
    const el = dialog;
    if (!el) return;
    if (!el.open) el.showModal();
    const handleClick = (event: MouseEvent) => {
      if (event.target === el) oncancel();
    };
    el.addEventListener('click', handleClick);
    return () => {
      el.removeEventListener('click', handleClick);
    };
  });
</script>

<dialog
  bind:this={dialog}
  class="modal confirm-modal"
  aria-labelledby="confirm-title"
  oncancel={(event) => {
    event.preventDefault();
    oncancel();
  }}
>
  <div class="confirm-head">
    <div
      class={tone === 'primary' ? 'icon-badge icon-badge-accent' : 'icon-badge icon-badge-danger'}
      aria-hidden="true"
    >
      <Icon name="alert" size={18} />
    </div>
    <div class="confirm-copy">
      <h2 id="confirm-title">{title}</h2>
      {#if detail}
        <p>{detail}</p>
      {/if}
    </div>
  </div>
  <div class="actions modal-actions">
    <button type="button" class="btn btn-secondary" onclick={oncancel}>
      {$t('取消', 'Cancel')}
    </button>
    <button
      type="button"
      class={tone === 'primary' ? 'btn btn-primary' : 'btn btn-danger'}
      onclick={onconfirm}
    >
      {confirmLabel ?? $t('确认', 'Confirm')}
    </button>
  </div>
</dialog>
