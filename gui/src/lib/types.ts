export interface Account {
  id: string;
  name: string;
  username: string;
  acid: string;
  force: boolean;
  bypass: boolean;
  all: boolean;
  bypass_retries: number;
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
  portal_url: string;
  selfservice_url: string;
  campus_dns: string[];
  request_timeout_secs: number;
  bypass_system_proxy: boolean;
  mac_auth_remark: string;
  tray_display: 'balance' | 'ip' | 'icon';
  balance_display: 'auto' | 'show' | 'hide';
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
  device_name: string;
  error: string | null;
  error_feedback: ErrorFeedback | null;
}

export interface SessionInfo {
  id: string;
  ip: string;
  mac: string;
  started_at: string;
  device: string;
  in_bytes_text?: string;
  out_bytes_text?: string;
  product_name?: string;
  billing_policy?: string;
}

export interface MacAuthEntry {
  mac: string;
  remark: string;
  editable_key?: string;
  editable_index?: string;
}

export interface MacAuthOverview {
  global_enabled: boolean | null;
  entries: MacAuthEntry[];
}

export interface UserProfile {
  username: string;
  real_name: string;
  user_group: string;
}

export interface ActiveProduct {
  id: string;
  name: string;
  billing_policy: string;
  used_traffic: string;
  used_duration: string;
  spend: string;
  balance: string;
  started_at: string;
  checkout_date: string;
}

export interface HomeOverview {
  profile: UserProfile;
  user_status: string;
  can_manual_open: boolean;
  active_products: ActiveProduct[];
  sessions: SessionInfo[];
  mac_auth: MacAuthOverview;
}

export interface ManualOpenResult {
  success: boolean;
  message: string;
}

export interface ProductOption {
  id: string;
  name: string;
}

export interface NextProductLog {
  from_product: string;
  to_product: string;
  effective_date: string;
  applied_at: string;
  status: string;
}

export interface ProductTransferOverview {
  products: ProductOption[];
  fees: Record<string, string>;
  next_product_logs: NextProductLog[];
}

export interface ProductTransferTargets {
  src_id: string;
  transferable: boolean;
  targets: ProductOption[];
  change_types: ProductOption[];
}

export interface UsageEntry {
  started_at: string;
  ended_at: string;
  mac: string;
  ip: string;
  product_name: string;
  balance: string;
  bytes: number;
  bytes_text: string;
  seconds: number;
  duration_text: string;
  cost: number;
}

export interface UsageDailyBucket {
  date: string;
  bytes: number;
  seconds: number;
  sessions: number;
}

export interface UsageDeviceBucket {
  mac: string;
  bytes: number;
  seconds: number;
  sessions: number;
}

export interface UsageAnalytics {
  days: number;
  total_count: number;
  fetched_count: number;
  truncated: boolean;
  total_bytes: number;
  total_seconds: number;
  total_cost: number;
  entries: UsageEntry[];
  daily_buckets: UsageDailyBucket[];
  device_buckets: UsageDeviceBucket[];
}

export interface CheckoutEntry {
  id: string;
  fee: string;
  realtime_fee: string;
  product_name: string;
  bytes: number;
  bytes_text: string;
  seconds: number;
  duration_text: string;
}

export interface PaymentEntry {
  amount: string;
  product_name: string;
  paid_at: string;
  operator: string;
}

export interface BillingOverview {
  checkouts: CheckoutEntry[];
  payments: PaymentEntry[];
}

export interface Sessions {
  sessions: SessionInfo[];
  macs: MacAuthEntry[];
}

export interface BypassReport {
  kicked: number;
  sessions: SessionInfo[];
  warning: string | null;
}

export interface Diagnostic {
  name: string;
  ok: boolean;
  ms: number;
}

export type ProxyClient = 'clash' | 'surge' | 'sing-box';
