<script lang="ts">
  import { t } from '../lib/i18n';
  let { title, detail, confirmLabel, onconfirm, oncancel }: {
    title: string; detail?: string; confirmLabel?: string; onconfirm: () => void; oncancel: () => void;
  } = $props();
  let dialog = $state<HTMLDialogElement>();
  $effect(() => { dialog?.showModal(); });
</script>

<dialog bind:this={dialog} class="modal confirm-modal" aria-labelledby="confirm-title" oncancel={(event) => { event.preventDefault(); oncancel(); }}>
  <h2 id="confirm-title">{title}</h2>
  {#if detail}<p>{detail}</p>{/if}
  <div class="actions modal-actions">
    <button onclick={oncancel}>{$t('取消', 'Cancel')}</button>
    <button class="danger" onclick={onconfirm}>{confirmLabel ?? $t('确认', 'Confirm')}</button>
  </div>
</dialog>
