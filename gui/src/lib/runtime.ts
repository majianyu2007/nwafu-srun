import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { get, writable } from 'svelte/store';
import type { Snapshot } from './types';

export const runtime = writable<{ snapshot: Snapshot | null; error: string | null; pending: string[] }>({
  snapshot: null, error: null, pending: [],
});

function errorText(error: unknown): string {
  if (error instanceof Error) return error.message;
  return typeof error === 'string' ? error : JSON.stringify(error);
}

let refreshing: Promise<void> | null = null;
let refreshAgain = false;
export function refresh(): Promise<void> {
  if (refreshing) {
    refreshAgain = true;
    return refreshing;
  }
  refreshing = (async () => {
    do {
      refreshAgain = false;
      try {
        const snapshot = await invoke<Snapshot>('snapshot');
        runtime.update((state) => ({ ...state, snapshot }));
      } catch (error) {
        runtime.update((state) => ({ ...state, error: errorText(error) }));
      }
    } while (refreshAgain);
  })().finally(() => { refreshing = null; });
  return refreshing;
}

export type Result<T> = { ok: true; value: T } | { ok: false };
export async function command<T = void>(name: string, args?: Record<string, unknown>, update = true): Promise<Result<T>> {
  if (update && get(runtime).pending.includes(name)) return { ok: false };
  runtime.update((state) => ({ ...state, error: null, pending: [...state.pending, name] }));
  try {
    const value = await invoke<T>(name, args);
    if (update) await refresh();
    return { ok: true, value };
  } catch (error) {
    runtime.update((state) => ({ ...state, error: errorText(error) }));
    return { ok: false };
  } finally {
    runtime.update((state) => {
      const index = state.pending.indexOf(name);
      return { ...state, pending: state.pending.filter((_, itemIndex) => itemIndex !== index) };
    });
  }
}

export async function start(): Promise<() => void> {
  if (!isTauri()) {
    runtime.update((state) => ({ ...state, error: 'Native runtime unavailable. 请在原生应用中连接校园网。' }));
    return () => {};
  }
  let unlisten = () => {};
  try {
    unlisten = await listen('srun:changed', () => { void refresh(); });
  } catch (error) {
    runtime.update((state) => ({ ...state, error: errorText(error) }));
  }
  await refresh();
  return unlisten;
}
