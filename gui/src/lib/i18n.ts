import { derived } from 'svelte/store';
import { runtime } from './runtime';

export const locale = derived(runtime, ($runtime) => $runtime.snapshot?.config.settings.locale ?? 'zh-CN');
export const t = derived(locale, ($locale) => (zh: string, en: string): string => ($locale === 'en' ? en : zh));

const states: Record<string, [string, string]> = {
  stopped: ['未连接', 'Not connected'],
  probing: ['正在检测', 'Checking'],
  online: ['已连接', 'Connected'],
  offline: ['已断开', 'Offline'],
  reconnecting: ['正在连接', 'Connecting'],
  off_campus: ['不在校园网', 'Off campus'],
  proxy_conflict: ['代理冲突', 'Proxy conflict'],
  auth_failed: ['认证失败', 'Auth failed'],
  paused: ['保活已暂停', 'Paused'],
};

export function stateLabel(state: string, language: string): string {
  const text = states[state];
  return text ? text[language === 'en' ? 1 : 0] : state;
}

export function stateTone(state: string): 'online' | 'warning' | 'danger' | 'neutral' {
  if (state === 'online') return 'online';
  if (state === 'auth_failed') return 'danger';
  if (state === 'proxy_conflict' || state === 'probing' || state === 'reconnecting') return 'warning';
  return 'neutral';
}

export function parseBalance(balance: string | number | null | undefined): number | null {
  if (balance === null || balance === undefined) return null;
  const raw = String(balance).trim();
  if (!raw) return null;
  const num = Number(raw);
  return Number.isFinite(num) ? num : null;
}

export function formatBalance(balance: string | number | null | undefined, language: string): string | null {
  const num = parseBalance(balance);
  if (num === null) return null;
  return new Intl.NumberFormat(language, { style: 'currency', currency: 'CNY' }).format(num);
}

export function formatDataUsed(usedMb: number, language: string): string {
  const fmt = new Intl.NumberFormat(language, { maximumFractionDigits: 2 });
  if (usedMb >= 1024) {
    return `${fmt.format(usedMb / 1024)} GB`;
  }
  return `${fmt.format(usedMb)} MB`;
}

export function logTime(time: number, language: string): string {
  return new Date(time < 1e12 ? time * 1000 : time).toLocaleString(language, {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hour12: false,
  });
}

const diagnostics: Record<string, [string, string]> = {
  portal_https: ['认证门户 HTTPS', 'Portal HTTPS'],
  service_https: ['自服务门户 HTTPS', 'Self-service HTTPS'],
  portal_direct: ['认证门户直连 IP', 'Portal direct IP'],
  service_direct: ['自服务门户直连 IP', 'Self-service direct IP'],
  campus_dns_primary: ['校园主 DNS (210.27.82.101)', 'Campus primary DNS'],
  campus_dns_secondary: ['校园备 DNS (210.27.82.102)', 'Campus secondary DNS'],
  system_dns: ['系统 DNS 解析', 'System DNS'],
  no_fake_ip: ['无 Fake-IP 代理劫持', 'No Fake-IP hijack'],
};

const logKinds: Record<string, [string, string]> = {
  auth: ['认证', 'Auth'],
  keepalive: ['保活', 'Keep-alive'],
  status: ['状态', 'Status'],
  debug: ['调试', 'Debug'],
  info: ['信息', 'Info'],
  success: ['成功', 'Success'],
  warning: ['警告', 'Warning'],
  error: ['错误', 'Error'],
};

export function diagnosticLabel(name: string, language: string): string {
  return diagnostics[name]?.[language === 'en' ? 1 : 0] ?? name;
}

export function logKindLabel(kind: string, language: string): string {
  return logKinds[kind]?.[language === 'en' ? 1 : 0] ?? kind;
}
