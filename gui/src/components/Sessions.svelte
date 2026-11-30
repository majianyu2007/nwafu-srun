<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { command, runtime } from '../lib/runtime';
  import { parseBalance, t } from '../lib/i18n';
  import { inspectMac } from '../lib/mac_oui';
  import { shouldShowBalance } from '../lib/platform';
  import type {
    BillingOverview,
    BypassReport,
    HomeOverview,
    MacAuthEntry,
    MacAuthOverview,
    ManualOpenResult,
    ProductTransferOverview,
    ProductTransferTargets,
    SessionInfo,
    Sessions as LegacySessions,
    UsageAnalytics,
  } from '../lib/types';
  import Confirm from './Confirm.svelte';
  import Icon from './Icon.svelte';
  import PlansAndBilling from './PlansAndBilling.svelte';
  import TrafficAnalytics from './TrafficAnalytics.svelte';

  type SubTab = 'devices' | 'usage' | 'plans';

  let subTab = $state<SubTab>('devices');

  // Sub-tab 1 (Devices & MAC-Auth & Bypass) + shared profile/products from /home
  let homeData = $state<HomeOverview | null>(null);
  let bypassAll = $state(false);
  let bypassReport = $state<BypassReport | null>(null);
  let kickOthersNotice = $state<string | null>(null);
  let manualOpenNotice = $state<{ ok: boolean; text: string } | null>(null);

  // MAC-Auth inline remark edit & add form
  let editingMac = $state<string | null>(null);
  let editingRemark = $state('');
  let showAddMac = $state(false);
  let addMacInput = $state('');
  let addRemarkInput = $state('');
  let addMacError = $state<string | null>(null);
  let macSectionEl = $state<HTMLElement>();

  // Sub-tab 2 (Traffic Analytics)
  let usageDays = $state<7 | 14 | 30>(7);
  let usageCache = $state<Partial<Record<7 | 14 | 30, UsageAnalytics>>>({});
  const usageData = $derived(usageCache[usageDays] ?? null);

  // Sub-tab 3 (Plans & Billing)
  let productsData = $state<ProductTransferOverview | null>(null);
  let selectedSrcId = $state('');
  let targetsData = $state<ProductTransferTargets | null>(null);
  let selectedDstId = $state('');
  let selectedChangeType = $state('');
  let transferNotice = $state<string | null>(null);
  let billingData = $state<BillingOverview | null>(null);

  // Shared dialog & clipboard state
  let confirmation = $state<{
    title: string;
    detail?: string;
    label?: string;
    tone?: 'danger' | 'primary';
    action: () => Promise<void>;
  } | null>(null);
  let copied = $state('');
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  let homeGen = 0;
  let usageGen = 0;
  let plansGen = 0;
  let targetsGen = 0;

  const snapshot = $derived($runtime.snapshot);
  const activeId = $derived(snapshot?.config.active_id);
  const account = $derived(snapshot?.config.accounts.find((item) => item.id === activeId));
  const settings = $derived(snapshot?.config.settings ?? null);

  const busy = $derived(
    $runtime.pending.some((name) =>
      [
        'sessions',
        'selfservice_home',
        'selfservice_manual_open',
        'end_session',
        'end_other_sessions',
        'end_all_sessions',
        'set_mac_auth',
        'unbind_mac_auth',
        'mac_auth_toggle_global',
        'mac_auth_add',
        'mac_auth_update_remark',
        'selfservice_products',
        'selfservice_product_targets',
        'selfservice_change_product',
        'selfservice_billing',
        'bypass',
        'connect',
        'disconnect',
        'select_account',
      ].includes(name)
    ) || ['probing', 'reconnecting'].includes(snapshot?.state ?? '')
  );
  const homeLoading = $derived($runtime.pending.includes('selfservice_home'));
  const usageLoading = $derived($runtime.pending.includes('selfservice_usage'));
  const plansLoading = $derived(
    $runtime.pending.some((name) =>
      ['selfservice_products', 'selfservice_product_targets', 'selfservice_billing'].includes(name)
    )
  );
  const targetsLoading = $derived($runtime.pending.includes('selfservice_product_targets'));

  const ownMac = $derived(snapshot?.info?.mac);
  const normalize = (mac: string) => mac.replace(/[^a-f0-9]/gi, '').toLowerCase();
  const isOwn = (mac: string) => !!ownMac && normalize(mac) === normalize(ownMac);
  const macEntries = $derived(homeData?.mac_auth.entries ?? []);
  const boundMacSet = $derived(new Set(macEntries.map((entry) => normalize(entry.mac))));
  const ownEnabled = $derived(!!ownMac && boundMacSet.has(normalize(ownMac)));
  const ownOnline = $derived(
    !!ownMac && !!homeData?.sessions.some((session) => normalize(session.mac) === normalize(ownMac))
  );
  const canKickOthers = $derived(!!homeData && homeData.sessions.length > 1 && ownOnline);
  const isMobileDevice = (device: string) => /iphone|android|phone|ipad|mobile/i.test(device);

  const rawBalance = $derived(
    snapshot?.info?.balance?.trim() ? snapshot.info.balance : snapshot?.last_balance
  );
  const effectiveBalance = $derived(parseBalance(rawBalance));
  const effectiveUsername = $derived((snapshot?.info?.username || account?.username || '').trim());
  const isCarrier = $derived(/@/.test(effectiveUsername));
  const maxQuota = $derived(isCarrier ? 2 : 3);
  const isZeroBalanceOrCarrier = $derived(isCarrier || (effectiveBalance !== null && effectiveBalance <= 0));
  const showBypassSection = $derived(!isZeroBalanceOrCarrier || !!account?.bypass || !!bypassReport);
  const showBalance = $derived(
    shouldShowBalance({
      mode: settings?.balance_display ?? 'auto',
      balance: rawBalance,
      threshold: settings?.low_balance ?? null,
      username: effectiveUsername,
      lowBalanceCutoff: snapshot?.error_feedback?.code === 'LOW_BALANCE_DISCONNECTED',
    })
  );
  const addMacMeta = $derived(inspectMac(addMacInput));

  function stripCurrencyPrefix(raw: string): string {
    return raw.trim().replace(/^[+＋]?\s*(?:CNY|RMB|[¥￥])\s*/i, '');
  }

  function formatCny(raw: string): string {
    const cleaned = stripCurrencyPrefix(raw);
    return cleaned ? `¥${cleaned}` : '¥0.00';
  }

  function macRemarkFor(mac: string): string {
    const norm = normalize(mac);
    return macEntries.find((entry) => normalize(entry.mac) === norm)?.remark.trim() ?? '';
  }

  function resolveDeviceTitle(session: SessionInfo): { title: string; showOwnPill: boolean } {
    const dev = session.device.trim();
    const ip = session.ip.trim();
    const own = isOwn(session.mac);
    if (dev && dev !== ip) return { title: dev, showOwnPill: own };
    const remark = macRemarkFor(session.mac);
    if (remark) return { title: remark, showOwnPill: own };
    if (own) {
      const localName = snapshot?.device_name?.trim();
      if (localName && localName !== 'NWAFU Srun') {
        return { title: localName, showOwnPill: true };
      }
      return { title: $t('本机设备', 'This device'), showOwnPill: false };
    }
    return { title: $t('在线设备', 'Connected device'), showOwnPill: false };
  }

  function formatOnlineDuration(startedAt: string): string | null {
    const trimmed = startedAt.trim();
    if (!trimmed) return null;
    const normalized = trimmed.includes('T') ? trimmed : trimmed.replace(' ', 'T');
    const startedMs = Date.parse(normalized);
    if (!Number.isFinite(startedMs)) return null;
    const diffMin = Math.floor((Date.now() - startedMs) / 60000);
    if (diffMin < 0 || diffMin > 60 * 24 * 365) return null;
    if (diffMin < 1) return $t('刚刚上线', 'Just now');
    if (diffMin < 60) return $t(`已在线 ${diffMin}分钟`, `Online ${diffMin}m`);
    const hours = Math.floor(diffMin / 60);
    const mins = diffMin % 60;
    if (hours < 24) {
      return mins > 0
        ? $t(`已在线 ${hours}小时${mins}分`, `Online ${hours}h ${mins}m`)
        : $t(`已在线 ${hours}小时`, `Online ${hours}h`);
    }
    const days = Math.floor(hours / 24);
    const remHours = hours % 24;
    return remHours > 0
      ? $t(`已在线 ${days}天${remHours}小时`, `Online ${days}d ${remHours}h`)
      : $t(`已在线 ${days}天`, `Online ${days}d`);
  }

  function formatCompactStartedAt(startedAt: string): string {
    const trimmed = startedAt.trim();
    const match = /^(\d{4})-(\d{2}-\d{2})\s+(\d{2}:\d{2})/.exec(trimmed);
    if (!match) return trimmed;
    const currentYear = String(new Date().getFullYear());
    return match[1] === currentYear ? `${match[2]} ${match[3]}` : `${match[1]}-${match[2]} ${match[3]}`;
  }

  function normalizeMacInput(raw: string): string | null {
    const hex = raw.replace(/[^a-f0-9]/gi, '').toLowerCase();
    if (hex.length !== 12) return null;
    return hex.match(/.{2}/g)?.join(':') ?? null;
  }

  async function copy(value: string, key: string) {
    const result = await command('copy_text', { text: value }, false);
    if (result.ok) {
      copied = key;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => { copied = ''; }, 1500);
    }
  }

  async function loadHome() {
    const req = ++homeGen;
    const accountId = activeId;
    if (!accountId) {
      homeData = null;
      return;
    }
    const result = await command<HomeOverview>('selfservice_home', undefined, false);
    if (result.ok && req === homeGen && accountId === activeId) {
      homeData = result.value;
      return;
    }
    if (!result.ok && /unknown|not found|unhandled/i.test($runtime.error ?? '') && req === homeGen && accountId === activeId) {
      const legacy = await command<LegacySessions>('sessions', undefined, false);
      if (legacy.ok && req === homeGen && accountId === activeId) {
        homeData = {
          profile: { username: effectiveUsername, real_name: '', user_group: '' },
          user_status: '',
          can_manual_open: false,
          active_products: [],
          sessions: legacy.value.sessions,
          mac_auth: { global_enabled: null, entries: legacy.value.macs },
        };
      }
    }
  }

  async function loadUsage(days: 7 | 14 | 30 = usageDays, force = false) {
    usageDays = days;
    if (!activeId) return;
    if (!force && usageCache[days]) return;
    const req = ++usageGen;
    const accountId = activeId;
    const result = await command<UsageAnalytics>('selfservice_usage', { days }, false);
    if (result.ok && req === usageGen && accountId === activeId) {
      usageCache = { ...usageCache, [days]: result.value };
    }
  }

  async function loadTargets(srcId: string) {
    const req = ++targetsGen;
    const accountId = activeId;
    selectedSrcId = srcId;
    selectedDstId = '';
    selectedChangeType = '';
    targetsData = null;
    if (!accountId || !srcId) return;
    const result = await command<ProductTransferTargets>('selfservice_product_targets', { src_id: srcId }, false);
    if (result.ok && req === targetsGen && accountId === activeId) {
      targetsData = result.value;
      if (result.value.targets.length > 0) {
        selectedDstId = result.value.targets[0].id;
      }
      if (result.value.change_types.length > 0) {
        const nextCycle = result.value.change_types.find((c) => c.id === '2');
        selectedChangeType = nextCycle ? nextCycle.id : result.value.change_types[0].id;
      }
    }
  }

  async function loadPlansAndBilling() {
    const req = ++plansGen;
    const accountId = activeId;
    if (!accountId) {
      productsData = null;
      targetsData = null;
      billingData = null;
      return;
    }
    if (!homeData) {
      void loadHome();
    }
    const [prodRes, billRes] = await Promise.all([
      command<ProductTransferOverview>('selfservice_products', undefined, false),
      command<BillingOverview>('selfservice_billing', undefined, false),
    ]);
    if (req !== plansGen || accountId !== activeId) return;
    if (prodRes.ok) {
      productsData = prodRes.value;
      const firstId = prodRes.value.products[0]?.id ?? '';
      if (firstId) {
        void loadTargets(firstId);
      } else {
        selectedSrcId = '';
        targetsData = null;
      }
    }
    if (billRes.ok) {
      billingData = billRes.value;
    }
  }

  function switchSubTab(next: SubTab) {
    subTab = next;
    if (!activeId) return;
    if (next === 'usage' && !usageData && !usageLoading) {
      void loadUsage(usageDays);
    } else if (next === 'plans' && !productsData && !billingData && !plansLoading) {
      void loadPlansAndBilling();
    }
  }

  $effect(() => {
    bypassAll = untrack(() => account?.all ?? false);
    bypassReport = null;
    kickOthersNotice = null;
    manualOpenNotice = null;
    transferNotice = null;
    confirmation = null;
    editingMac = null;
    showAddMac = false;
    addMacError = null;
    homeData = null;
    usageCache = {};
    productsData = null;
    targetsData = null;
    billingData = null;
    if (activeId) {
      void loadHome();
      const currentSub = untrack(() => subTab);
      if (currentSub === 'usage') void loadUsage(untrack(() => usageDays));
      if (currentSub === 'plans') void loadPlansAndBilling();
    }
  });

  $effect(() => {
    return () => {
      if (copyTimer) clearTimeout(copyTimer);
    };
  });

  async function actAndReloadHome(name: string, args?: Record<string, unknown>) {
    const result = await command(name, args);
    if (result.ok) await loadHome();
  }

  function confirmUnbindMac(entry: MacAuthEntry) {
    confirmation = {
      title: $t('解绑该设备的无感知认证？', 'Unbind MAC-Auth for this device?'),
      detail: entry.remark ? `${entry.mac} · ${entry.remark}` : entry.mac,
      label: $t('解绑', 'Unbind'),
      tone: 'danger',
      action: () => actAndReloadHome('unbind_mac_auth', { mac: entry.mac }),
    };
  }

  function confirmToggleGlobalMacAuth() {
    const currentlyEnabled = homeData?.mac_auth.global_enabled === true;
    const accountId = activeId;
    confirmation = {
      title: currentlyEnabled
        ? $t('关闭账号全局无感知认证？', 'Disable global MAC-Auth for this account?')
        : $t('开启账号全局无感知认证？', 'Enable global MAC-Auth for this account?'),
      detail: currentlyEnabled
        ? $t('关闭后，已绑定的 MAC 设备入网时将不再自动免密放行。', 'Bound MAC devices will no longer authenticate automatically until re-enabled.')
        : $t('开启后，下方已绑定的 MAC 设备接入校园网时网关将自动放行。', 'Bound MAC devices below will authenticate automatically on campus Wi-Fi.'),
      label: currentlyEnabled ? $t('确认关闭', 'Disable') : $t('确认开启', 'Enable'),
      tone: currentlyEnabled ? 'danger' : 'primary',
      action: async () => {
        if (accountId !== activeId) return;
        const result = await command<MacAuthOverview>('mac_auth_toggle_global', undefined, false);
        if (result.ok && homeData && accountId === activeId) {
          homeData = { ...homeData, mac_auth: result.value };
        }
      },
    };
  }

  function toggleAddMacForm() {
    showAddMac = !showAddMac;
    addMacError = null;
    if (showAddMac) {
      addMacInput = '';
      addRemarkInput = settings?.mac_auth_remark?.trim() || snapshot?.device_name || '';
    }
  }

  async function prefillBindMac(session: SessionInfo) {
    const resolved = resolveDeviceTitle(session);
    const macMeta = inspectMac(session.mac);
    addMacInput = session.mac;
    addRemarkInput = isOwn(session.mac)
      ? settings?.mac_auth_remark?.trim() || snapshot?.device_name || ''
      : session.device.trim() && session.device.trim() !== session.ip.trim()
        ? session.device.trim()
        : macMeta.vendor
          ? `${macMeta.vendor} ${$t('设备', 'Device')}`
          : resolved.title === $t('在线设备', 'Connected device')
            ? ''
            : resolved.title;
    addMacError = null;
    showAddMac = true;
    await tick();
    macSectionEl?.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  }

  async function submitAddMac(event: SubmitEvent) {
    event.preventDefault();
    addMacError = null;
    const normalizedMac = normalizeMacInput(addMacInput);
    if (!normalizedMac) {
      addMacError = $t('请输入有效的 12 位十六进制 MAC 地址（如 aa:bb:cc:dd:ee:ff）', 'Enter a valid 12-hex-digit MAC address (e.g. aa:bb:cc:dd:ee:ff)');
      return;
    }
    const remark = addRemarkInput.trim();
    if (!remark) {
      addMacError = $t('请填写设备备注（自服务要求绑定 MAC 时备注不能为空）', 'Remark is required when binding a MAC address');
      return;
    }
    const accountId = activeId;
    const result = await command<MacAuthOverview>('mac_auth_add', { mac: normalizedMac, remark }, false);
    if (result.ok && accountId === activeId) {
      if (homeData) {
        homeData = { ...homeData, mac_auth: result.value };
      }
      showAddMac = false;
      addMacInput = '';
    }
  }

  function startEditRemark(entry: MacAuthEntry) {
    editingMac = entry.mac;
    editingRemark = entry.remark;
  }

  function quickRemarkPresets(entry: MacAuthEntry): string[] {
    const presets: string[] = [];
    const localName = snapshot?.device_name?.trim();
    if (isOwn(entry.mac) && localName && localName !== 'NWAFU Srun') {
      presets.push(localName);
    }
    for (const label of [$t('手机', 'Phone'), $t('平板', 'Tablet'), $t('电脑', 'Laptop'), $t('路由器', 'Router')]) {
      if (!presets.includes(label)) presets.push(label);
    }
    return presets;
  }

  async function saveRemark(entry: MacAuthEntry) {
    const nextRemark = editingRemark.trim();
    if (nextRemark === entry.remark.trim()) {
      editingMac = null;
      return;
    }
    const accountId = activeId;
    const result = await command<MacAuthOverview>(
      'mac_auth_update_remark',
      {
        mac: entry.mac,
        remark: nextRemark,
        editable_key: entry.editable_key ?? null,
        editable_index: entry.editable_index ?? null,
      },
      false
    );
    if (result.ok && accountId === activeId) {
      if (homeData) {
        homeData = { ...homeData, mac_auth: result.value };
      }
      editingMac = null;
    }
  }

  function confirmKickOthers() {
    const accountId = activeId;
    const otherCount = Math.max(0, (homeData?.sessions.length ?? 0) - 1);
    confirmation = {
      title: $t(`断开除本机外的其余 ${otherCount} 台设备？`, `Disconnect ${otherCount} other active devices?`),
      detail: $t('仅保留当前设备在线，其余在线设备会立即下线并释放登录名额。', 'Keeps this device connected while disconnecting all other sessions to free login slots.'),
      label: $t('仅保留本机', 'Disconnect others'),
      tone: 'danger',
      action: async () => {
        if (accountId !== activeId) return;
        kickOthersNotice = null;
        const result = await command<number>('end_other_sessions');
        if (result.ok && accountId === activeId) {
          kickOthersNotice = $t(`已下线 ${result.value} 台其他设备，本机保持在线`, `Disconnected ${result.value} other device(s); this device stayed online`);
          await loadHome();
        }
      },
    };
  }

  function disconnectAll() {
    confirmation = {
      title: $t('断开此账号的全部在线设备？', 'Disconnect all active devices on this account?'),
      detail: $t('所有已登录校园网的设备都将立即下线，包括当前设备。', 'Every active device on this account, including this one, will be disconnected immediately.'),
      label: $t('全部断开', 'Disconnect all'),
      tone: 'danger',
      action: () => actAndReloadHome('end_all_sessions'),
    };
  }

  function requestBypass() {
    const accountId = activeId;
    const all = bypassAll;
    confirmation = {
      title: all
        ? $t('对该账号全部设备执行 bypass？', 'Run bypass for every device on this account?')
        : $t('对本机执行 bypass 并解绑无感知认证？', 'Run bypass and unbind MAC-Auth on this device?'),
      detail: all
        ? $t('将移除此账号全部在线会话并解绑无感知认证，校验完成后刷新设备列表。', 'Drops all active sessions on this account, unbinds MAC-Auth, and refreshes after verification.')
        : $t('将移除本机在线会话并解绑无感知认证，校验完成后刷新设备列表。', 'Drops this device session, unbinds MAC-Auth, and refreshes after verification.'),
      label: $t('执行 bypass', 'Run bypass'),
      tone: 'danger',
      action: async () => {
        if (accountId !== activeId) return;
        bypassReport = null;
        const result = await command<BypassReport>('bypass', { all });
        if (result.ok && accountId === activeId) {
          bypassReport = result.value;
        }
        if (accountId === activeId) await loadHome();
      },
    };
  }

  function confirmManualOpen() {
    const accountId = activeId;
    confirmation = {
      title: $t('申请自助复通校园网账号？', 'Reopen campus network account?'),
      detail: $t('将向自服务提交复通请求以恢复当前暂停的账号状态。', 'Sends a self-service reopen request to restore this suspended account.'),
      label: $t('立即复通', 'Reopen'),
      tone: 'primary',
      action: async () => {
        if (accountId !== activeId) return;
        manualOpenNotice = null;
        const result = await command<ManualOpenResult>('selfservice_manual_open', undefined, false);
        if (result.ok && accountId === activeId) {
          manualOpenNotice = {
            ok: result.value.success,
            text: result.value.message || (result.value.success ? $t('复通申请已生效', 'Account reopened') : $t('复通失败', 'Reopen failed')),
          };
          await loadHome();
        }
      },
    };
  }

  function confirmProductChange() {
    if (!selectedSrcId || !selectedDstId || !selectedChangeType) return;
    const accountId = activeId;
    const dstName = targetsData?.targets.find((item) => item.id === selectedDstId)?.name ?? selectedDstId;
    const typeName = targetsData?.change_types.find((item) => item.id === selectedChangeType)?.name ?? selectedChangeType;
    const isImmediate = selectedChangeType !== '2';
    const currentFee = productsData?.fees[selectedSrcId] ?? '';
    const feeLine = isImmediate && currentFee
      ? $t(`此次立即转移将扣除费用 ${formatCny(currentFee)}。`, `Immediate transfer fee: ${formatCny(currentFee)}.`)
      : $t('将于所选生效时间自动切换至目标套餐。', 'Plan will switch according to the selected effective schedule.');

    confirmation = {
      title: $t(`确认转移至「${dstName}」？`, `Switch plan to "${dstName}"?`),
      detail: `${$t('生效方式', 'Schedule')}: ${typeName} · ${feeLine}`,
      label: $t('确认转移', 'Confirm switch'),
      tone: isImmediate ? 'danger' : 'primary',
      action: async () => {
        if (accountId !== activeId) return;
        transferNotice = null;
        const res = await command('selfservice_change_product', {
          src_id: selectedSrcId,
          dst_id: selectedDstId,
          change_type: selectedChangeType,
        });
        if (res.ok && accountId === activeId) {
          transferNotice = $t(`已提交套餐转移申请（${dstName}）`, `Plan switch submitted (${dstName})`);
          await loadPlansAndBilling();
        }
      },
    };
  }
</script>

<div class="subtabs-bar">
  <div class="segmented segmented-tabs" role="tablist" aria-label={$t('自服务功能', 'Self-service sections')}>
    <button
      type="button"
      role="tab"
      aria-selected={subTab === 'devices'}
      class:active={subTab === 'devices'}
      onclick={() => switchSubTab('devices')}
    >
      {$t('设备与认证', 'Devices')}
    </button>
    <button
      type="button"
      role="tab"
      aria-selected={subTab === 'usage'}
      class:active={subTab === 'usage'}
      onclick={() => switchSubTab('usage')}
    >
      {$t('流量统计', 'Analytics')}
    </button>
    <button
      type="button"
      role="tab"
      aria-selected={subTab === 'plans'}
      class:active={subTab === 'plans'}
      onclick={() => switchSubTab('plans')}
    >
      {$t('套餐与账单', 'Plans & Bills')}
    </button>
  </div>
</div>

{#if subTab === 'devices'}
  <section class="section-block" aria-busy={busy}>
    <div class="section-label-row">
      <h2>
        <span>{$t('在线设备', 'Active devices')}</span>
        {#if homeData}
          <span class="quota-pill">{homeData.sessions.length} / {maxQuota}</span>
        {/if}
      </h2>
      <div class="actions">
        <button type="button" class="btn btn-secondary btn-sm" disabled={!activeId || busy} onclick={loadHome}>
          <Icon name="refresh" size={14} />
          <span>{homeLoading ? $t('读取中', 'Loading') : $t('刷新列表', 'Refresh')}</span>
        </button>
        {#if canKickOthers}
          <button type="button" class="btn btn-secondary btn-sm" disabled={busy} onclick={confirmKickOthers}>
            <Icon name="shield" size={14} />
            <span>{$t('仅保留本机', 'Keep this only')}</span>
          </button>
        {/if}
        <button
          type="button"
          class="btn btn-danger-ghost btn-sm"
          disabled={!homeData?.sessions.length || busy}
          onclick={disconnectAll}
        >
          {$t('全部断开', 'Disconnect all')}
        </button>
      </div>
    </div>

    <div class="group">
      {#if kickOthersNotice}
        <div class="inline-notice inline-notice-info" role="status">
          <Icon name="check" size={15} />
          <span>{kickOthersNotice}</span>
        </div>
      {/if}

      {#if !activeId}
        <p class="empty-row">{$t('尚未选择账号，请先在概览或设置中添加账号', 'No account selected yet')}</p>
      {:else if !homeData}
        <p class="empty-row">
          {homeLoading ? $t('正在从自服务读取在线设备…', 'Loading active sessions…') : $t('暂未获取到在线设备，请点击刷新列表重试', 'Sessions unavailable')}
        </p>
      {:else if !homeData.sessions.length}
        <p class="empty-row">{$t('当前账号没有在线设备', 'No active sessions')}</p>
      {:else}
        <ul>
          {#each homeData.sessions as session (session.id)}
            {@const resolved = resolveDeviceTitle(session)}
            {@const duration = formatOnlineDuration(session.started_at)}
            {@const macMeta = inspectMac(session.mac)}
            {@const isBound = boundMacSet.has(normalize(session.mac))}
            {@const ipCopyKey = `session-ip-${session.id}`}
            {@const macCopyKey = `session-mac-${session.id}`}
            <li class="row device-row">
              <span class="icon-badge icon-badge-neutral">
                <Icon name={isMobileDevice(resolved.title) ? 'smartphone' : 'laptop'} size={16} />
              </span>
              <div class="device-content">
                <div class="row-title">
                  <span>{resolved.title}</span>
                  {#if resolved.showOwnPill}
                    <span class="pill pill-online">{$t('本机', 'This device')}</span>
                  {/if}
                  {#if isBound}
                    <span class="pill pill-accent">{$t('无感知已绑', 'MAC-Auth')}</span>
                  {/if}
                  {#if macMeta.randomized}
                    <span class="mac-meta-pill is-randomized">{$t('随机 MAC', 'Private MAC')}</span>
                  {:else if macMeta.vendor}
                    <span class="mac-meta-pill">{macMeta.vendor}</span>
                  {/if}
                  {#if session.product_name}
                    <span class="pill">{session.product_name}</span>
                  {/if}
                  {#if duration}
                    <span class="row-sub numeric">{duration}</span>
                  {/if}
                </div>
                <dl class="device-details">
                  {#if session.ip}
                    <div>
                      <dt>IP</dt>
                      <dd>
                        <button
                          type="button"
                          class="copy-chip"
                          title={$t('点击复制 IP', 'Click to copy IP')}
                          onclick={() => copy(session.ip, ipCopyKey)}
                        >
                          <span>{session.ip}</span>
                          {#if copied === ipCopyKey}
                            <span class="pill pill-online">
                              <Icon name="check" size={11} />
                              <span>{$t('已复制', 'Copied')}</span>
                            </span>
                          {/if}
                        </button>
                      </dd>
                    </div>
                  {/if}
                  <div>
                    <dt>MAC</dt>
                    <dd>
                      <button
                        type="button"
                        class="copy-chip"
                        title={$t('点击复制 MAC', 'Click to copy MAC')}
                        onclick={() => copy(session.mac, macCopyKey)}
                      >
                        <span>{session.mac}</span>
                        {#if copied === macCopyKey}
                          <span class="pill pill-online">
                            <Icon name="check" size={11} />
                            <span>{$t('已复制', 'Copied')}</span>
                          </span>
                        {/if}
                      </button>
                    </dd>
                  </div>
                  {#if session.started_at}
                    <div>
                      <dt>{$t('上线时间', 'Connected')}</dt>
                      <dd class="numeric" title={session.started_at}>{formatCompactStartedAt(session.started_at)}</dd>
                    </div>
                  {/if}
                  {#if session.in_bytes_text || session.out_bytes_text}
                    <div>
                      <dt>{$t('会话流量', 'Traffic')}</dt>
                      <dd class="numeric">↓ {session.in_bytes_text || '0'} · ↑ {session.out_bytes_text || '0'}</dd>
                    </div>
                  {/if}
                </dl>
              </div>
              <div class="actions device-actions">
                {#if !isBound}
                  <button
                    type="button"
                    class="btn btn-tinted btn-sm"
                    disabled={busy}
                    onclick={() => prefillBindMac(session)}
                  >
                    <Icon name="plus" size={13} />
                    <span>{$t('绑无感知', 'Bind MAC')}</span>
                  </button>
                {/if}
                <button
                  type="button"
                  class="btn btn-secondary btn-sm"
                  disabled={busy}
                  onclick={() => {
                    confirmation = {
                      title: $t('断开该设备的校园网会话？', 'Disconnect this device session?'),
                      detail: resolved.title || session.mac,
                      label: $t('断开', 'Disconnect'),
                      tone: 'danger',
                      action: () => actAndReloadHome('end_session', { id: session.id }),
                    };
                  }}
                >
                  {$t('断开', 'Disconnect')}
                </button>
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </section>

  <section class="section-block" bind:this={macSectionEl}>
    <div class="section-label-row">
      <h2>
        <span>{$t('无感知认证 (MAC-Auth)', 'MAC-Auth')}</span>
        {#if homeData?.mac_auth.global_enabled === true}
          <span class="pill pill-online">{$t('全局已开启', 'Enabled')}</span>
        {:else if homeData?.mac_auth.global_enabled === false}
          <span class="pill">{$t('全局已关闭', 'Disabled')}</span>
        {/if}
      </h2>
      <div class="actions">
        <button
          type="button"
          class="btn btn-primary btn-sm"
          disabled={!activeId || busy}
          onclick={toggleAddMacForm}
        >
          <Icon name={showAddMac ? 'x' : 'plus'} size={14} />
          <span>{showAddMac ? $t('收起', 'Close') : $t('绑定 MAC', 'Bind MAC')}</span>
        </button>
      </div>
    </div>

    <div class="group">
      {#if homeData && homeData.mac_auth.global_enabled !== null}
        <label class="row row-click">
          <span class="row-copy">
            <span class="row-title">{$t('账号全局无感知认证', 'Global MAC-Auth')}</span>
            <span class="row-sub">
              {$t('控制该账号下所有已绑定 MAC 设备的自动免密放行总开关', 'Master toggle for automatic passwordless login across all bound MACs')}
            </span>
          </span>
          <span class="row-control">
            <input
              class="switch"
              type="checkbox"
              role="switch"
              checked={homeData.mac_auth.global_enabled}
              disabled={!activeId || busy}
              onclick={(event) => {
                event.preventDefault();
                confirmToggleGlobalMacAuth();
              }}
            />
          </span>
        </label>
      {/if}

      <label class="row row-click">
        <span class="row-copy">
          <span class="row-title">{$t('本机无感知认证', 'Passwordless login on this device')}</span>
          <span class="row-sub">
            {#if !ownMac}
              {$t('绑定本机 MAC 后网关可自动放行（请先连入校园网以获取本机 MAC）', 'Allow gateway auto-auth for this MAC (connect to campus network first to detect MAC)')}
            {:else}
              {$t('绑定本机 MAC 后，接入校园网时网关会自动放行', 'Allow the campus gateway to authenticate this MAC automatically')}
            {/if}
          </span>
        </span>
        <span class="row-control">
          <input
            class="switch"
            type="checkbox"
            role="switch"
            checked={ownEnabled}
            disabled={!activeId || !homeData || !ownMac || busy}
            onchange={(event) => actAndReloadHome('set_mac_auth', { enabled: event.currentTarget.checked })}
          />
        </span>
      </label>

      {#if showAddMac}
        <form class="add-mac-form" onsubmit={submitAddMac}>
          <div class="add-mac-fields">
            <label class="field">
              <span>{$t('MAC 地址', 'MAC address')}</span>
              <input
                type="text"
                class="mono"
                bind:value={addMacInput}
                required
                placeholder="aa:bb:cc:dd:ee:ff"
                autocapitalize="none"
                spellcheck="false"
                disabled={busy}
              />
            </label>
            <label class="field">
              <span>{$t('设备备注', 'Device remark')}</span>
              <input
                type="text"
                bind:value={addRemarkInput}
                required
                maxlength="128"
                placeholder={$t('如：宿舍台式机', 'e.g. Dorm Desktop')}
                disabled={busy}
              />
            </label>
          </div>
          {#if addMacMeta.randomized}
            <div class="inline-hint-warning" role="note">
              <Icon name="alert" size={14} />
              <span>
                {$t(
                  '检测到私有随机 MAC，重连 Wi-Fi 后地址可能变化，建议先关闭系统「私有无线局域网地址」',
                  'Private randomized MAC detected — the address may change on reconnect; consider turning off Private Wi-Fi Address first.'
                )}
              </span>
            </div>
          {/if}
          {#if addMacError}
            <div class="inline-notice inline-notice-danger" role="alert">
              <Icon name="alert" size={14} />
              <span>{addMacError}</span>
            </div>
          {/if}
          <div class="add-mac-actions">
            <button type="button" class="btn btn-ghost btn-sm" disabled={busy} onclick={() => { showAddMac = false; }}>
              {$t('取消', 'Cancel')}
            </button>
            <button type="submit" class="btn btn-primary btn-sm" disabled={busy}>
              <Icon name="check" size={14} />
              <span>{$t('确认绑定', 'Bind')}</span>
            </button>
          </div>
        </form>
      {/if}

      {#if macEntries.length}
        {#each macEntries as entry (entry.mac)}
          {@const macAuthCopyKey = `mac-auth-${entry.mac}`}
          {@const macMeta = inspectMac(entry.mac)}
          <div class="row mac-row">
            <div class="row-copy">
              <div class="row-title">
                <button
                  type="button"
                  class="copy-value"
                  title={$t('点击复制 MAC', 'Click to copy MAC')}
                  onclick={() => copy(entry.mac, macAuthCopyKey)}
                >
                  <span>{entry.mac}</span>
                  {#if copied === macAuthCopyKey}
                    <span class="pill pill-online">
                      <Icon name="check" size={11} />
                      <span>{$t('已复制', 'Copied')}</span>
                    </span>
                  {/if}
                </button>
                {#if isOwn(entry.mac)}<span class="pill pill-online">{$t('本机', 'This device')}</span>{/if}
                {#if macMeta.randomized}
                  <span class="mac-meta-pill is-randomized">{$t('随机 MAC', 'Private MAC')}</span>
                {:else if macMeta.vendor}
                  <span class="mac-meta-pill">{macMeta.vendor}</span>
                {/if}
              </div>

              {#if editingMac === entry.mac}
                <div class="inline-edit-row">
                  <input
                    type="text"
                    class="inline-edit-input"
                    aria-label={$t('编辑设备备注', 'Edit device remark')}
                    maxlength="128"
                    placeholder={$t('输入设备备注（留空清除）', 'Remark (blank to clear)')}
                    disabled={busy}
                    bind:value={editingRemark}
                    onkeydown={(event) => {
                      if (event.key === 'Enter') {
                        event.preventDefault();
                        void saveRemark(entry);
                      } else if (event.key === 'Escape') {
                        editingMac = null;
                      }
                    }}
                  />
                  <button
                    type="button"
                    class="btn btn-primary btn-sm"
                    disabled={busy || editingRemark.trim() === entry.remark.trim()}
                    onclick={() => saveRemark(entry)}
                  >
                    {$t('保存', 'Save')}
                  </button>
                  <button type="button" class="btn btn-ghost btn-sm" disabled={busy} onclick={() => { editingMac = null; }}>
                    {$t('取消', 'Cancel')}
                  </button>
                </div>
                <div class="preset-chips" role="group" aria-label={$t('快捷设备备注', 'Quick remark presets')}>
                  {#each quickRemarkPresets(entry) as preset}
                    <button
                      type="button"
                      class="chip"
                      class:chip-active={editingRemark.trim() === preset}
                      disabled={busy}
                      onclick={() => { editingRemark = preset; }}
                    >
                      {preset}
                    </button>
                  {/each}
                </div>
              {:else}
                <span class="row-sub">{entry.remark || $t('未备注', 'No remark')}</span>
              {/if}
            </div>

            <div class="mac-row-actions">
              {#if editingMac !== entry.mac}
                <button
                  type="button"
                  class="btn btn-ghost btn-sm"
                  disabled={busy}
                  onclick={() => startEditRemark(entry)}
                >
                  <Icon name="edit" size={14} />
                  <span>{$t('备注', 'Remark')}</span>
                </button>
              {/if}
              <button
                type="button"
                class="btn btn-danger-ghost btn-sm"
                disabled={busy}
                onclick={() => confirmUnbindMac(entry)}
              >
                {$t('解绑', 'Unbind')}
              </button>
            </div>
          </div>
        {/each}
      {/if}
    </div>
  </section>

  {#if showBypassSection}
    <section class="section-block" aria-busy={$runtime.pending.includes('bypass')}>
      <div class="section-label-row">
        <h2>
          <span>{$t('计费 bypass', 'Billing bypass')}</span>
          <span class="pill">{$t('高级工具', 'Advanced')}</span>
        </h2>
      </div>
      <div class="group">
        <div class="row bypass-row">
          <div class="row-copy">
            <label class="row-title" for="bypass-scope">{$t('执行范围', 'Scope')}</label>
            <span class="row-sub">
              {$t('移除目标会话并解绑无感知认证，校验后刷新设备列表', 'Drops targeted sessions, unbinds MAC-Auth, and refreshes after verification')}
            </span>
          </div>
          <div class="row-control bypass-controls">
            <select id="bypass-scope" bind:value={bypassAll} disabled={!activeId || busy}>
              <option value={false}>{$t('仅本机', 'This device')}</option>
              <option value={true}>{$t('此账号全部设备', 'All account devices')}</option>
            </select>
            <button type="button" class="btn btn-tinted btn-sm" disabled={!activeId || busy} onclick={requestBypass}>
              <Icon name="zap" size={14} />
              <span>{$runtime.pending.includes('bypass') ? $t('校验中…', 'Verifying…') : $t('执行 bypass', 'Run bypass')}</span>
            </button>
          </div>
        </div>

        {#if bypassReport}
          <div class="inline-notice inline-notice-info" role="status">
            <Icon name="check" size={15} />
            <span>{$t(`已移除 ${bypassReport.kicked} 个目标会话`, `Removed ${bypassReport.kicked} targeted sessions`)}</span>
          </div>
          {#if bypassReport.warning}
            <div class="inline-notice inline-notice-danger" role="alert">
              <Icon name="alert" size={15} />
              <span>{bypassReport.warning}</span>
            </div>
          {/if}
        {/if}
      </div>
    </section>
  {/if}
{:else if subTab === 'usage'}
  <TrafficAnalytics
    {activeId}
    {usageDays}
    {usageData}
    loading={usageLoading}
    {macEntries}
    {ownMac}
    deviceName={snapshot?.device_name}
    onchangedays={(days) => void loadUsage(days)}
    onrefresh={() => void loadUsage(usageDays, true)}
    oncopy={(text, key) => void copy(text, key)}
    {copied}
  />
{:else}
  <PlansAndBilling
    {activeId}
    {homeData}
    {homeLoading}
    {productsData}
    {targetsData}
    {billingData}
    {plansLoading}
    {targetsLoading}
    {busy}
    {isCarrier}
    {showBalance}
    accountUsername={account?.username ?? ''}
    {selectedSrcId}
    {selectedDstId}
    {selectedChangeType}
    {manualOpenNotice}
    {transferNotice}
    onrefresh={() => void loadPlansAndBilling()}
    onselectsrc={(srcId) => void loadTargets(srcId)}
    onselectdst={(dstId) => { selectedDstId = dstId; }}
    onselectchangetype={(mode) => { selectedChangeType = mode; }}
    onmanualopen={confirmManualOpen}
    onsubmittransfer={confirmProductChange}
  />
{/if}

{#if confirmation}
  <Confirm
    title={confirmation.title}
    detail={confirmation.detail}
    confirmLabel={confirmation.label ?? $t('断开', 'Disconnect')}
    tone={confirmation.tone ?? 'danger'}
    oncancel={() => { confirmation = null; }}
    onconfirm={() => {
      const action = confirmation?.action;
      confirmation = null;
      void action?.();
    }}
  />
{/if}

<span class="sr-only" role="status">{copied ? $t('已复制', 'Copied') : ''}</span>
