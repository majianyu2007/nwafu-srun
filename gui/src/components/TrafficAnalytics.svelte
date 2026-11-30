<script lang="ts">
  import { t } from '../lib/i18n';
  import { inspectMac } from '../lib/mac_oui';
  import type { MacAuthEntry, UsageAnalytics, UsageDailyBucket, UsageEntry } from '../lib/types';
  import Icon from './Icon.svelte';

  let {
    activeId,
    usageDays,
    usageData,
    loading,
    macEntries,
    ownMac,
    deviceName,
    onchangedays,
    onrefresh,
    oncopy,
    copied,
  }: {
    activeId: string | null | undefined;
    usageDays: 7 | 14 | 30;
    usageData: UsageAnalytics | null;
    loading: boolean;
    macEntries: MacAuthEntry[];
    ownMac: string | undefined;
    deviceName: string | undefined;
    onchangedays: (days: 7 | 14 | 30) => void;
    onrefresh: () => void;
    oncopy: (text: string, key: string) => void;
    copied: string;
  } = $props();

  type ChartMetric = 'bytes' | 'seconds';
  type SortMode = 'latest' | 'bytes' | 'seconds';

  let chartMetric = $state<ChartMetric>('bytes');
  let selectedDayDate = $state<string | null>(null);
  let selectedHour = $state<number | null>(null);
  let selectedMacFilter = $state<string | null>(null);
  let timelineQuery = $state('');
  let timelineSort = $state<SortMode>('latest');
  let usagePage = $state(1);

  const HEAVY_SESSION_BYTES = 2 * 1024 ** 3;
  const PAGE_SIZE = 10;

  const normalize = (mac: string) => mac.replace(/[^a-f0-9]/gi, '').toLowerCase();
  const isOwn = (mac: string) => !!ownMac && normalize(mac) === normalize(ownMac);

  $effect(() => {
    void activeId;
    void usageDays;
    selectedDayDate = null;
    selectedHour = null;
    usagePage = 1;
  });

  $effect(() => {
    void activeId;
    selectedMacFilter = null;
    timelineQuery = '';
    timelineSort = 'latest';
  });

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

  function formatShortDate(dateStr: string): string {
    const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(dateStr.trim());
    if (!match) return dateStr;
    return `${match[2]}/${match[3]}`;
  }

  function formatShortTimeRange(startedAt: string, endedAt: string): string {
    const s = startedAt.trim();
    const e = endedAt.trim();
    const sm = /^\d{4}-(\d{2}-\d{2})\s+(\d{2}:\d{2})/.exec(s);
    const em = /^\d{4}-(\d{2}-\d{2})\s+(\d{2}:\d{2})/.exec(e);
    if (sm && em) {
      return sm[1] === em[1] ? `${sm[1]} ${sm[2]} → ${em[2]}` : `${sm[1]} ${sm[2]} → ${em[1]} ${em[2]}`;
    }
    if (sm) return `${sm[1]} ${sm[2]}`;
    return s || e || '—';
  }

  function shortMac(mac: string): string {
    const cleaned = mac.trim();
    return cleaned.length >= 5 ? cleaned.slice(-5).toUpperCase() : cleaned || '—';
  }

  function macRemarkFor(mac: string): string {
    const norm = normalize(mac);
    return macEntries.find((entry) => normalize(entry.mac) === norm)?.remark.trim() ?? '';
  }

  function deviceLabelForMac(mac: string): string {
    const remark = macRemarkFor(mac);
    if (remark) return remark;
    if (isOwn(mac)) {
      const localName = deviceName?.trim();
      return localName && localName !== 'NWAFU Srun' ? localName : $t('本机设备', 'This device');
    }
    return $t(`设备 ${shortMac(mac)}`, `Device ${shortMac(mac)}`);
  }

  function formatIsoDateUtc8(ms: number): string {
    const d = new Date(ms + 8 * 3600 * 1000);
    const y = d.getUTCFullYear();
    const m = String(d.getUTCMonth() + 1).padStart(2, '0');
    const day = String(d.getUTCDate()).padStart(2, '0');
    return `${y}-${m}-${day}`;
  }

  // Fill continuous daily buckets for chart
  const chartBuckets = $derived.by<UsageDailyBucket[]>(() => {
    if (!usageData) return [];
    const byDate = new Map<string, UsageDailyBucket>();
    for (const bucket of usageData.daily_buckets) {
      byDate.set(bucket.date, bucket);
    }
    const sortedKeys = [...byDate.keys()].sort();
    const count = Math.max(1, usageData.days);
    let endMs = Date.parse(`${formatIsoDateUtc8(Date.now())}T00:00:00Z`);
    if (sortedKeys.length > 0) {
      const latestParsed = Date.parse(`${sortedKeys[sortedKeys.length - 1]}T00:00:00Z`);
      if (Number.isFinite(latestParsed) && Math.abs(endMs - latestParsed) > count * 86400_000) {
        endMs = latestParsed;
      }
    }
    const filled: UsageDailyBucket[] = [];
    for (let i = count - 1; i >= 0; i -= 1) {
      const dateStr = new Date(endMs - i * 86400_000).toISOString().slice(0, 10);
      const existing = byDate.get(dateStr);
      filled.push(existing ?? { date: dateStr, bytes: 0, seconds: 0, sessions: 0 });
    }
    return filled;
  });

  const metricOf = (b: UsageDailyBucket) => (chartMetric === 'bytes' ? b.bytes : b.seconds);

  const peakTrafficBucket = $derived.by<UsageDailyBucket | null>(() => {
    let best: UsageDailyBucket | null = null;
    for (const b of chartBuckets) {
      if (b.bytes > 0 && (!best || b.bytes > best.bytes)) best = b;
    }
    return best;
  });

  const peakChartBucket = $derived.by<UsageDailyBucket | null>(() => {
    let best: UsageDailyBucket | null = null;
    for (const b of chartBuckets) {
      const v = metricOf(b);
      if (v > 0 && (!best || v > metricOf(best))) best = b;
    }
    return best;
  });

  const activeBucket = $derived.by<UsageDailyBucket | null>(() => {
    if (selectedDayDate) {
      const found = chartBuckets.find((b) => b.date === selectedDayDate);
      if (found) return found;
    }
    if (peakChartBucket) return peakChartBucket;
    return chartBuckets.length ? chartBuckets[chartBuckets.length - 1] : null;
  });

  // Half-window trend delta (recent half avg vs earlier half avg)
  const trafficDeltaPct = $derived.by<number | null>(() => {
    if (chartBuckets.length < 4) return null;
    const half = Math.floor(chartBuckets.length / 2);
    const earlier = chartBuckets.slice(0, half);
    const recent = chartBuckets.slice(chartBuckets.length - half);
    const prevSum = earlier.reduce((acc, b) => acc + b.bytes, 0);
    const nextSum = recent.reduce((acc, b) => acc + b.bytes, 0);
    if (prevSum <= 0) return null;
    return Math.round(((nextSum - prevSum) / prevSum) * 100);
  });

  const chartAverage = $derived.by(() => {
    if (!usageData || !chartBuckets.length) return 0;
    const total = chartMetric === 'bytes' ? usageData.total_bytes : usageData.total_seconds;
    return total / chartBuckets.length;
  });

  const chartCeiling = $derived.by(() => {
    const rawMax = peakChartBucket ? metricOf(peakChartBucket) : 0;
    if (chartMetric === 'bytes') {
      if (rawMax <= 0) return 1024 ** 3;
      const steps = [
        10 * 1024 ** 2,
        50 * 1024 ** 2,
        100 * 1024 ** 2,
        250 * 1024 ** 2,
        500 * 1024 ** 2,
        1024 ** 3,
        2 * 1024 ** 3,
        5 * 1024 ** 3,
        10 * 1024 ** 3,
        20 * 1024 ** 3,
        50 * 1024 ** 3,
        100 * 1024 ** 3,
        200 * 1024 ** 3,
        500 * 1024 ** 3,
        1024 ** 4,
      ];
      for (const s of steps) {
        if (rawMax <= s) return s;
      }
      return Math.ceil(rawMax / (100 * 1024 ** 3)) * (100 * 1024 ** 3);
    } else {
      if (rawMax <= 0) return 4 * 3600;
      const hourSteps = [1, 2, 4, 6, 8, 12, 16, 20, 24, 36, 48, 72].map((h) => h * 3600);
      for (const s of hourSteps) {
        if (rawMax <= s) return s;
      }
      return Math.ceil(rawMax / (24 * 3600)) * (24 * 3600);
    }
  });

  const avgLineY = $derived.by<number | null>(() => {
    if (chartAverage <= 0 || chartCeiling <= 0) return null;
    const ratio = Math.min(1, chartAverage / chartCeiling);
    if (ratio < 0.04) return null;
    return 128 - ratio * 110;
  });

  // 24-Hour Online Activity Heatmap (00:00 .. 23:00)
  interface HourBucket {
    hour: number;
    minutes: number;
    sessions: number;
    level: 0 | 1 | 2 | 3 | 4;
  }

  function parseLocalDateTimeMs(raw: string): number | null {
    const trimmed = raw.trim();
    if (!trimmed) return null;
    const m = /^(\d{4})-(\d{2})-(\d{2})[\sT](\d{2}):(\d{2})(?::(\d{2}))?/.exec(trimmed);
    if (!m) return null;
    return Date.UTC(
      Number(m[1]),
      Number(m[2]) - 1,
      Number(m[3]),
      Number(m[4]),
      Number(m[5]),
      Number(m[6] ?? '0')
    );
  }

  const hourlyHeatmap = $derived.by<{
    cells: HourBucket[];
    peakWindow: string | null;
  }>(() => {
    const minutes = new Array<number>(24).fill(0);
    const sessions = new Array<number>(24).fill(0);

    for (const entry of usageData?.entries ?? []) {
      const startMs = parseLocalDateTimeMs(entry.started_at);
      if (startMs === null) continue;
      const parsedEnd = parseLocalDateTimeMs(entry.ended_at);
      const fallbackDur = entry.seconds > 0 ? entry.seconds * 1000 : 15 * 60_000;
      const rawEnd = parsedEnd !== null && parsedEnd >= startMs ? parsedEnd : startMs + fallbackDur;
      // Cap single session contribution to 24h so one multi-day idle lease doesn't flatten peak hours
      const endMs = Math.min(rawEnd, startMs + 24 * 3600_000);

      let cursor = startMs;
      const touched = new Set<number>();
      let guard = 0;
      while (cursor <= endMs && guard < 26) {
        guard += 1;
        const hour = new Date(cursor).getUTCHours();
        const nextHourBoundary = Math.floor(cursor / 3600_000) * 3600_000 + 3600_000;
        const sliceEnd = Math.min(endMs, nextHourBoundary);
        const sliceMin = Math.max(1, (sliceEnd - cursor) / 60_000);
        minutes[hour] += sliceMin;
        if (!touched.has(hour)) {
          sessions[hour] += 1;
          touched.add(hour);
        }
        if (sliceEnd >= endMs) break;
        cursor = sliceEnd;
      }
    }

    const maxMin = Math.max(...minutes, 0);
    const cells: HourBucket[] = minutes.map((mins, hour) => {
      let level: 0 | 1 | 2 | 3 | 4 = 0;
      if (mins > 0 && maxMin > 0) {
        const ratio = mins / maxMin;
        level = ratio > 0.75 ? 4 : ratio > 0.5 ? 3 : ratio > 0.22 ? 2 : 1;
      }
      return { hour, minutes: Math.round(mins), sessions: sessions[hour], level };
    });

    let peakWindow: string | null = null;
    if (maxMin > 0) {
      let bestStart = 0;
      let bestSum = -1;
      for (let h = 0; h < 24; h += 1) {
        const pair = minutes[h] + minutes[(h + 1) % 24];
        if (pair > bestSum) {
          bestSum = pair;
          bestStart = h;
        }
      }
      const endH = (bestStart + 2) % 24;
      peakWindow = `${String(bestStart).padStart(2, '0')}:00–${String(endH).padStart(2, '0')}:00`;
    }

    return { cells, peakWindow };
  });

  const inspectedHour = $derived(
    selectedHour !== null ? hourlyHeatmap.cells[selectedHour] ?? null : null
  );

  // Device breakdown
  const sortedDeviceBuckets = $derived(
    [...(usageData?.device_buckets ?? [])].sort((a, b) => b.bytes - a.bytes)
  );

  // Filtered & sorted timeline
  const filteredEntries = $derived.by<UsageEntry[]>(() => {
    const q = timelineQuery.trim().toLowerCase();
    const list = (usageData?.entries ?? []).filter((entry) => {
      if (selectedMacFilter && normalize(entry.mac) !== selectedMacFilter) return false;
      if (!q) return true;
      return (
        entry.ip.toLowerCase().includes(q) ||
        entry.mac.toLowerCase().includes(q) ||
        entry.started_at.toLowerCase().includes(q) ||
        entry.ended_at.toLowerCase().includes(q) ||
        entry.product_name.toLowerCase().includes(q) ||
        deviceLabelForMac(entry.mac).toLowerCase().includes(q)
      );
    });
    if (timelineSort === 'bytes') {
      return [...list].sort((a, b) => b.bytes - a.bytes);
    }
    if (timelineSort === 'seconds') {
      return [...list].sort((a, b) => b.seconds - a.seconds);
    }
    return list;
  });

  const totalUsagePages = $derived(Math.max(1, Math.ceil(filteredEntries.length / PAGE_SIZE)));
  const pagedEntries = $derived(
    filteredEntries.slice((usagePage - 1) * PAGE_SIZE, usagePage * PAGE_SIZE)
  );

  function toggleMacFilter(mac: string) {
    const norm = normalize(mac);
    selectedMacFilter = selectedMacFilter === norm ? null : norm;
    usagePage = 1;
  }

  function shouldShowAxisLabel(index: number, total: number): boolean {
    if (total <= 7) return true;
    if (index === 0 || index === total - 1) return true;
    const step = total <= 14 ? 2 : 5;
    if (total - 1 - index < Math.ceil(step / 2)) return false;
    return index % step === 0;
  }

  function csvCell(val: string | number): string {
    const str = String(val);
    return /[",\n\r]/.test(str) ? `"${str.replace(/"/g, '""')}"` : str;
  }

  function copyCsv() {
    const header = 'started_at,ended_at,device,ip,mac,bytes,traffic,seconds,duration,product,cost';
    const rows = filteredEntries.map((entry) =>
      [
        entry.started_at,
        entry.ended_at,
        deviceLabelForMac(entry.mac),
        entry.ip,
        entry.mac,
        entry.bytes,
        entry.bytes > 0 ? formatBytes(entry.bytes) : entry.bytes_text,
        entry.seconds,
        entry.seconds > 0 ? formatDuration(entry.seconds) : entry.duration_text,
        entry.product_name,
        entry.cost.toFixed(2),
      ]
        .map(csvCell)
        .join(',')
    );
    oncopy([header, ...rows].join('\n'), 'usage-csv');
  }
</script>

<div class="analytics-toolbar">
  <div class="segmented segmented-sm" role="radiogroup" aria-label={$t('统计时间范围', 'Analytics range')}>
    {#each [7, 14, 30] as const as daysOption}
      <button
        type="button"
        role="radio"
        aria-checked={usageDays === daysOption}
        class:active={usageDays === daysOption}
        disabled={!activeId || loading}
        onclick={() => onchangedays(daysOption)}
      >
        {$t(`近 ${daysOption} 天`, `${daysOption}d`)}
      </button>
    {/each}
  </div>

  <div class="actions">
    {#if usageData}
      <span class="row-sub numeric">
        {usageData.truncated
          ? $t(`已汇总最近 ${usageData.fetched_count} / ${usageData.total_count} 次会话`, `${usageData.fetched_count} of ${usageData.total_count} sessions`)
          : $t(`共 ${usageData.total_count} 次会话`, `${usageData.total_count} sessions`)}
      </span>
    {/if}
    <button type="button" class="btn btn-secondary btn-sm" disabled={!activeId || loading} onclick={onrefresh}>
      <Icon name="refresh" size={14} />
      <span>{loading ? $t('统计中…', 'Loading…') : $t('刷新', 'Refresh')}</span>
    </button>
  </div>
</div>

{#if !activeId}
  <div class="group">
    <p class="empty-row">{$t('尚未选择账号，请先添加校园网账号', 'No account selected yet')}</p>
  </div>
{:else if !usageData}
  <div class="group" aria-busy={loading}>
    <p class="empty-row">
      {loading ? $t('正在从自服务汇总上网明细与流量趋势…', 'Aggregating usage history and daily traffic…') : $t('暂无流量统计数据，点击刷新重试', 'Usage analytics unavailable')}
    </p>
  </div>
{:else}
  <div class="kpi-grid">
    <div class="kpi-tile">
      <span class="kpi-label">
        <Icon name="bar-chart" size={13} />
        <span>{$t('区间总流量', 'Total traffic')}</span>
      </span>
      <span class="kpi-value is-accent">{formatBytes(usageData.total_bytes)}</span>
      <span class="kpi-sub">
        {usageData.total_cost > 0
          ? $t(`区间消费 ¥${usageData.total_cost.toFixed(2)}`, `Spent ¥${usageData.total_cost.toFixed(2)}`)
          : $t(`近 ${usageData.days} 天累计`, `Last ${usageData.days} days`)}
      </span>
    </div>

    <div class="kpi-tile">
      <span class="kpi-label">
        <Icon name="activity" size={13} />
        <span>{$t('日均流量', 'Daily avg')}</span>
      </span>
      <span class="kpi-value">{formatBytes(usageData.total_bytes / Math.max(1, usageData.days))}</span>
      <span class="kpi-sub">
        {#if trafficDeltaPct !== null}
          <span class="kpi-delta" class:up={trafficDeltaPct > 0} class:down={trafficDeltaPct < 0}>
            {trafficDeltaPct > 0 ? `↑ +${trafficDeltaPct}%` : trafficDeltaPct < 0 ? `↓ ${trafficDeltaPct}%` : '0%'}
          </span>
          <span>{$t('较前半周期', 'vs prior half')}</span>
        {:else}
          {$t('每日平均用量', 'Average per day')}
        {/if}
      </span>
    </div>

    <div class="kpi-tile">
      <span class="kpi-label">
        <Icon name="calendar" size={13} />
        <span>{$t('峰值单日', 'Peak day')}</span>
      </span>
      <span class="kpi-value is-gold">{peakTrafficBucket ? formatBytes(peakTrafficBucket.bytes) : '—'}</span>
      <span class="kpi-sub">{peakTrafficBucket ? formatShortDate(peakTrafficBucket.date) : $t('暂无记录', 'No traffic')}</span>
    </div>

    <div class="kpi-tile">
      <span class="kpi-label">
        <Icon name="clock" size={13} />
        <span>{$t('累计在线', 'Online time')}</span>
      </span>
      <span class="kpi-value">{formatDuration(usageData.total_seconds)}</span>
      <span class="kpi-sub">{$t(`${usageData.fetched_count} 次会话`, `${usageData.fetched_count} sessions`)}</span>
    </div>
  </div>

  <section class="section-block">
    <div class="card chart-card">
      <div class="chart-head">
        <span class="chart-title">
          <Icon name={chartMetric === 'bytes' ? 'bar-chart' : 'clock'} size={15} />
          <span>{chartMetric === 'bytes' ? $t('每日流量趋势', 'Daily traffic trend') : $t('每日在线时长', 'Daily online duration')}</span>
        </span>
        <div class="chart-head-controls">
          <div class="segmented segmented-sm" role="radiogroup" aria-label={$t('图表指标', 'Chart metric')}>
            <button
              type="button"
              role="radio"
              aria-checked={chartMetric === 'bytes'}
              class:active={chartMetric === 'bytes'}
              onclick={() => { chartMetric = 'bytes'; }}
            >
              {$t('流量', 'Traffic')}
            </button>
            <button
              type="button"
              role="radio"
              aria-checked={chartMetric === 'seconds'}
              class:active={chartMetric === 'seconds'}
              onclick={() => { chartMetric = 'seconds'; }}
            >
              {$t('时长', 'Duration')}
            </button>
          </div>
          {#if activeBucket}
            <span class="bar-tooltip" aria-live="polite">
              <span>{formatShortDate(activeBucket.date)}</span>
              <span>·</span>
              <strong>{chartMetric === 'bytes' ? formatBytes(activeBucket.bytes) : formatDuration(activeBucket.seconds)}</strong>
              <span>·</span>
              <span>{$t(`${activeBucket.sessions} 次`, `${activeBucket.sessions} sess`)}</span>
            </span>
          {/if}
        </div>
      </div>

      <svg
        class="bar-chart-svg"
        viewBox="0 0 560 156"
        role="img"
        aria-label={chartMetric === 'bytes' ? $t('每日流量趋势柱状图', 'Daily traffic bar chart') : $t('每日在线时长柱状图', 'Daily duration bar chart')}
      >
        {#each [0, 0.5, 1] as ratio}
          {@const y = 128 - ratio * 110}
          <line class="bar-grid-line" x1="48" y1={y} x2="550" y2={y} />
          <text class="bar-axis-label" x="42" y={y + 3.5} text-anchor="end">
            {ratio === 0 ? '0' : chartMetric === 'bytes' ? formatBytes(chartCeiling * ratio) : formatDuration(chartCeiling * ratio)}
          </text>
        {/each}

        {#if avgLineY !== null}
          <line class="bar-avg-line" x1="48" y1={avgLineY} x2="550" y2={avgLineY} />
          <text class="bar-avg-label" x="548" y={Math.max(14, avgLineY - 4)} text-anchor="end">
            {$t('日均', 'Avg')} {chartMetric === 'bytes' ? formatBytes(chartAverage) : formatDuration(chartAverage)}
          </text>
        {/if}

        {#each chartBuckets as bucket, idx (bucket.date)}
          {@const count = Math.max(1, chartBuckets.length)}
          {@const slotW = 502 / count}
          {@const barW = Math.max(4, Math.min(34, slotW * 0.62))}
          {@const slotX = 48 + idx * slotW}
          {@const barX = slotX + (slotW - barW) / 2}
          {@const val = metricOf(bucket)}
          {@const barH = val > 0 ? Math.max(4, (val / chartCeiling) * 110) : 0}
          {@const barY = 128 - barH}
          {@const isPeak = !!peakChartBucket && bucket.date === peakChartBucket.date}
          {@const isActive = !!activeBucket && bucket.date === activeBucket.date}
          <g
            role="button"
            tabindex="0"
            aria-label={`${formatShortDate(bucket.date)} ${chartMetric === 'bytes' ? formatBytes(bucket.bytes) : formatDuration(bucket.seconds)}`}
            onmouseenter={() => { selectedDayDate = bucket.date; }}
            onfocus={() => { selectedDayDate = bucket.date; }}
            onclick={() => { selectedDayDate = bucket.date; }}
            onkeydown={(event) => {
              if (event.key === 'Enter' || event.key === ' ') {
                event.preventDefault();
                selectedDayDate = bucket.date;
              }
            }}
          >
            <rect class="bar-hit" x={slotX} y="10" width={slotW} height="130" />
            {#if barH > 0}
              <rect
                class="bar-fill"
                class:is-peak={isPeak}
                class:is-active={isActive}
                x={barX}
                y={barY}
                width={barW}
                height={barH}
                rx="4"
              />
            {:else}
              <rect
                class="bar-fill"
                x={barX}
                y="126"
                width={barW}
                height="2"
                rx="1"
                opacity="0.22"
              />
            {/if}
          </g>

          {#if shouldShowAxisLabel(idx, count)}
            <text class="bar-axis-label" x={slotX + slotW / 2} y="146" text-anchor="middle">
              {formatShortDate(bucket.date)}
            </text>
          {/if}
        {/each}
      </svg>
    </div>
  </section>

  <section class="section-block">
    <div class="card heatmap-card">
      <div class="heatmap-head">
        <span class="chart-title">
          <Icon name="clock" size={15} />
          <span>{$t('24 小时在线活跃热力图', '24-hour activity heatmap')}</span>
        </span>
        <span class="bar-tooltip" aria-live="polite">
          {#if inspectedHour}
            <span>{String(inspectedHour.hour).padStart(2, '0')}:00–{String((inspectedHour.hour + 1) % 24).padStart(2, '0')}:00</span>
            <span>·</span>
            <strong>{$t(`${inspectedHour.sessions} 次在线`, `${inspectedHour.sessions} active`)}</strong>
            {#if inspectedHour.minutes > 0}
              <span>·</span>
              <span>{formatDuration(inspectedHour.minutes * 60)}</span>
            {/if}
          {:else if hourlyHeatmap.peakWindow}
            <span>{$t('最活跃时段', 'Peak window')}</span>
            <strong>{hourlyHeatmap.peakWindow}</strong>
          {:else}
            <span>{$t('暂无时段记录', 'No hourly activity')}</span>
          {/if}
        </span>
      </div>

      <div class="heatmap-grid" role="group" aria-label={$t('24 小时在线活跃度', '24-hour online activity')}>
        {#each hourlyHeatmap.cells as cell (cell.hour)}
          <button
            type="button"
            class={`heatmap-cell hl-${cell.level}`}
            class:is-active={selectedHour === cell.hour}
            title={`${String(cell.hour).padStart(2, '0')}:00 · ${cell.sessions} ${$t('次活跃', 'active')}`}
            aria-label={`${String(cell.hour).padStart(2, '0')}:00 ${cell.sessions}`}
            onmouseenter={() => { selectedHour = cell.hour; }}
            onmouseleave={() => { selectedHour = null; }}
            onfocus={() => { selectedHour = cell.hour; }}
            onclick={() => { selectedHour = selectedHour === cell.hour ? null : cell.hour; }}
          ></button>
        {/each}
      </div>

      <div class="heatmap-axis" aria-hidden="true">
        <span>00:00</span>
        <span>06:00</span>
        <span>12:00</span>
        <span>18:00</span>
        <span>23:00</span>
      </div>
    </div>
  </section>

  {#if sortedDeviceBuckets.length}
    <section class="section-block">
      <div class="section-label-row">
        <h2>
          <span>{$t('设备流量占比', 'Traffic by device')}</span>
          <span class="count-badge">{sortedDeviceBuckets.length}</span>
        </h2>
        {#if selectedMacFilter}
          <button type="button" class="inline-link" onclick={() => { selectedMacFilter = null; usagePage = 1; }}>
            {$t('清除筛选', 'Clear filter')}
          </button>
        {/if}
      </div>
      <div class="group">
        {#each sortedDeviceBuckets as dev (dev.mac)}
          {@const norm = normalize(dev.mac)}
          {@const pct = usageData.total_bytes > 0 ? Math.round((dev.bytes / usageData.total_bytes) * 100) : 0}
          {@const macMeta = inspectMac(dev.mac)}
          <button
            type="button"
            class="device-usage-row"
            class:is-selected={selectedMacFilter === norm}
            onclick={() => toggleMacFilter(dev.mac)}
          >
            <div class="device-usage-head">
              <span class="row-title">
                <span>{deviceLabelForMac(dev.mac)}</span>
                {#if isOwn(dev.mac) && deviceLabelForMac(dev.mac) !== $t('本机设备', 'This device')}
                  <span class="pill pill-online">{$t('本机', 'This device')}</span>
                {/if}
                {#if macMeta.randomized}
                  <span class="mac-meta-pill is-randomized">{$t('随机 MAC', 'Private MAC')}</span>
                {:else if macMeta.vendor}
                  <span class="mac-meta-pill">{macMeta.vendor}</span>
                {/if}
                <span class="row-sub mono">{dev.mac}</span>
              </span>
              <span class="row-title numeric">
                <span>{formatBytes(dev.bytes)}</span>
                <span class="row-sub">{pct}%</span>
              </span>
            </div>
            <div class="device-usage-bar-track" aria-hidden="true">
              <div class="device-usage-bar-fill" style:width={`${Math.max(2, pct)}%`}></div>
            </div>
          </button>
        {/each}
      </div>
    </section>
  {/if}

  <section class="section-block">
    <div class="section-label-row">
      <h2>
        <span>{$t('上网明细', 'Session history')}</span>
        <span class="count-badge">{filteredEntries.length}</span>
      </h2>
      {#if selectedMacFilter}
        <button
          type="button"
          class="chip chip-active"
          onclick={() => { selectedMacFilter = null; usagePage = 1; }}
        >
          <span>{$t('筛选设备', 'Device')}: {deviceLabelForMac(selectedMacFilter)}</span>
          <Icon name="x" size={12} />
        </button>
      {/if}
    </div>

    <div class="group">
      <div class="timeline-controls">
        <div class="search-input-wrap">
          <Icon name="search" size={14} />
          <input
            type="search"
            aria-label={$t('搜索上网明细', 'Search usage history')}
            placeholder={$t('搜索 IP / MAC / 日期…', 'Search IP / MAC / date…')}
            bind:value={timelineQuery}
            oninput={() => { usagePage = 1; }}
          />
        </div>

        <select
          aria-label={$t('排序方式', 'Sort sessions')}
          bind:value={timelineSort}
          onchange={() => { usagePage = 1; }}
        >
          <option value="latest">{$t('最新优先', 'Latest')}</option>
          <option value="bytes">{$t('流量最高', 'Most traffic')}</option>
          <option value="seconds">{$t('时长最长', 'Longest')}</option>
        </select>

        <button
          type="button"
          class="btn btn-secondary btn-sm"
          disabled={!filteredEntries.length}
          onclick={copyCsv}
        >
          <Icon name={copied === 'usage-csv' ? 'check' : 'copy'} size={14} />
          <span>{copied === 'usage-csv' ? $t('已复制', 'Copied') : $t('复制 CSV', 'Copy CSV')}</span>
        </button>
      </div>

      {#if !pagedEntries.length}
        <p class="empty-row">{$t('当前筛选条件下暂无上网明细记录', 'No matching session records')}</p>
      {:else}
        <div class="usage-timeline">
          {#each pagedEntries as entry, idx (`${entry.started_at}-${entry.mac}-${idx}`)}
            {@const ipKey = `u-ip-${usagePage}-${idx}`}
            {@const macKey = `u-mac-${usagePage}-${idx}`}
            <div class="usage-row">
              <div class="usage-row-top">
                <span class="row-title">
                  <span class="numeric">{formatShortTimeRange(entry.started_at, entry.ended_at)}</span>
                  <span class="pill">{deviceLabelForMac(entry.mac)}</span>
                  {#if entry.bytes >= HEAVY_SESSION_BYTES}
                    <span class="pill pill-warning">{$t('大流量', 'Heavy')}</span>
                  {/if}
                </span>
                <span class="row-title numeric">
                  <span>{entry.bytes > 0 ? formatBytes(entry.bytes) : entry.bytes_text || '0 B'}</span>
                  <span class="row-sub">{entry.seconds > 0 ? formatDuration(entry.seconds) : entry.duration_text}</span>
                  {#if entry.cost > 0}
                    <span class="amount-spend">¥{entry.cost.toFixed(2)}</span>
                  {/if}
                </span>
              </div>
              <div class="usage-row-bottom">
                {#if entry.ip}
                  <button
                    type="button"
                    class="copy-chip"
                    title={$t('点击复制 IP', 'Click to copy IP')}
                    onclick={() => oncopy(entry.ip, ipKey)}
                  >
                    <span>{entry.ip}</span>
                    {#if copied === ipKey}
                      <span class="pill pill-online"><Icon name="check" size={11} /></span>
                    {/if}
                  </button>
                {/if}
                {#if entry.mac}
                  <button
                    type="button"
                    class="copy-chip"
                    title={$t('点击复制 MAC', 'Click to copy MAC')}
                    onclick={() => oncopy(entry.mac, macKey)}
                  >
                    <span>{entry.mac}</span>
                    {#if copied === macKey}
                      <span class="pill pill-online"><Icon name="check" size={11} /></span>
                    {/if}
                  </button>
                {/if}
                {#if entry.product_name}
                  <span>{entry.product_name}</span>
                {/if}
              </div>
            </div>
          {/each}
        </div>

        {#if totalUsagePages > 1}
          <div class="pagination-bar">
            <button
              type="button"
              class="btn btn-secondary btn-sm"
              disabled={usagePage <= 1}
              onclick={() => { usagePage = Math.max(1, usagePage - 1); }}
            >
              {$t('上一页', 'Previous')}
            </button>
            <span>{$t(`第 ${usagePage} / ${totalUsagePages} 页`, `Page ${usagePage} of ${totalUsagePages}`)}</span>
            <button
              type="button"
              class="btn btn-secondary btn-sm"
              disabled={usagePage >= totalUsagePages}
              onclick={() => { usagePage = Math.min(totalUsagePages, usagePage + 1); }}
            >
              {$t('下一页', 'Next')}
            </button>
          </div>
        {/if}
      {/if}
    </div>
  </section>
{/if}
