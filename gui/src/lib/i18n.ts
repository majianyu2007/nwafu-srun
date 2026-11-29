import { derived } from 'svelte/store';
import { runtime } from './runtime';

export const locale = derived(runtime, ($runtime) => $runtime.snapshot?.config.settings.locale ?? 'zh-CN');
export const t = derived(locale, ($locale) => (zh: string, en: string): string => $locale === 'en' ? en : zh);

const states: Record<string, [string, string]> = {
  stopped: ['未连接', 'Disconnected'], probing: ['正在检测', 'Checking connection'],
  online: ['已连接', 'Connected'], offline: ['连接已断开', 'Offline'],
  reconnecting: ['正在重连', 'Reconnecting'], off_campus: ['不在校园网', 'Off campus'],
  proxy_conflict: ['代理冲突', 'Proxy conflict'], auth_failed: ['认证失败', 'Authentication failed'],
  paused: ['已暂停', 'Paused'],
};
export function stateLabel(state: string, language: string): string {
  const text = states[state];
  return text ? text[language === 'en' ? 1 : 0] : state;
}

export function logTime(time: number, language: string): string {
  return new Date(time < 1e12 ? time * 1000 : time).toLocaleString(language);
}

const diagnostics: Record<string, [string, string]> = {
  portal_https: ['认证服务 HTTPS', 'Portal HTTPS'],
  service_https: ['自助服务 HTTPS', 'Self-service HTTPS'],
  portal_direct: ['认证服务直连', 'Portal direct connection'],
  service_direct: ['自助服务直连', 'Self-service direct connection'],
  campus_dns_primary: ['校园主 DNS', 'Campus primary DNS'],
  campus_dns_secondary: ['校园备用 DNS', 'Campus secondary DNS'],
  system_dns: ['系统 DNS', 'System DNS'],
  no_fake_ip: ['真实 IP 解析', 'Real IP resolution'],
};
const logKinds: Record<string, [string, string]> = {
  debug: ['调试', 'Debug'], info: ['信息', 'Info'], success: ['成功', 'Success'],
  warning: ['警告', 'Warning'], error: ['错误', 'Error'],
};
export function diagnosticLabel(name: string, language: string): string {
  return diagnostics[name]?.[language === 'en' ? 1 : 0] ?? name;
}
export function logKindLabel(kind: string, language: string): string {
  return logKinds[kind]?.[language === 'en' ? 1 : 0] ?? kind;
}
