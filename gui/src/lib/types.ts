export interface Account {
  id: string;
  name: string;
  username: string;
  acid: string;
  force: boolean;
  logout_mode: string;
  bind: { ip: string; interface: string };
}

export interface Settings {
  keep_alive: boolean;
  authenticate_on_open: boolean;
  poll_secs: number;
  network_trigger: boolean;
  wake_trigger: boolean;
  off_campus: 'idle' | 'slow' | 'poll';
  pause_on_logout: boolean;
  retries: number;
  notification: 'important' | 'all' | 'off';
  low_balance: number | null;
  disconnect_on_low_balance: boolean;
  theme: 'system' | 'light' | 'dark';
  locale: 'zh-CN' | 'en';
  autostart: boolean;
  start_hidden: boolean;
  close_to_tray: boolean;
  auto_sync_cli: boolean;
}

export interface GuiConfig {
  accounts: Account[];
  active_id: string | null;
  settings: Settings;
}

export interface LoginInfo {
  username: string;
  balance: string;
  used_mb: number;
  ip: string;
  mac: string;
}

export interface LogEntry {
  time: number;
  kind: string;
  message: string;
}

export interface ErrorFeedback {
  code: string;
  message: string;
  hint_zh: string;
  hint_en: string;
  is_proxy_conflict: boolean;
}

export interface Snapshot {
  config: GuiConfig;
  state: string;
  info: LoginInfo | null;
  last_balance: string | null;
  logs: LogEntry[];
  can_import: boolean;
  desktop: boolean;
  error: string | null;
  error_feedback: ErrorFeedback | null;
}

export interface SessionInfo {
  id: string;
  ip: string;
  mac: string;
  started_at: string;
  device: string;
}

export interface MacAuthEntry {
  mac: string;
  remark: string;
}

export interface Sessions {
  sessions: SessionInfo[];
  macs: MacAuthEntry[];
}

export interface Diagnostic {
  name: string;
  ok: boolean;
  ms: number;
}

export type ProxyClient = 'clash' | 'surge' | 'sing-box';
