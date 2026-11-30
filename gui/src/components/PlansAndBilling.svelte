<script lang="ts">
  import { parseBalance, t } from '../lib/i18n';
  import type {
    ActiveProduct,
    BillingOverview,
    CheckoutEntry,
    HomeOverview,
    ProductTransferOverview,
    ProductTransferTargets,
  } from '../lib/types';
  import Icon from './Icon.svelte';

  let {
    activeId,
    homeData,
    homeLoading,
    productsData,
    targetsData,
    billingData,
    plansLoading,
    targetsLoading,
    busy,
    isCarrier,
    showBalance,
    accountUsername,
    selectedSrcId,
    selectedDstId,
    selectedChangeType,
    manualOpenNotice,
    transferNotice,
    onrefresh,
    onselectsrc,
    onselectdst,
    onselectchangetype,
    onmanualopen,
    onsubmittransfer,
  }: {
    activeId: string | null | undefined;
    homeData: HomeOverview | null;
    homeLoading: boolean;
    productsData: ProductTransferOverview | null;
    targetsData: ProductTransferTargets | null;
    billingData: BillingOverview | null;
    plansLoading: boolean;
    targetsLoading: boolean;
    busy: boolean;
    isCarrier: boolean;
    showBalance: boolean;
    accountUsername: string;
    selectedSrcId: string;
    selectedDstId: string;
    selectedChangeType: string;
    manualOpenNotice: { ok: boolean; text: string } | null;
    transferNotice: string | null;
    onrefresh: () => void;
    onselectsrc: (srcId: string) => void;
    onselectdst: (dstId: string) => void;
    onselectchangetype: (changeType: string) => void;
    onmanualopen: () => void;
    onsubmittransfer: () => void;
  } = $props();

  type BillingTab = 'checkouts' | 'payments';
  let billingTab = $state<BillingTab>('checkouts');
  let inspectedCycleId = $state<string | null>(null);

  function stripCurrencyPrefix(raw: string): string {
    return raw.trim().replace(/^[+＋]?\s*(?:CNY|RMB|[¥￥])\s*/i, '');
  }

  function formatCny(raw: string): string {
    const cleaned = stripCurrencyPrefix(raw);
    return cleaned ? `¥${cleaned}` : '¥0.00';
  }

  function parseCny(raw: string): number | null {
    return parseBalance(stripCurrencyPrefix(raw));
  }

  function formatBytes(bytes: number): string {
    if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    let value = bytes;
    let idx = 0;
    while (value >= 1024 && idx < units.length - 1) {
      value /= 1024;
      idx += 1;
    }
    const decimals = idx === 0 ? 0 : value >= 100 ? 1 : 2;
    return `${value.toFixed(decimals)} ${units[idx]}`;
  }

  function formatDuration(seconds: number): string {
    if (!Number.isFinite(seconds) || seconds <= 0) return $t('0 分钟', '0m');
    if (seconds < 60) return $t('< 1 分钟', '< 1m');
    const totalMin = Math.floor(seconds / 60);
    if (totalMin < 60) return $t(`${totalMin} 分钟`, `${totalMin}m`);
    const hours = Math.floor(totalMin / 60);
    const mins = totalMin % 60;
    if (hours >= 10) {
      return $t(`${(seconds / 3600).toFixed(1)} 小时`, `${(seconds / 3600).toFixed(1)}h`);
    }
    return mins > 0
      ? $t(`${hours}小时${mins}分`, `${hours}h ${mins}m`)
      : $t(`${hours} 小时`, `${hours}h`);
  }

  function showProductMoney(product: ActiveProduct): boolean {
    const spend = parseCny(product.spend);
    const bal = parseCny(product.balance);
    return showBalance || (spend !== null && spend > 0) || (bal !== null && bal > 0);
  }

  function settlementCountdown(checkoutDate: string): { days: number; label: string; urgent: boolean } | null {
    const match = /^(\d{4})-(\d{2})-(\d{2})/.exec(checkoutDate.trim());
    if (!match) return null;
    const targetUtc = Date.UTC(Number(match[1]), Number(match[2]) - 1, Number(match[3]));
    const nowUtc8 = new Date(Date.now() + 8 * 3600 * 1000);
    const todayUtc = Date.UTC(nowUtc8.getUTCFullYear(), nowUtc8.getUTCMonth(), nowUtc8.getUTCDate());
    const diffDays = Math.round((targetUtc - todayUtc) / 86400_000);
    if (diffDays < 0 || diffDays > 366) return null;
    if (diffDays === 0) return { days: 0, label: $t('今日结算', 'Settles today'), urgent: true };
    return {
      days: diffDays,
      label: $t(`距结算 ${diffDays} 天`, `Settles in ${diffDays}d`),
      urgent: diffDays <= 3,
    };
  }

  const currentTransferFee = $derived(selectedSrcId ? productsData?.fees[selectedSrcId] ?? '' : '');

  // Completely hide Plan Transfer section when account has no transferable targets and no existing transfer logs
  const hasTransferableTargets = $derived(
    !!targetsData && targetsData.transferable && targetsData.targets.length > 0
  );
  const showTransferSection = $derived(
    !!productsData &&
      !targetsLoading &&
      (hasTransferableTargets || productsData.next_product_logs.length > 0)
  );

  // Multi-month billing cycle archive summary & trend chart
  const checkoutList = $derived(billingData?.checkouts ?? []);
  const totalCheckoutBytes = $derived(checkoutList.reduce((acc, c) => acc + Math.max(0, c.bytes), 0));
  const totalCheckoutSeconds = $derived(checkoutList.reduce((acc, c) => acc + Math.max(0, c.seconds), 0));
  const avgCheckoutBytes = $derived(checkoutList.length ? totalCheckoutBytes / checkoutList.length : 0);

  // Chronological order (oldest -> newest, capped to latest 12 cycles)
  const cycleBars = $derived.by<CheckoutEntry[]>(() => {
    if (!checkoutList.length) return [];
    return checkoutList.slice(0, 12).reverse();
  });

  const peakCycle = $derived.by<CheckoutEntry | null>(() => {
    let best: CheckoutEntry | null = null;
    for (const c of cycleBars) {
      if (c.bytes > 0 && (!best || c.bytes > best.bytes)) best = c;
    }
    return best;
  });

  const activeCycle = $derived.by<CheckoutEntry | null>(() => {
    if (inspectedCycleId) {
      const found = cycleBars.find((c) => (c.id || c.product_name) === inspectedCycleId);
      if (found) return found;
    }
    return peakCycle ?? (cycleBars.length ? cycleBars[cycleBars.length - 1] : null);
  });

  const cycleMaxBytes = $derived(Math.max(peakCycle?.bytes ?? 0, 1024 ** 3));
</script>

<section class="section-block" aria-busy={plansLoading}>
  <div class="section-label-row">
    <h2>{$t('账户与当前套餐', 'Account & active plans')}</h2>
    <button type="button" class="btn btn-secondary btn-sm" disabled={!activeId || plansLoading} onclick={onrefresh}>
      <Icon name="refresh" size={14} />
      <span>{plansLoading ? $t('读取中', 'Loading') : $t('刷新', 'Refresh')}</span>
    </button>
  </div>

  <div class="group">
    {#if !activeId}
      <p class="empty-row">{$t('尚未选择账号，请先添加校园网账号', 'No account selected yet')}</p>
    {:else if !homeData}
      <p class="empty-row">
        {homeLoading ? $t('正在读取账户与套餐信息…', 'Loading account and plans…') : $t('暂未获取到账户信息', 'Account info unavailable')}
      </p>
    {:else}
      <div class="profile-strip">
        <div class="profile-meta">
          <span class="icon-badge icon-badge-accent">
            <Icon name="user" size={16} />
          </span>
          <div class="row-copy">
            <span class="row-title">
              <strong>{homeData.profile.real_name || homeData.profile.username || accountUsername}</strong>
              {#if homeData.profile.user_group}
                <span class="pill">{homeData.profile.user_group}</span>
              {/if}
              {#if homeData.user_status}
                <span class="pill {/正常|normal/i.test(homeData.user_status) ? 'pill-online' : 'pill-warning'}">
                  {homeData.user_status}
                </span>
              {/if}
            </span>
            <span class="row-sub mono">{homeData.profile.username || accountUsername}</span>
          </div>
        </div>

        {#if homeData.can_manual_open}
          <button type="button" class="btn btn-primary btn-sm" disabled={busy} onclick={onmanualopen}>
            <Icon name="power" size={14} />
            <span>{$t('自助复通', 'Reopen account')}</span>
          </button>
        {/if}
      </div>

      {#if manualOpenNotice}
        <div
          class="inline-notice {manualOpenNotice.ok ? 'inline-notice-info' : 'inline-notice-danger'}"
          role={manualOpenNotice.ok ? 'status' : 'alert'}
        >
          <Icon name={manualOpenNotice.ok ? 'check' : 'alert'} size={15} />
          <span>{manualOpenNotice.text}</span>
        </div>
      {/if}

      {#if homeData.active_products.length}
        {#each homeData.active_products as product (product.id || product.name)}
          {@const countdown = settlementCountdown(product.checkout_date)}
          <div class="product-card">
            <div class="product-card-head">
              <div>
                <p class="product-name">{product.name}</p>
                {#if product.billing_policy}
                  <p class="row-sub">{product.billing_policy}</p>
                {/if}
              </div>
              <div class="actions">
                {#if countdown}
                  <span class="pill {countdown.urgent ? 'pill-warning' : 'pill-accent'}">
                    {countdown.label}
                  </span>
                {/if}
                {#if showProductMoney(product)}
                  {#if product.balance}
                    <span class="pill pill-online">{$t(`余额 ${formatCny(product.balance)}`, `Bal ${formatCny(product.balance)}`)}</span>
                  {/if}
                  {#if product.spend}
                    <span class="pill pill-warning">{$t(`消费 ${formatCny(product.spend)}`, `Spent ${formatCny(product.spend)}`)}</span>
                  {/if}
                {/if}
              </div>
            </div>

            <dl class="product-metrics">
              <div class="product-metric">
                <dt>{$t('周期已用流量', 'Cycle traffic')}</dt>
                <dd>{product.used_traffic || '—'}</dd>
              </div>
              <div class="product-metric">
                <dt>{$t('周期已用时长', 'Cycle duration')}</dt>
                <dd>{product.used_duration || '—'}</dd>
              </div>
              <div class="product-metric">
                <dt>{$t('生效日期', 'Started')}</dt>
                <dd>{product.started_at || '—'}</dd>
              </div>
              <div class="product-metric">
                <dt>{$t('下次结算日', 'Settlement')}</dt>
                <dd>{product.checkout_date || '—'}</dd>
              </div>
            </dl>
          </div>
        {/each}
      {:else}
        <p class="empty-row">{$t('当前账号暂无生效中的套餐产品', 'No active products found')}</p>
      {/if}
    {/if}
  </div>
</section>

{#if showTransferSection && productsData}
  <section class="section-block">
    <div class="section-label-row">
      <h2>
        <span>{$t('套餐转移', 'Plan transfer')}</span>
      </h2>
    </div>

    <div class="group">
      {#if hasTransferableTargets && targetsData}
        <div class="transfer-panel">
          {#if productsData.products.length > 1}
            <label class="field">
              <span>{$t('当前产品', 'Current plan')}</span>
              <select
                value={selectedSrcId}
                disabled={busy || targetsLoading}
                onchange={(event) => onselectsrc(event.currentTarget.value)}
              >
                {#each productsData.products as prod (prod.id)}
                  <option value={prod.id}>{prod.name}</option>
                {/each}
              </select>
            </label>
          {/if}

          <div class="transfer-targets" role="radiogroup" aria-label={$t('目标套餐', 'Target plan')}>
            {#each targetsData.targets as target (target.id)}
              <label class="transfer-option" class:is-selected={selectedDstId === target.id}>
                <input
                  type="radio"
                  class="account-radio"
                  name="transfer-dst"
                  value={target.id}
                  checked={selectedDstId === target.id}
                  disabled={busy}
                  onchange={() => onselectdst(target.id)}
                />
                <span class="row-title">{target.name}</span>
              </label>
            {/each}
          </div>

          {#if targetsData.change_types.length}
            <div class="row" style="padding: 4px 0; min-height: auto;">
              <span class="row-title">{$t('生效方式', 'Effective schedule')}</span>
              <div class="segmented segmented-sm" role="radiogroup" aria-label={$t('生效方式', 'Effective schedule')}>
                {#each targetsData.change_types as mode (mode.id)}
                  <button
                    type="button"
                    role="radio"
                    aria-checked={selectedChangeType === mode.id}
                    class:active={selectedChangeType === mode.id}
                    disabled={busy}
                    onclick={() => onselectchangetype(mode.id)}
                  >
                    {mode.name}
                  </button>
                {/each}
              </div>
            </div>
          {/if}

          {#if selectedChangeType && selectedChangeType !== '2' && currentTransferFee}
            <div class="inline-notice inline-notice-info">
              <Icon name="alert" size={15} />
              <span>{$t(`立即生效费用：${formatCny(currentTransferFee)}`, `Immediate transfer fee: ${formatCny(currentTransferFee)}`)}</span>
            </div>
          {/if}

          <div class="add-mac-actions">
            <button
              type="button"
              class="btn btn-primary btn-sm"
              disabled={busy || !selectedSrcId || !selectedDstId || !selectedChangeType}
              onclick={onsubmittransfer}
            >
              <Icon name="package" size={14} />
              <span>{$t('提交套餐转移', 'Submit plan switch')}</span>
            </button>
          </div>

          {#if transferNotice}
            <div class="inline-notice inline-notice-info" role="status">
              <Icon name="check" size={15} />
              <span>{transferNotice}</span>
            </div>
          {/if}
        </div>
      {/if}

      {#if productsData.next_product_logs.length}
        {#each productsData.next_product_logs as log, idx (`${log.applied_at}-${idx}`)}
          <div class="billing-row">
            <div class="billing-main">
              <span class="row-title">
                <span>{log.from_product} → {log.to_product}</span>
                {#if log.status}<span class="pill pill-accent">{log.status}</span>{/if}
              </span>
              <span class="row-sub">
                {$t(`生效日期 ${log.effective_date || '—'} · 申请于 ${log.applied_at || '—'}`, `Effective ${log.effective_date || '—'} · Applied ${log.applied_at || '—'}`)}
              </span>
            </div>
          </div>
        {/each}
      {/if}
    </div>
  </section>
{/if}

<section class="section-block">
  <div class="section-label-row">
    <h2>
      <span>{$t('账单记录', 'Billing records')}</span>
    </h2>
    <div class="segmented segmented-sm" role="tablist" aria-label={$t('账单类型', 'Billing type')}>
      <button
        type="button"
        role="tab"
        aria-selected={billingTab === 'checkouts'}
        class:active={billingTab === 'checkouts'}
        onclick={() => { billingTab = 'checkouts'; }}
      >
        {$t('结算清单', 'Statements')}
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={billingTab === 'payments'}
        class:active={billingTab === 'payments'}
        onclick={() => { billingTab = 'payments'; }}
      >
        {$t('缴费清单', 'Payments')}
      </button>
    </div>
  </div>

  <div class="group">
    {#if !activeId}
      <p class="empty-row">{$t('尚未选择账号', 'No account selected')}</p>
    {:else if !billingData}
      <p class="empty-row">{plansLoading ? $t('正在读取账单记录…', 'Loading billing history…') : $t('暂未获取到账单记录', 'Billing records unavailable')}</p>
    {:else if billingTab === 'checkouts'}
      {#if !checkoutList.length}
        <p class="empty-row">{$t('暂无周期结算清单', 'No settlement statements yet')}</p>
      {:else}
        <dl class="cycle-summary-grid">
          <div class="cycle-stat">
            <dt>{$t('历史结算周期', 'Cycles')}</dt>
            <dd>{$t(`${checkoutList.length} 期`, `${checkoutList.length}`)}</dd>
          </div>
          <div class="cycle-stat">
            <dt>{$t('历史总流量', 'Total traffic')}</dt>
            <dd>{formatBytes(totalCheckoutBytes)}</dd>
          </div>
          <div class="cycle-stat">
            <dt>{$t('周期平均流量', 'Avg / cycle')}</dt>
            <dd>{formatBytes(avgCheckoutBytes)}</dd>
          </div>
          <div class="cycle-stat">
            <dt>{$t('累计在线时长', 'Total duration')}</dt>
            <dd>{formatDuration(totalCheckoutSeconds)}</dd>
          </div>
        </dl>

        {#if cycleBars.length >= 2 && totalCheckoutBytes > 0}
          <div class="cycle-chart-wrap">
            <div class="chart-head" style="margin-bottom: 8px;">
              <span class="chart-title">
                <Icon name="layers" size={14} />
                <span>{$t('多周期流量趋势', 'Multi-cycle traffic trend')}</span>
              </span>
              {#if activeCycle}
                <span class="bar-tooltip" aria-live="polite">
                  <span>{activeCycle.id ? `#${activeCycle.id}` : activeCycle.product_name}</span>
                  <span>·</span>
                  <strong>{activeCycle.bytes > 0 ? formatBytes(activeCycle.bytes) : activeCycle.bytes_text || '0 B'}</strong>
                  {#if activeCycle.seconds > 0}
                    <span>·</span>
                    <span>{formatDuration(activeCycle.seconds)}</span>
                  {/if}
                </span>
              {/if}
            </div>

            <svg
              class="cycle-bars-svg"
              viewBox="0 0 560 94"
              role="img"
              aria-label={$t('历史结算周期流量柱状图', 'Historical billing cycle traffic chart')}
            >
              {#each [0, 1] as ratio}
                {@const y = 72 - ratio * 58}
                <line class="bar-grid-line" x1="48" y1={y} x2="550" y2={y} />
                <text class="bar-axis-label" x="42" y={y + 3.5} text-anchor="end">
                  {ratio === 0 ? '0' : formatBytes(cycleMaxBytes)}
                </text>
              {/each}

              {#each cycleBars as item, idx (item.id || `${item.product_name}-${idx}`)}
                {@const key = item.id || item.product_name}
                {@const count = Math.max(1, cycleBars.length)}
                {@const slotW = 502 / count}
                {@const barW = Math.max(10, Math.min(36, slotW * 0.56))}
                {@const slotX = 48 + idx * slotW}
                {@const barX = slotX + (slotW - barW) / 2}
                {@const barH = item.bytes > 0 ? Math.max(4, (item.bytes / cycleMaxBytes) * 58) : 0}
                {@const barY = 72 - barH}
                {@const isPeak = !!peakCycle && key === (peakCycle.id || peakCycle.product_name)}
                {@const isActive = !!activeCycle && key === (activeCycle.id || activeCycle.product_name)}
                <g
                  role="button"
                  tabindex="0"
                  aria-label={`${item.id ? `#${item.id}` : item.product_name} ${formatBytes(item.bytes)}`}
                  onmouseenter={() => { inspectedCycleId = key; }}
                  onfocus={() => { inspectedCycleId = key; }}
                  onclick={() => { inspectedCycleId = key; }}
                  onkeydown={(event) => {
                    if (event.key === 'Enter' || event.key === ' ') {
                      event.preventDefault();
                      inspectedCycleId = key;
                    }
                  }}
                >
                  <rect class="bar-hit" x={slotX} y="8" width={slotW} height="74" />
                  <rect
                    class="bar-fill"
                    class:is-peak={isPeak}
                    class:is-active={isActive}
                    x={barX}
                    y={barH > 0 ? barY : 70}
                    width={barW}
                    height={barH > 0 ? barH : 2}
                    rx="4"
                  />
                </g>
                <text class="bar-axis-label" x={slotX + slotW / 2} y="88" text-anchor="middle">
                  {item.id ? `#${item.id}` : `${idx + 1}`}
                </text>
              {/each}
            </svg>
          </div>
        {/if}

        {#each checkoutList as item (item.id || `${item.product_name}-${item.bytes}`)}
          {@const feeNum = parseCny(item.fee)}
          {@const rtFeeNum = parseCny(item.realtime_fee)}
          <div class="billing-row">
            <div class="billing-main">
              <span class="row-title">
                <Icon name="receipt" size={14} />
                <span>{item.product_name || $t('周期结算', 'Cycle statement')}</span>
                {#if item.id}<span class="row-sub mono">#{item.id}</span>{/if}
              </span>
              <span class="row-sub">
                {$t(`累计在线 ${item.seconds > 0 ? formatDuration(item.seconds) : item.duration_text || '—'}`, `Duration ${item.seconds > 0 ? formatDuration(item.seconds) : item.duration_text || '—'}`)}
              </span>
            </div>
            <div class="billing-figures">
              <strong>{item.bytes > 0 ? formatBytes(item.bytes) : item.bytes_text || '0 B'}</strong>
              {#if showBalance || (feeNum !== null && feeNum > 0) || (rtFeeNum !== null && rtFeeNum > 0)}
                <span class="row-sub amount-spend">{formatCny(item.fee || item.realtime_fee || '0.00')}</span>
              {/if}
            </div>
          </div>
        {/each}
      {/if}
    {:else}
      {#if !billingData.payments.length}
        <p class="empty-row">
          {isCarrier
            ? $t('暂无校园网缴费记录（运营商套餐由运营商侧扣费，不经过校园网钱包）', 'No campus recharge records (carrier plans are billed directly by your carrier)')
            : $t('暂无缴费记录', 'No payment records yet')}
        </p>
      {:else}
        {#each billingData.payments as pay, idx (`${pay.paid_at}-${pay.amount}-${idx}`)}
          <div class="billing-row">
            <div class="billing-main">
              <span class="row-title">
                <span>{pay.product_name || $t('校园网缴费', 'Campus recharge')}</span>
              </span>
              <span class="row-sub numeric">
                {pay.paid_at}{pay.operator ? ` · ${pay.operator}` : ''}
              </span>
            </div>
            <div class="billing-figures">
              <strong class="amount-positive">+{formatCny(pay.amount)}</strong>
            </div>
          </div>
        {/each}
      {/if}
    {/if}
  </div>
</section>
