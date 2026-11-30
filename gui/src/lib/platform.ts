export type Platform = 'macos' | 'desktop' | 'ios' | 'android';
export type SettingsTab = 'accounts' | 'connection' | 'guard' | 'general' | 'advanced';
export type BalanceDisplay = 'auto' | 'show' | 'hide';

const PLATFORMS: readonly Platform[] = ['macos', 'desktop', 'ios', 'android'];

export function detectPlatform(desktop: boolean | undefined): Platform {
  if (typeof window !== 'undefined') {
    const param = new URLSearchParams(window.location.search).get('platform');
    if (param && (PLATFORMS as readonly string[]).includes(param)) {
      return param as Platform;
    }
  }
  const ua = typeof navigator !== 'undefined' ? navigator.userAgent || '' : '';
  const plat = typeof navigator !== 'undefined' ? navigator.platform || '' : '';
  const isTouchMac = plat === 'MacIntel' && typeof navigator !== 'undefined' && navigator.maxTouchPoints > 1;

  if (desktop === false) {
    if (/Android/i.test(ua)) return 'android';
    return 'ios';
  }
  if (desktop === true) {
    return /Mac/i.test(plat || ua) ? 'macos' : 'desktop';
  }
  if (/Android/i.test(ua)) return 'android';
  if (/iPhone|iPad|iPod/i.test(ua) || isTouchMac) return 'ios';
  if (/Mac/i.test(plat || ua)) return 'macos';
  return 'desktop';
}

export function isMobilePlatform(platform: Platform): boolean {
  return platform === 'ios' || platform === 'android';
}

export function shouldShowBalance({
  mode,
  balance,
  threshold,
  username,
  lowBalanceCutoff,
}: {
  mode?: BalanceDisplay | string | null;
  balance?: string | number | null;
  threshold?: number | null;
  username?: string | null;
  lowBalanceCutoff?: boolean;
}): boolean {
  if (mode === 'hide') return false;
  if (mode === 'show') return true;
  if ((username ?? '').trim().includes('@')) return false;
  let numericBalance: number | null = null;
  if (typeof balance === 'number') {
    numericBalance = Number.isFinite(balance) ? balance : null;
  } else if (typeof balance === 'string' && balance.trim() !== '') {
    const parsed = Number(balance.trim());
    numericBalance = Number.isFinite(parsed) ? parsed : null;
  }
  if (
    numericBalance !== null &&
    numericBalance <= 0 &&
    (threshold === null || threshold === undefined) &&
    !lowBalanceCutoff
  ) {
    return false;
  }
  return true;
}
